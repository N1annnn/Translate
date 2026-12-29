use crate::{audio::encode_wav, config::Settings, diagnostics::Diagnostics, text::Term};
use reqwest::blocking::{Client, multipart};
use serde_json::{json, Value};
use std::{io::{BufRead, BufReader, Read, Write}, net::{TcpListener,TcpStream}, path::Path,
    process::{Child,ChildStdin,Command,Stdio}, sync::{Arc,Mutex,atomic::{AtomicBool,Ordering},mpsc::{sync_channel,Receiver,RecvTimeoutError,SyncSender}}, thread::{self,JoinHandle}, time::{Duration,Instant}};

const MAX_RESPONSE: usize = 100_000;

/// 僅持有本程式建立的行程，停止時不依名稱終止其他程式。
#[derive(Clone)]
pub struct Processes { children:Arc<Mutex<Vec<Arc<Mutex<Child>>>>>, stopped:Arc<AtomicBool> }
impl Processes {
    /// 新工作階段建立自己的行程集合。
    pub fn new()->Self {Self{children:Arc::new(Mutex::new(Vec::new())),stopped:Arc::new(AtomicBool::new(false))}}
    /// 註冊之後由停止操作與析構保證釋放。
    fn add(&self,mut child:Child)->Arc<Mutex<Child>> {
        let mut children=self.children.lock().unwrap();
        if self.stopped.load(Ordering::Relaxed) {let _=child.kill();let _=child.wait();}
        let child=Arc::new(Mutex::new(child));children.push(child.clone());child
    }
    /// 中止本工作階段的推論，解除 HTTP 與 stdin 等待。
    pub fn stop(&self) {self.stopped.store(true,Ordering::Relaxed);for child in self.children.lock().unwrap().iter() {if let Ok(mut child)=child.lock() {let _=child.kill(); let _=child.wait();}}}
}

/// 常駐本機 whisper.cpp；音訊只送到 127.0.0.1。
pub struct Whisper { client:Client, endpoint:String, child:Arc<Mutex<Child>>, diagnostics:Diagnostics }

/// 啟動未成功也要清掉本次子行程，讓自動 CPU 備援不留下失敗的 CUDA 引擎。
struct PendingSpeech {child:Arc<Mutex<Child>>,ready:bool}
impl Drop for PendingSpeech {
    fn drop(&mut self){if !self.ready {if let Ok(mut child)=self.child.lock(){let _=child.kill();let _=child.wait();}}}
}
impl Whisper {
    /// 驗證實際檔案並載入一次模型，CPU 版本不需要 NVIDIA 或 NPU。
    pub fn start(settings:&Settings,root:&Path,processes:&Processes)->Result<Self,String> {
        let server=Settings::resolve(root,&settings.local_server_path); let model=Settings::resolve(root,&settings.local_model_path);
        if settings.local_server_path.is_empty() || !server.is_file() {return Err("請先安裝選用的本機辨識引擎".into());}
        if settings.local_model_path.is_empty() || !model.is_file() {return Err("請先下載本機辨識模型".into());}
        let probe=TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?; let port=probe.local_addr().map_err(|e| e.to_string())?.port(); drop(probe);
        let mut command=Command::new(&server);
        command.args(["--host","127.0.0.1","--port",&port.to_string(),"--model"]).arg(model).args(["--language","auto"])
            .args(["--threads", &settings.inference_threads().to_string()])
            .current_dir(server.parent().ok_or("引擎位置無效")?).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        hide(&mut command);
        let child=processes.add(command.spawn().map_err(|e|format!("本機引擎無法啟動：{e}"))?);
        let mut pending=PendingSpeech{child:child.clone(),ready:false};
        let diagnostics=Diagnostics::new(root);
        diagnostics.event("speech","process_started",None,None);
        for _ in 0..600 {
            if processes.stopped.load(Ordering::Acquire) {return Err("工作階段已取消".into());}
            if let Some(exit)=child.lock().unwrap().try_wait().map_err(|e|e.to_string())? {
                diagnostics.event("speech","process_exited",exit.code(),None);
                return Err(format!("本機引擎提前結束（退出碼 {:?}），請檢查模型、CPU 相容性與執行依賴",exit.code()));
            }
            if TcpStream::connect_timeout(&format!("127.0.0.1:{port}").parse().unwrap(),Duration::from_millis(100)).is_ok() {
                diagnostics.event("speech","ready",None,None);
                let client=Client::builder().no_proxy().connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs_f64(settings.speech_timeout_seconds)).build().map_err(|e|e.to_string())?;
                pending.ready=true;return Ok(Self{client,endpoint:format!("http://127.0.0.1:{port}/inference"),child,diagnostics});
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err("模型載入超過一分鐘".into())
    }
    /// 回傳文字與實際辨識語言，讓免費離線翻譯支援自動來源語言。
    pub fn recognize(&self,samples:&[f32],language:&str)->Result<(String,String),String> {
        if let Some(exit)=self.child.lock().unwrap().try_wait().map_err(|e|e.to_string())? {
            self.diagnostics.event("speech","process_exited",exit.code(),None);
            return Err(format!("本機辨識引擎已結束（退出碼 {:?}），可停止後重新開始",exit.code()));
        }
        let form=multipart::Form::new().part("file",multipart::Part::bytes(encode_wav(samples)).file_name("segment.wav").mime_str("audio/wav").map_err(|e|e.to_string())?)
            .text("response_format","verbose_json").text("language",language.to_string()).text("temperature","0");
        let clock=Instant::now();
        let response=self.client.post(&self.endpoint).multipart(form).send().and_then(|r|r.error_for_status()).map_err(|e| {
            self.diagnostics.event("speech",if e.is_timeout(){"timeout"}else{"request_failed"},None,None);
            if e.is_timeout(){"本機辨識逾時；請改用較小模型或較短分段".to_string()}else{"本機辨識連線失敗；請查看 diagnostics 的退出碼".to_string()}
        })?;
        let mut bytes=Vec::new();response.take(MAX_RESPONSE as u64+1).read_to_end(&mut bytes).map_err(|_|"辨識回應讀取失敗或逾時")?;
        if bytes.len()>MAX_RESPONSE{return Err("辨識回應超過大小上限".into());}
        let response:Value=serde_json::from_slice(&bytes).map_err(|_|"本機辨識回應格式錯誤")?;
        let text=response["text"].as_str().unwrap_or("").trim().to_string();
        if text.chars().count()>20000 {return Err("辨識回應過長".into());}
        let detected=match response["language"].as_str().unwrap_or(language) {"english"=>"en","korean"=>"ko","japanese"=>"ja","chinese"=>"zh",other=>other}.to_string();
        self.diagnostics.event("speech","completed",None,Some(clock.elapsed().as_secs_f64()*1000.0));
        Ok((text,detected))
    }
}

/// 真正的本機翻譯行程，以 JSON Lines 傳輸文字，不使用雲端服務。
pub struct Translator { input:ChildStdin, output:Receiver<Result<String,String>>, reader:Option<JoinHandle<()>>, child:Arc<Mutex<Child>>, processes:Processes, timeout:Duration, next:u64, diagnostics:Diagnostics, pub device:String }
impl Translator {
    /// 模型、設定、快取均位於明確指定的本機資料夾。
    pub fn start(settings:&Settings,root:&Path,processes:&Processes)->Result<Self,String> {
        let python=Settings::resolve(root,&settings.offline_python_path); let bridge=Settings::resolve(root,&settings.offline_bridge_path);
        let models=Settings::resolve(root,&settings.offline_models_path);
        let offline_status=crate::offline::status(settings,root);if !offline_status.ready{return Err(offline_status.message);}
        let mut command=Command::new(python); command.arg("-u").arg(bridge).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .env("PYTHONIOENCODING","utf-8").env("ARGOS_PACKAGES_DIR",&models).env("XDG_DATA_HOME",models.parent().unwrap_or(root).join(".argos-state/data"))
            .env("XDG_CACHE_HOME",models.parent().unwrap_or(root).join(".argos-state/cache")).env("XDG_CONFIG_HOME",models.parent().unwrap_or(root).join(".argos-state/config"))
            .env("LIVE_CAPTION_TRANSLATION_DEVICE",&settings.translation_device)
            .env("ARGOS_DEVICE_TYPE","cpu").env("ARGOS_MODEL_PROVIDER","OPENNMT").env("ARGOS_CHUNK_TYPE","DEFAULT")
            .env("ARGOS_INTER_THREADS","1").env("ARGOS_INTRA_THREADS",settings.inference_threads().to_string())
            .env("OMP_NUM_THREADS",settings.inference_threads().to_string()).env("MKL_NUM_THREADS",settings.inference_threads().to_string()).env("OPENBLAS_NUM_THREADS",settings.inference_threads().to_string());
        if settings.speech_backend=="cuda" {
            let runtime=Settings::resolve(root,&settings.local_server_path);
            if let Some(directory)=runtime.parent(){command.env("LIVE_CAPTION_CUDA_DIR",directory);}
        }
        hide(&mut command); let mut child=command.spawn().map_err(|e|e.to_string())?;
        let input=child.stdin.take().ok_or("翻譯輸入無法開啟")?; let output=BufReader::new(child.stdout.take().ok_or("翻譯輸出無法開啟")?);
        let child=processes.add(child);let (sender,receiver)=sync_channel(1);
        let reader=thread::Builder::new().name("Argos response".into()).spawn(move||read_lines(output,sender)).map_err(|_|"無法建立翻譯回應執行緒")?;
        let mut provider=Self{input,output:receiver,reader:Some(reader),child,processes:processes.clone(),timeout:Duration::from_secs_f64(settings.translation_timeout_seconds),next:0,diagnostics:Diagnostics::new(root),device:"unknown".into()};
        provider.diagnostics.event("translation","process_started",None,None);
        let response=provider.exchange(json!({"op":"initialize"}),Duration::from_secs(60))?;
        if response["ready"]!=true{return Err("離線翻譯初始化失敗，請檢查套件、模型與 CUDA 設定；可改為 CPU 模式重試".into());}
        provider.device=response["device"].as_str().unwrap_or("unknown").to_string();
        provider.diagnostics.event("translation","ready",None,None);Ok(provider)
    }
    /// 共用字典只傳給本機模型，錯誤不回顯原始文字。
    pub fn translate(&mut self,source:&str,language:&str,glossary:&[Term])->Result<String,String> {
        let clock=Instant::now();
        let value=self.exchange(json!({"source":source,"language":language,"glossary":glossary}),self.timeout)?;
        self.device=value["device"].as_str().unwrap_or(&self.device).to_string();
        if value["error"].is_string(){
            self.diagnostics.event("translation","provider_error",None,None);
            if self.device=="cuda" {return Err("GPU 翻譯執行失敗；請檢查 CUDA 與顯示卡記憶體，或改選自動／CPU 後重試".into());}
        }
        let text=value["translation"].as_str().filter(|s|!s.trim().is_empty()).ok_or("離線翻譯失敗，請確認來源語言及已安裝的模型")?;
        self.diagnostics.event("translation","completed",None,Some(clock.elapsed().as_secs_f64()*1000.0));Ok(text.to_string())
    }

    /// 有上限的可取消等待，回應以序號配對，不無限卡住 UI 或下次字幕。
    fn exchange(&mut self,mut request:Value,timeout:Duration)->Result<Value,String>{
        self.next+=1;request["requestId"]=json!(self.next);
        let encoded=request.to_string();
        if encoded.len()>MAX_RESPONSE{return Err("離線翻譯輸入超過大小上限，請縮短片段或減少字典項目".into());}
        writeln!(self.input,"{encoded}").and_then(|_|self.input.flush()).map_err(|_|"離線翻譯輸入已關閉")?;
        let deadline=Instant::now()+timeout;
        loop {
            if self.processes.stopped.load(Ordering::Acquire){return Err("工作階段已取消".into());}
            let remaining=deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero(){self.diagnostics.event("translation","timeout",None,None);return Err("離線翻譯逾時；已停止本次工作階段，可改用較短分段後重試".into());}
            match self.output.recv_timeout(remaining.min(Duration::from_millis(100))){
                Ok(Ok(line))=>{
                    let response:Value=serde_json::from_str(&line).map_err(|_|"離線翻譯格式錯誤")?;
                    if response["requestId"].as_u64()!=Some(self.next){return Err("離線翻譯回應序號不符，請更新 bridge 後重試".into());}
                    return Ok(response);
                },
                Ok(Err(error))=>return Err(error),
                Err(RecvTimeoutError::Timeout)=>{},
                Err(RecvTimeoutError::Disconnected)=>{
                    let exit=self.child.lock().unwrap().try_wait().ok().flatten().and_then(|s|s.code());
                    self.diagnostics.event("translation","process_exited",exit,None);
                    return Err(format!("離線翻譯引擎已結束（退出碼 {exit:?}）；請查看 diagnostics"));
                }
            }
        }
    }
}

impl Drop for Translator {
    fn drop(&mut self){
        {let mut child=self.child.lock().unwrap_or_else(|e|e.into_inner());let _=child.kill();let _=child.wait();}
        if let Some(reader)=self.reader.take(){let _=reader.join();}
    }
}

/// 配置回應記憶體之前先限制行長，非預期多行不讓讀取執行緒卡在 send。
fn read_lines(mut reader:impl BufRead,sender:SyncSender<Result<String,String>>){
    loop {
        let mut bytes=Vec::new();
        match reader.by_ref().take(MAX_RESPONSE as u64+1).read_until(b'\n',&mut bytes){
            Ok(0)=>return,
            Ok(_) if bytes.len()>MAX_RESPONSE=>{let _=sender.try_send(Err("離線翻譯回應超過大小上限".into()));return;},
            Ok(_)=>match String::from_utf8(bytes){
                Ok(line)=>if sender.try_send(Ok(line)).is_err(){return;},
                Err(_)=>{let _=sender.try_send(Err("離線翻譯回應不是 UTF-8".into()));return;}
            },
            Err(_)=>{let _=sender.try_send(Err("離線翻譯回應讀取失敗".into()));return;}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 直接執行產品回應讀取器；不啟動模型或使用使用者字幕。
    #[test]
    fn response_is_bounded_and_utf8_checked(){
        for bytes in [vec![b'x';MAX_RESPONSE+100],vec![0xff,b'\n']]{let(tx,rx)=sync_channel(1);read_lines(std::io::Cursor::new(bytes),tx);assert!(rx.recv().unwrap().is_err());}
        let(tx,rx)=sync_channel(1);read_lines(std::io::Cursor::new(b"{\"translation\":\"ok\"}\n"),tx);assert!(rx.recv().unwrap().unwrap().contains("translation"));
    }

    /// 啟動真正 Python 子行程注入協定故障；這是清理／取消測試，不是模型品質測試。
    #[test]
    #[ignore = "需由 scripts/test.ps1 提供專案 Python 路徑後明確執行"]
    fn sidecar_faults_and_cancellation_do_not_hang(){
        let python=std::env::var("LIVECAPTION_TEST_PYTHON").expect("需要測試 Python");
        let root=std::env::current_dir().unwrap().join("../../artifacts/sidecar-fault-tests").join(format!("{}-{}",std::process::id(),chrono::Utc::now().timestamp_micros()));
        std::fs::create_dir_all(&root).unwrap();let root=root.canonicalize().unwrap();let bridge=root.join("fault_bridge.py");
        // 套件檔案為協定測試替身，Python 不載入模型，不代表翻譯品質驗證。
        std::fs::create_dir_all(root.join("fixture/model")).unwrap();std::fs::write(root.join("fixture/metadata.json"),b"{}").unwrap();std::fs::write(root.join("fixture/model/model.bin"),b"fixture").unwrap();
        std::fs::write(&bridge,r#"import sys,json,time
for line in sys.stdin:
    request=json.loads(line)
    if request.get('op')=='initialize':
        response={'ready':True,'requestId':request['requestId']}
    elif request['source']=='exit':
        sys.exit(42)
    elif request['source']=='hang':
        time.sleep(120)
        response={}
    elif request['source']=='large':
        print('x'*200000,flush=True)
        continue
    else:
        response={'translation':'unit','requestId':-1}
    print(json.dumps(response),flush=True)
"#).unwrap();
        let mut settings=Settings::default();settings.offline_python_path=python;settings.offline_bridge_path=bridge.to_string_lossy().into();settings.offline_models_path=root.to_string_lossy().into();
        for fault in ["exit","hang","large","bad-id"]{
            let processes=Processes::new();let mut translator=Translator::start(&settings,&root,&processes).unwrap();translator.timeout=Duration::from_millis(100);
            let child=translator.child.clone();let clock=Instant::now();assert!(translator.translate(fault,"en",&[]).is_err());drop(translator);
            assert!(clock.elapsed()<Duration::from_secs(3));assert!(child.lock().unwrap().try_wait().unwrap().is_some());processes.stop();
        }
        let processes=Processes::new();let mut translator=Translator::start(&settings,&root,&processes).unwrap();
        let cancel=processes.clone();let clock=Instant::now();let worker=thread::spawn(move||{thread::sleep(Duration::from_millis(100));cancel.stop();});
        assert!(translator.translate("hang","en",&[]).is_err());drop(translator);worker.join().unwrap();assert!(clock.elapsed()<Duration::from_secs(3));
    }
}

/// 背景模型行程不建立終端機視窗。
fn hide(command:&mut Command) {
    #[cfg(target_os="windows")]
    {use std::os::windows::process::CommandExt; command.creation_flags(0x08000000);}
    #[cfg(not(target_os="windows"))]
    {let _=command;}
}

/// 執行既有語音檔的本機診斷，不使用 API Key 或付費請求。
pub fn speech_smoke(settings:&Settings,root:&Path,path:&Path)->Result<Value,String> {
    let samples=crate::audio::decode_wav(&std::fs::read(path).map_err(|e|e.to_string())?)?;
    let processes=Processes::new(); let clock=Instant::now();
    let result=(|| {
        let whisper=Whisper::start(settings,root,&processes)?;
        let (text,language)=whisper.recognize(&samples,"auto")?;
        if text.is_empty() {return Err("辨識結果為空".into());}
        let translation=if settings.translation_provider=="local" {Translator::start(settings,root,&processes)?.translate(&text,&language,&[])?} else {text.clone()};
        Ok(json!({"source":text,"language":language,"translation":translation,"audioSeconds":samples.len() as f64/16000.0,"elapsedMs":clock.elapsed().as_secs_f64()*1000.0,"paidRequests":false}))
    })(); processes.stop(); result
}
