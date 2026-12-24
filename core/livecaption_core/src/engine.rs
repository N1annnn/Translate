use crate::{audio::Segmenter, capture, config::Settings, providers::{Processes,Translator,Whisper}, store::Store, text::{Caption,Context}};
use serde::Serialize;
use std::{collections::VecDeque, path::PathBuf, sync::{Arc,Mutex,mpsc::{sync_channel,RecvTimeoutError},atomic::{AtomicBool,AtomicUsize,Ordering}}, thread::{self,JoinHandle},time::{Duration,Instant}};

/// UI 只讀真正的工作階段結果，不建立展示字幕或模擬效能數值。
#[derive(Serialize)]
#[serde(rename_all="camelCase")]
pub struct LiveState {
    pub running:bool, pub status:String, pub captions:VecDeque<Caption>, pub peak:f32,
    pub waveform:Vec<f32>, pub queued:usize, pub overloads:usize, pub average_ms:f64, pub p95_ms:f64,
    #[serde(skip)] latencies:VecDeque<f64>,
}
impl Default for LiveState {
    /// 未擷取時只顯示零音量及空白字幕。
    fn default()->Self {Self{running:false,status:"已停止 · 尚未擷取音訊".into(),captions:VecDeque::new(),peak:0.0,waveform:vec![0.0;64],queued:0,overloads:0,average_ms:0.0,p95_ms:0.0,latencies:VecDeque::new()}}
}

/// 工作階段擁有模型與音訊執行緒，停止完成後才允許重啟。
pub struct Session { active:Arc<AtomicBool>, processes:Processes, worker:Option<JoinHandle<()>> }
impl Session {
    /// 載入模型與推論在背景執行，Flutter 不承擔音訊處理工作。
    pub fn start(root:PathBuf,settings:Settings,store:Store,shared:Arc<Mutex<LiveState>>)->Result<Self,String> {
        if !cfg!(target_os="windows") {return Err("此版本的原生音訊來源尚未接入本平台".into());}
        if settings.local_server_path.is_empty() || settings.local_model_path.is_empty() {return Err("請先到 AI 模型頁安裝免費本機辨識引擎與模型".into());}
        let active=Arc::new(AtomicBool::new(true)); let processes=Processes::new();
        let running=active.clone(); let children=processes.clone();
        {let mut state=shared.lock().unwrap();state.running=true;state.status="正在載入本機模型".into();state.overloads=0;state.queued=0;state.latencies.clear();}
        let worker=thread::Builder::new().name("LiveCaption inference".into()).spawn(move|| {
            let result=(|| {
                let speech=Whisper::start(&settings,&root,&children)?;
                let mut translator=if settings.translation_provider=="local" {Some(Translator::start(&settings,&root,&children)?)} else {None};
                if !running.load(Ordering::Relaxed) {return Ok::<(),String>(());}
                let (sender,receiver)=sync_channel(settings.queue_limit);
                let pending=Arc::new(AtomicUsize::new(0)); let input_pending=pending.clone();
                let capture_active=running.clone(); let meter=shared.clone(); let status=shared.clone();
                let device=settings.audio_device_id.clone(); let mut segmenter=Segmenter::new(settings.clone());
                let capture=thread::Builder::new().name("WASAPI Loopback".into()).spawn(move|| {
                    capture::run(&device,capture_active,|samples| {
                        {
                            let mut live=meter.lock().unwrap(); live.peak=samples.iter().fold(0.0f32,|a,b|a.max(b.abs()));
                            live.waveform=(0..64).map(|i|samples.get(i*samples.len()/64.max(1)).copied().unwrap_or(0.0)).collect();
                        }
                        for segment in segmenter.push(&samples) {
                            input_pending.fetch_add(1,Ordering::Relaxed);
                            if sender.try_send(segment).is_err() {
                                input_pending.fetch_sub(1,Ordering::Relaxed);
                                let mut live=meter.lock().unwrap(); live.overloads+=1; live.status="佇列滿載，已略過片段；請改用較小模型".into();
                            }
                            meter.lock().unwrap().queued=input_pending.load(Ordering::Relaxed);
                        }
                    },|message| {status.lock().unwrap().status=message;})
                }).map_err(|e|e.to_string())?;
                let session_id=format!("{}-{}",chrono::Utc::now().timestamp_micros(),std::process::id());
                let mut context=Context::new(settings.context_characters);
                while running.load(Ordering::Relaxed) {
                    let segment=match receiver.recv_timeout(Duration::from_millis(100)) {Ok(s)=>s,Err(RecvTimeoutError::Timeout)=>continue,Err(_)=>break};
                    pending.fetch_sub(1,Ordering::Relaxed); shared.lock().unwrap().queued=pending.load(Ordering::Relaxed);
                    let work=(|| {
                        shared.lock().unwrap().status="本機語音辨識中".into(); let clock=Instant::now();
                        let (text,language)=speech.recognize(&segment.samples,&settings.source_language)?; let speech_ms=clock.elapsed().as_secs_f64()*1000.0;
                        let source=context.deduplicate(&text,segment.start_seconds,segment.end_seconds); if source.is_empty() {return Ok::<(),String>(());}
                        let clock=Instant::now(); shared.lock().unwrap().status="本機翻譯中".into();
                        let translation=if let Some(provider)=translator.as_mut() {provider.translate(&source,&language,&store.terms(&settings.dictionary_profile)?)?} else {source.clone()};
                        let translation_ms=clock.elapsed().as_secs_f64()*1000.0;
                        let caption=Caption{session_id:session_id.clone(),sequence:segment.sequence,start_seconds:segment.start_seconds,end_seconds:segment.end_seconds,
                            source,translation,language,speech_model:"whisper.cpp".into(),translation_model:if translator.is_some(){"Argos + OpenCC"}else{"僅辨識原文"}.into(),
                            speech_ms,translation_ms,end_to_end_ms:segment.captured_at.elapsed().as_secs_f64()*1000.0+(segment.end_seconds-segment.start_seconds)*1000.0,source_device:settings.device_name.clone()};
                        context.add(&caption.source,&caption.translation); if settings.save_history {store.save_caption(&caption)?;}
                        let mut live=shared.lock().unwrap();live.latencies.push_back(caption.end_to_end_ms);while live.latencies.len()>500 {live.latencies.pop_front();}
                        let mut sorted=live.latencies.iter().copied().collect::<Vec<_>>();sorted.sort_by(f64::total_cmp);
                        live.average_ms=sorted.iter().sum::<f64>()/sorted.len() as f64;live.p95_ms=sorted[((sorted.len() as f64*0.95).ceil() as usize).saturating_sub(1)];
                        live.captions.push_back(caption);while live.captions.len()>100 {live.captions.pop_front();}live.status="等待下一段語音".into();Ok(())
                    })();
                    if let Err(error)=work {if running.load(Ordering::Relaxed) {shared.lock().unwrap().status=error;}}
                }
                let _=capture.join();Ok(())
            })();
            children.stop();let mut live=shared.lock().unwrap();live.running=false;live.queued=0;live.peak=0.0;live.waveform.fill(0.0);
            live.status=match result {Err(error) if running.load(Ordering::Relaxed)=>error,_=>"已停止 · 沒有擷取音訊".into()};running.store(false,Ordering::Relaxed);
        }).map_err(|e|e.to_string())?;
        Ok(Self{active,processes,worker:Some(worker)})
    }
    /// 先取消模型 I/O 再等待來源與推論釋放，避免殘留背景錄音。
    pub fn stop(&mut self) {self.active.store(false,Ordering::Relaxed);self.processes.stop();if let Some(worker)=self.worker.take(){let _=worker.join();}}
    /// 判斷工作階段是否仍有效，失敗後允許明確重啟。
    pub fn running(&self)->bool {self.active.load(Ordering::Relaxed)}
}
impl Drop for Session {fn drop(&mut self){self.stop();}}
