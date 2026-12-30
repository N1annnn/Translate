use crate::{audio::{Segment,Segmenter}, capture, config::Settings, diagnostics::Diagnostics, providers::{Processes,LocalTranslator,Whisper}, queue::LatestQueue, store::Store, text::{Caption,Context}};
use serde::Serialize;
use std::{collections::VecDeque, panic::{catch_unwind,AssertUnwindSafe}, path::PathBuf, sync::{Arc,Mutex,MutexGuard,atomic::{AtomicBool,Ordering}}, thread::{self,JoinHandle},time::{Duration,Instant}};

/// 字幕原文與譯文分開更新；只有完成的譯文進入歷史與延遲統計。
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct LiveState {
    pub running:bool, pub status:String, pub captions:VecDeque<Caption>, pub preview:Option<Caption>,
    pub translation_preview:Option<Caption>, pub last_first_token_ms:f64, pub draft_updates_skipped:usize,
    pub error:Option<String>, pub translation_device:String, pub speech_device:String, pub hardware_fallback:Option<String>, pub peak:f32, pub waveform:Vec<f32>, pub queued:usize,
    pub overloads:usize, pub average_ms:f64, pub p95_ms:f64,
    pub last_speech_ms:f64, pub last_translation_ms:f64, pub last_audio_ms:f64, pub last_speech_queue_ms:f64, pub last_translation_queue_ms:f64,
    #[serde(skip)] latencies:VecDeque<f64>,
}
impl Default for LiveState {
    fn default()->Self {Self{running:false,status:"已停止 · 尚未擷取音訊".into(),captions:VecDeque::new(),preview:None,translation_preview:None,last_first_token_ms:0.0,draft_updates_skipped:0,error:None,translation_device:"未載入".into(),speech_device:"未載入".into(),hardware_fallback:None,peak:0.0,waveform:vec![0.0;64],queued:0,overloads:0,average_ms:0.0,p95_ms:0.0,last_speech_ms:0.0,last_translation_ms:0.0,last_audio_ms:0.0,last_speech_queue_ms:0.0,last_translation_queue_ms:0.0,latencies:VecDeque::new()}}
}
impl LiveState {
    /// 原文辨識一完成就公開，不等待上一段翻譯結束。
    pub fn begin_caption(&mut self,caption:Caption) {self.preview=Some(caption);}
    /// 舊暫譯不能蓋過新暫譯或已完成字幕；修訂不加入歷史與正式統計。
    pub fn update_translation_preview(&mut self,caption:Caption) {
        if self.captions.back().is_some_and(|c|c.session_id==caption.session_id && c.sequence>=caption.sequence) {return;}
        if self.translation_preview.as_ref().is_some_and(|c|c.session_id==caption.session_id && c.sequence>caption.sequence) {return;}
        self.translation_preview=Some(caption);
    }
    /// 舊片段的譯文完成時，不移除較新片段正在更新的原文。
    pub fn complete_caption(&mut self,caption:Caption) {
        if self.preview.as_ref().is_some_and(|p|p.session_id==caption.session_id && p.sequence==caption.sequence) {self.preview=None;}
        if self.translation_preview.as_ref().is_some_and(|p|p.session_id==caption.session_id && p.sequence<=caption.sequence) {self.translation_preview=None;}
        self.latencies.push_back(caption.end_to_end_ms);while self.latencies.len()>500 {self.latencies.pop_front();}
        let mut sorted=self.latencies.iter().copied().collect::<Vec<_>>();sorted.sort_by(f64::total_cmp);
        self.average_ms=sorted.iter().sum::<f64>()/sorted.len() as f64;
        self.p95_ms=sorted[((sorted.len() as f64*0.95).ceil() as usize).saturating_sub(1)];
        self.captions.push_back(caption);while self.captions.len()>100 {self.captions.pop_front();}
    }
}
fn live(shared:&Arc<Mutex<LiveState>>)->MutexGuard<'_,LiveState> {shared.lock().unwrap_or_else(|e|e.into_inner())}

struct TranslationJob {caption:Caption,captured_at:Instant,duration:f64,queued_at:Instant,partial:bool}

/// 所有子執行緒都在取消模型 I/O 後 join；錯誤與 panic 也走同一清理流程。
struct Workers {active:Arc<AtomicBool>,processes:Processes,threads:Vec<JoinHandle<()>>}
impl Drop for Workers {
    fn drop(&mut self) {
        self.active.store(false,Ordering::Release);self.processes.stop();
        for worker in self.threads.drain(..) {let _=worker.join();}
    }
}

fn pressure(shared:&Arc<Mutex<LiveState>>,audio:&LatestQueue<Segment>,text:&LatestQueue<TranslationJob>) {
    let(a,ad)=audio.stats();let(t,td)=text.stats();let mut state=live(shared);
    state.queued=a+t;state.overloads=ad+td;
    state.draft_updates_skipped=audio.revisions()+text.revisions();
}

/// 不讓背景 panic 演變為無聲停工；錯誤只保留在本工作階段與安全診斷。
fn fail(shared:&Arc<Mutex<LiveState>>,active:&AtomicBool,processes:&Processes,diagnostics:&Diagnostics,stage:&str,error:String) {
    if active.swap(false,Ordering::AcqRel) {
        diagnostics.event(stage,"failed",None,None);
        {let mut state=live(shared);state.error=Some(error.clone());state.status=error;}
        processes.stop();
    }
}
fn guarded(work:impl FnOnce()->Result<(),String>)->Result<(),String> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_|Err("背景核心發生內部錯誤，已停止工作階段；請查看 diagnostics".into()))
}

/// 語音辨識與翻譯分成兩個有界階段，慢翻譯不堵住音訊與原文更新。
fn run_session(root:PathBuf,mut settings:Settings,store:Store,shared:Arc<Mutex<LiveState>>,active:Arc<AtomicBool>,processes:Processes,diagnostics:Diagnostics)->Result<(),String> {
    let mut workers=Workers{active:active.clone(),processes:processes.clone(),threads:Vec::new()};
    let speech=match Whisper::start(&settings,&root,&processes){
        Ok(speech)=>speech,
        Err(error) if settings.auto_hardware && settings.speech_backend=="cuda" && active.load(Ordering::Acquire)=>{
            settings=crate::hardware::cpu_fallback(&settings,&root).ok_or_else(||format!("CUDA 引擎啟動失敗：{error}；CPU 備援未齊全，請到 AI 模型按安裝自動建議"))?;
            live(&shared).hardware_fallback=Some("CUDA 引擎啟動失敗，本次改用 CPU 備援；停止後可重新偵測".into());
            diagnostics.event("speech","cpu_fallback",None,None);Whisper::start(&settings,&root,&processes)?
        },
        Err(error)=>return Err(error),
    };
    live(&shared).speech_device=if settings.speech_backend=="cuda"{"CUDA 引擎（未量測 GPU 使用率）"}else{"CPU"}.into();
    live(&shared).status="正在載入免費離線翻譯套件".into();
    let translator=if settings.translation_provider=="local" {Some(LocalTranslator::start(&settings,&root,&processes)?)} else {None};
    live(&shared).translation_device=translator.as_ref().map(|t|t.device()).unwrap_or_else(||"僅原文".into());
    let translation_model=translator.as_ref().map(|t|t.model_name()).unwrap_or("僅辨識原文");
    if !active.load(Ordering::Acquire) {return Ok(());}
    diagnostics.event("pipeline","ready",None,None);
    let audio=Arc::new(LatestQueue::<Segment>::new(settings.queue_limit));
    let text=Arc::new(LatestQueue::<TranslationJob>::new(settings.queue_limit));
    let input=audio.clone();let text_meter=text.clone();let input_active=active.clone();let input_shared=shared.clone();
    let input_processes=processes.clone();let input_diagnostics=diagnostics.clone();let device=settings.audio_device_id.clone();
    let mut segmenter=Segmenter::new(settings.clone());
    workers.threads.push(thread::Builder::new().name("WASAPI Loopback".into()).spawn(move|| {
        let result=guarded(||capture::run(&device,input_active.clone(),|samples| {
            {let mut state=live(&input_shared);state.peak=samples.iter().fold(0.0f32,|a,b|a.max(b.abs()));
             state.waveform=(0..64).map(|i|samples.get(i*samples.len()/64).copied().unwrap_or(0.0)).collect();}
            for segment in segmenter.push(&samples) {input.push_ranked(segment,|s|u8::from(!s.partial));}
            pressure(&input_shared,&input,&text_meter);
        },|message| {if live(&input_shared).error.is_none(){live(&input_shared).status=message;}}));
        if let Err(error)=result {fail(&input_shared,&input_active,&input_processes,&input_diagnostics,"audio",error);}
        input.close();
    }).map_err(|_|"無法建立音訊執行緒")?);

    if let Some(mut translator)=translator {
        let output=text.clone();let audio_meter=audio.clone();let output_active=active.clone();let output_shared=shared.clone();
        let output_processes=processes.clone();let output_diagnostics=diagnostics.clone();let output_store=store.clone();let output_settings=settings.clone();
        workers.threads.push(thread::Builder::new().name("Local translation".into()).spawn(move|| {
            let result=guarded(|| {
                while output_active.load(Ordering::Acquire) {
                    let Some(mut job)=output.latest_ranked(Duration::from_millis(100),|s|u8::from(!s.partial)) else {continue;};
                    pressure(&output_shared,&audio_meter,&output);
                    let queued_ms=job.queued_at.elapsed().as_secs_f64()*1000.0;live(&output_shared).last_translation_queue_ms=queued_ms;
                    output_diagnostics.event("translation_queue","completed",None,Some(queued_ms));
                    live(&output_shared).status="原文已更新 · 本機翻譯中".into();
                    let clock=Instant::now();
                    let template=job.caption.clone();let mut first=true;
                    let mut on_partial=|value:&str| {
                        if !output_active.load(Ordering::Acquire){return;}
                        let mut state=live(&output_shared);
                        if first {state.last_first_token_ms=clock.elapsed().as_secs_f64()*1000.0;first=false;}
                        let mut preview=template.clone();preview.translation=value.into();
                        state.update_translation_preview(preview);state.status="暫譯更新中 · 句尾仍可能修正".into();
                    };
                    job.caption.translation=translator.translate(&job.caption.source,&job.caption.language,&output_store.terms(&output_settings.dictionary_profile)?,!job.partial,&mut on_partial)?;
                    live(&output_shared).translation_device=translator.device();
                    job.caption.translation_ms=clock.elapsed().as_secs_f64()*1000.0;
                    live(&output_shared).last_translation_ms=job.caption.translation_ms;
                    job.caption.end_to_end_ms=job.captured_at.elapsed().as_secs_f64()*1000.0+job.duration*1000.0;
                    if !output_active.load(Ordering::Acquire) {break;}
                    if job.partial {live(&output_shared).update_translation_preview(job.caption);continue;}
                    if output_settings.save_history {output_store.save_caption(&job.caption)?;}
                    let mut state=live(&output_shared);state.complete_caption(job.caption);state.status="譯文已更新 · 等待下一段語音".into();
                }
                Ok(())
            });
            if let Err(error)=result {fail(&output_shared,&output_active,&output_processes,&output_diagnostics,"translation",error);}
        }).map_err(|_|"無法建立翻譯執行緒")?);
    }

    let session_id=format!("{}-{}",chrono::Utc::now().timestamp_micros(),std::process::id());
    let mut context=Context::new(settings.context_characters);
    let mut last_draft:Option<(u64,String)>=None;
    while active.load(Ordering::Acquire) {
        let Some(segment)=audio.latest_ranked(Duration::from_millis(100),|s|u8::from(!s.partial)) else {continue;};
        pressure(&shared,&audio,&text);
        let queued_ms=segment.captured_at.elapsed().as_secs_f64()*1000.0;
        {let mut state=live(&shared);state.last_speech_queue_ms=queued_ms;state.last_audio_ms=(segment.end_seconds-segment.start_seconds)*1000.0;}
        diagnostics.event("speech_queue","completed",None,Some(queued_ms));
        live(&shared).status="本機語音辨識中".into();let clock=Instant::now();
        let(recognized,language)=speech.recognize(&segment.samples,&settings.source_language)?;
        let speech_ms=clock.elapsed().as_secs_f64()*1000.0;live(&shared).last_speech_ms=speech_ms;
        if !active.load(Ordering::Acquire) {break;}
        if !crate::providers::speech_text_usable(&recognized,segment.samples.len()){
            diagnostics.event("speech","unstable_length_rejected",None,None);live(&shared).status="辨識回應過長，等待下一次修訂".into();continue;
        }
        let source=if segment.partial {context.clone().deduplicate(&recognized,segment.start_seconds,segment.end_seconds)}else{context.deduplicate(&recognized,segment.start_seconds,segment.end_seconds)};
        if source.is_empty() {continue;}
        if segment.partial && last_draft.as_ref()==Some(&(segment.sequence,source.clone())) {continue;}
        if segment.partial {last_draft=Some((segment.sequence,source.clone()));}else{last_draft=None;}
        let duration=segment.end_seconds-segment.start_seconds;
        let caption=Caption{session_id:session_id.clone(),sequence:segment.sequence,start_seconds:segment.start_seconds,end_seconds:segment.end_seconds,
            translation:if settings.translation_provider=="source"{source.clone()}else{String::new()},source,language,speech_model:"whisper.cpp".into(),
            translation_model:translation_model.into(),
            speech_ms,translation_ms:0.0,
            end_to_end_ms:segment.captured_at.elapsed().as_secs_f64()*1000.0+duration*1000.0,source_device:settings.device_name.clone()};
        if settings.translation_provider=="local" {
            live(&shared).begin_caption(caption.clone());
            text.push_ranked(TranslationJob{caption,captured_at:segment.captured_at,duration,queued_at:Instant::now(),partial:segment.partial},|s|u8::from(!s.partial));
        } else {
            if settings.save_history {store.save_caption(&caption)?;}
            live(&shared).complete_caption(caption);
        }
        pressure(&shared,&audio,&text);
    }
    audio.close();text.close();Ok(())
}

/// 工作階段完整釋放後才允許再開始；模型錯誤不關閉應用程式視窗。
pub struct Session {active:Arc<AtomicBool>,stop_requested:Arc<AtomicBool>,processes:Processes,worker:Option<JoinHandle<()>>}
impl Session {
    pub fn start(root:PathBuf,mut settings:Settings,store:Store,shared:Arc<Mutex<LiveState>>)->Result<Self,String> {
        settings.validate()?;
        if !cfg!(target_os="windows") {return Err("此版本的原生音訊來源尚未接入本平台".into());}
        if settings.local_server_path.is_empty() || settings.local_model_path.is_empty() {return Err("請先到 AI 模型頁安裝免費本機辨識引擎與模型".into());}
        let active=Arc::new(AtomicBool::new(true));let stop_requested=Arc::new(AtomicBool::new(false));let stopping=stop_requested.clone();let processes=Processes::new();
        {let mut state=live(&shared);state.running=true;state.status="正在載入本機模型".into();state.error=None;state.preview=None;state.translation_preview=None;state.last_first_token_ms=0.0;state.draft_updates_skipped=0;state.speech_device="載入中".into();state.translation_device="未載入".into();state.hardware_fallback=None;state.captions.clear();state.overloads=0;state.queued=0;state.average_ms=0.0;state.p95_ms=0.0;state.last_speech_ms=0.0;state.last_translation_ms=0.0;state.last_audio_ms=0.0;state.last_speech_queue_ms=0.0;state.last_translation_queue_ms=0.0;state.latencies.clear();}
        let running=active.clone();let children=processes.clone();let diagnostics=Diagnostics::new(&root);let start_state=shared.clone();
        diagnostics.event("pipeline","starting",None,None);
        let worker=thread::Builder::new().name("LiveCaption inference".into()).spawn(move|| {
            let result=guarded(||run_session(root,settings,store,shared.clone(),running.clone(),children.clone(),diagnostics.clone()));
            // run_session 的清理會設定取消，因此直接檢查尚未記錄的錯誤。
            if let Err(error)=result {
                let mut state=live(&shared);
                if !stopping.load(Ordering::Acquire) && state.error.is_none() {state.error=Some(error);diagnostics.event("pipeline","failed",None,None);}
            }
            children.stop();running.store(false,Ordering::Release);
            let mut state=live(&shared);state.running=false;state.queued=0;state.preview=None;state.translation_preview=None;state.peak=0.0;state.waveform.fill(0.0);
            state.status=state.error.clone().unwrap_or_else(||"已停止 · 沒有擷取音訊".into());
            diagnostics.event("pipeline","stopped",None,None);
        }).map_err(|_|{let mut state=live(&start_state);state.running=false;state.status="無法建立字幕工作階段".into();state.status.clone()})?;
        Ok(Self{active,stop_requested,processes,worker:Some(worker)})
    }
    /// 取消先解除本程式啟動的推論 I/O，再等待背景工作結束。
    pub fn stop(&mut self) {self.stop_requested.store(true,Ordering::Release);self.active.store(false,Ordering::Release);self.processes.stop();if let Some(worker)=self.worker.take(){let _=worker.join();}}
    pub fn running(&self)->bool {self.active.load(Ordering::Acquire)}
}
impl Drop for Session {fn drop(&mut self){self.stop();}}
