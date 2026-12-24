use crate::{audio::encode_wav, config::Settings, text::Term};
use reqwest::blocking::{Client, multipart};
use serde_json::{json, Value};
use std::{io::{BufRead, BufReader, Write}, net::{TcpListener,TcpStream}, path::Path,
    process::{Child,ChildStdin,Command,Stdio}, sync::{Arc,Mutex,atomic::{AtomicBool,Ordering}}, thread, time::{Duration,Instant}};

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
pub struct Whisper { client:Client, endpoint:String }
impl Whisper {
    /// 驗證實際檔案並載入一次模型，CPU 版本不需要 NVIDIA 或 NPU。
    pub fn start(settings:&Settings,root:&Path,processes:&Processes)->Result<Self,String> {
        let server=Settings::resolve(root,&settings.local_server_path); let model=Settings::resolve(root,&settings.local_model_path);
        if settings.local_server_path.is_empty() || !server.is_file() {return Err("請先安裝本機 CPU 辨識引擎".into());}
        if settings.local_model_path.is_empty() || !model.is_file() {return Err("請先下載本機辨識模型".into());}
        let probe=TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?; let port=probe.local_addr().map_err(|e| e.to_string())?.port(); drop(probe);
        let mut command=Command::new(&server);
        command.args(["--host","127.0.0.1","--port",&port.to_string(),"--model"]).arg(model).args(["--language","auto"])
            .current_dir(server.parent().ok_or("引擎位置無效")?).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        hide(&mut command);
        let child=processes.add(command.spawn().map_err(|e|format!("本機引擎無法啟動：{e}"))?);
        for _ in 0..600 {
            if child.lock().unwrap().try_wait().map_err(|e|e.to_string())?.is_some() {return Err("本機引擎提前結束，請檢查模型與執行依賴".into());}
            if TcpStream::connect_timeout(&format!("127.0.0.1:{port}").parse().unwrap(),Duration::from_millis(100)).is_ok() {
                return Ok(Self{client:Client::builder().timeout(Duration::from_secs(120)).build().map_err(|e|e.to_string())?,endpoint:format!("http://127.0.0.1:{port}/inference")});
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err("模型載入超過一分鐘".into())
    }
    /// 回傳文字與實際辨識語言，讓免費離線翻譯支援自動來源語言。
    pub fn recognize(&self,samples:&[f32],language:&str)->Result<(String,String),String> {
        let form=multipart::Form::new().part("file",multipart::Part::bytes(encode_wav(samples)).file_name("segment.wav").mime_str("audio/wav").map_err(|e|e.to_string())?)
            .text("response_format","verbose_json").text("language",language.to_string()).text("temperature","0");
        let response:Value=self.client.post(&self.endpoint).multipart(form).send().and_then(|r|r.error_for_status()).and_then(|r|r.json()).map_err(|e|e.without_url().to_string())?;
        let text=response["text"].as_str().unwrap_or("").trim().to_string();
        if text.chars().count()>20000 {return Err("辨識回應過長".into());}
        let detected=match response["language"].as_str().unwrap_or(language) {"english"=>"en","korean"=>"ko","japanese"=>"ja","chinese"=>"zh",other=>other}.to_string();
        Ok((text,detected))
    }
}

/// 真正的本機翻譯行程，以 JSON Lines 傳輸文字，不使用雲端服務。
pub struct Translator { input:ChildStdin, output:BufReader<std::process::ChildStdout> }
impl Translator {
    /// 模型、設定、快取均位於明確指定的本機資料夾。
    pub fn start(settings:&Settings,root:&Path,processes:&Processes)->Result<Self,String> {
        let python=Settings::resolve(root,&settings.offline_python_path); let bridge=Settings::resolve(root,&settings.offline_bridge_path);
        let models=Settings::resolve(root,&settings.offline_models_path);
        if settings.offline_python_path.is_empty() || !python.is_file() || !bridge.is_file() || !models.is_dir() {return Err("請先執行 scripts/setup-offline.ps1 安裝免費翻譯模型".into());}
        let mut command=Command::new(python); command.arg("-u").arg(bridge).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .env("PYTHONIOENCODING","utf-8").env("ARGOS_PACKAGES_DIR",&models).env("XDG_DATA_HOME",models.parent().unwrap_or(root).join(".argos-state/data"))
            .env("XDG_CACHE_HOME",models.parent().unwrap_or(root).join(".argos-state/cache")).env("XDG_CONFIG_HOME",models.parent().unwrap_or(root).join(".argos-state/config"))
            .env("ARGOS_DEVICE_TYPE","cpu").env("ARGOS_MODEL_PROVIDER","OPENNMT").env("ARGOS_CHUNK_TYPE","NONE");
        hide(&mut command); let mut child=command.spawn().map_err(|e|e.to_string())?;
        let input=child.stdin.take().ok_or("翻譯輸入無法開啟")?; let output=BufReader::new(child.stdout.take().ok_or("翻譯輸出無法開啟")?);
        processes.add(child); Ok(Self{input,output})
    }
    /// 共用字典只傳給本機模型，錯誤不回顯原始文字。
    pub fn translate(&mut self,source:&str,language:&str,glossary:&[Term])->Result<String,String> {
        writeln!(self.input,"{}",json!({"source":source,"language":language,"glossary":glossary})).map_err(|e|e.to_string())?;
        self.input.flush().map_err(|e|e.to_string())?;
        let mut line=String::new(); self.output.read_line(&mut line).map_err(|e|e.to_string())?;
        if line.is_empty() || line.len()>100000 {return Err("離線翻譯回應異常".into());}
        let value:Value=serde_json::from_str(&line).map_err(|_|"離線翻譯格式錯誤")?;
        value["translation"].as_str().map(|s|s.to_string()).ok_or_else(||"離線翻譯失敗，請確認語言模型已安裝".into())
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
