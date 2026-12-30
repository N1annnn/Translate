use crate::{config::Settings, diagnostics::Diagnostics, offline::Status, providers::Processes, text::Term};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::{collections::VecDeque, io::{BufRead, BufReader, Read}, net::TcpListener, path::{Path, PathBuf}, process::{Child,Command,Stdio}, sync::{Arc,Mutex}, thread, time::{Duration,Instant}};

pub const MODEL_NAME:&str="HY-MT1.5-1.8B-Q4_K_M.gguf";
pub const MODEL_REVISION:&str="265b2e615a7dc9b06c435dc878829ad99a512ba2";
pub const MODEL_SHA256:&str="4383ac0c3c8e476de98ff979c2a3f069f8c4fb385e7860cf2d28da896cc477c7";
pub const RUNTIME_VERSION:&str="b13810";

/// 白話直譯檔案與授權檢查；不把路徑存在視為推論或品質驗收。
pub fn status(settings:&Settings,root:&Path)->Status{
    let mut missing=Vec::new();
    if settings.hy_server_path.is_empty() || !Settings::resolve(root,&settings.hy_server_path).is_file(){missing.push("直譯推論引擎".into());}
    if settings.hy_model_path.is_empty() || !Settings::resolve(root,&settings.hy_model_path).is_file(){missing.push("HY-MT 量化模型".into());}
    else if !Settings::resolve(root,&settings.hy_model_path).parent().is_some_and(|p|p.join("License.txt").is_file()){missing.push("模型授權文件".into());}
    if !settings.hy_license_accepted{missing.push("模型授權與適用地區確認".into());}
    let ready=missing.is_empty();
    let message=if ready{"已連結 HY-MT 白話直譯模型；開始時才載入，字幕以暫譯逐字更新".into()}else{format!("白話直譯尚未備妥：缺少{}。請先確認授權，再下載或連結已安裝環境。",missing.join("、"))};
    Status{ready,missing,package_count:usize::from(ready),message}
}

/// 在已知快取結構內尋找完整安裝，沒有掃描磁碟或自動接受其他人的授權。
pub fn find_existing(folder:&Path)->Option<(PathBuf,PathBuf,String)>{
    for candidate in folder.ancestors().take(3){
        for data in [candidate.to_path_buf(),candidate.join("runtime-data"),candidate.join("models")]{
            for models in [data.clone(),data.join("models")]{
                let model=models.join("hy-mt1.5-1.8b").join(MODEL_NAME);
                if !model.is_file(){continue;}
                for backend in ["cpu","cuda"]{
                    let runtime=models.join(format!("translation-runtime-{RUNTIME_VERSION}-{backend}"));
                    for server in [runtime.join("llama-server.exe"),runtime.join("bin/llama-server.exe")]{
                        if server.is_file(){return Some((server,model,backend.into()));}
                    }
                }
            }
        }
    }None
}

/// 人名字典只當成提示資料，不先把韓文動詞片段改成英文人名。
pub fn glossary_matches(source:&str,term:&Term,language:&str)->bool{
    if term.source.is_empty() || (!term.language.is_empty() && term.language!="auto" && term.language!=language){return false;}
    for (start,_) in source.match_indices(&term.source){
        let before=source[..start].chars().next_back();let tail=&source[start+term.source.len()..];
        let after=tail.chars().next();
        let hangul=|c:char| ('\u{ac00}'..='\u{d7a3}').contains(&c);
        if before.is_some_and(|c|c.is_alphanumeric() || hangul(c)){continue;}
        if after.is_none_or(|c|!c.is_alphanumeric() && !hangul(c)) || ["은","는","이","가","을","를","의","와","과","랑","에게","한테","이는","이가","이를","이랑","이라고","이에게","이한테"].iter().any(|p|tail.strip_prefix(p).is_some_and(|r|r.chars().next().is_none_or(|c|!hangul(c)))){return true;}
    }false
}

/// 來源與前文只作翻譯資料；限定白話繁中，保留原句而不做虛構的文言文置換。
pub fn prompt(source:&str,language:&str,glossary:&[Term],context:&VecDeque<(String,String)>)->String{
    let mut out=String::new();
    let matched:Vec<_>=glossary.iter().filter(|t|t.source.chars().count()<=40 && t.target.chars().count()<=60 && glossary_matches(source,t,language)).take(8).collect();
    if !context.is_empty(){out.push_str("以下前文只供理解，不要重複翻譯：\n");for (a,b) in context{out.push_str(&format!("{a}\n{b}\n"));}}
    if !matched.is_empty(){out.push_str("參考以下人名翻譯：\n");for term in matched{out.push_str(&format!("{} 翻譯成 {}\n",term.source,term.target));}}
    out.push_str("\n將以下原文翻譯成自然、白話的台灣繁體中文，保留原句語氣。只輸出本段譯文，不要解釋，不要使用文言文：\n\n");out.push_str(source);out
}

struct Pending{child:Arc<Mutex<Child>>,ready:bool}
impl Drop for Pending{fn drop(&mut self){if !self.ready{if let Ok(mut child)=self.child.lock(){let _=child.kill();let _=child.wait();}}}}

/// 單一常駐 llama.cpp，本機回環 SSE；不使用雲端、使用者憑證或外部訊息服務。
struct DraftCache{source:String,language:String,glossary:Vec<Term>,translation:String}
pub struct DirectTranslator{client:Client,endpoint:String,child:Arc<Mutex<Child>>,processes:Processes,diagnostics:Diagnostics,context:VecDeque<(String,String)>,context_limit:usize,draft_cache:Option<DraftCache>,pub device:String}
impl DirectTranslator{
    pub fn start(settings:&Settings,root:&Path,processes:&Processes)->Result<Self,String>{
        let readiness=status(settings,root);if !readiness.ready{return Err(readiness.message);}
        let server=Settings::resolve(root,&settings.hy_server_path);let model=Settings::resolve(root,&settings.hy_model_path);
        let socket=TcpListener::bind("127.0.0.1:0").map_err(|_|"無法建立本機直譯連線")?;let port=socket.local_addr().map_err(|e|e.to_string())?.port();drop(socket);
        let gpu=settings.hy_backend=="cuda" && settings.translation_device!="cpu";
        let mut command=Command::new(&server);
        command.arg("--model").arg(model).args(["--host","127.0.0.1","--port",&port.to_string(),"--ctx-size","2048","--parallel","1","--threads",&settings.inference_threads().to_string(),"--threads-batch",&settings.inference_threads().to_string(),"--gpu-layers",if gpu{"99"}else{"0"},"--no-webui","--log-disable"])
            .env_remove("LLAMA_API_KEY").env_remove("LLAMA_API_KEY_FILE").env_remove("LLAMA_ARG_API_KEY")
            .env("LLAMA_CACHE",root.join(".llama-cache")).current_dir(server.parent().ok_or("直譯引擎位置無效")?).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]{use std::os::windows::process::CommandExt;command.creation_flags(0x08000000);}
        let child=processes.add(command.spawn().map_err(|_|"直譯引擎無法啟動，請檢查執行檔與系統相容性")?);
        let mut pending=Pending{child:child.clone(),ready:false};
        let client=Client::builder().no_proxy().connect_timeout(Duration::from_secs(2)).timeout(Duration::from_secs_f64(settings.translation_timeout_seconds)).build().map_err(|e|e.to_string())?;
        let diagnostics=Diagnostics::new(root);diagnostics.event("direct_translation","process_started",None,None);
        let base=format!("http://127.0.0.1:{port}");let started=Instant::now();
        while started.elapsed()<Duration::from_secs(90){
            if processes.cancelled(){return Err("工作階段已取消".into());}
            if let Some(exit)=child.lock().unwrap().try_wait().map_err(|e|e.to_string())?{diagnostics.event("direct_translation","process_exited",exit.code(),None);return Err("直譯引擎提前結束，請檢查模型與 CPU／CUDA 執行依賴".into());}
            if client.get(format!("{base}/health")).timeout(Duration::from_secs(1)).send().is_ok_and(|r|r.status().is_success()){
                pending.ready=true;diagnostics.event("direct_translation","ready",None,Some(started.elapsed().as_secs_f64()*1000.0));
                return Ok(Self{client,endpoint:format!("{base}/v1/chat/completions"),child,processes:processes.clone(),diagnostics,context:VecDeque::new(),context_limit:(settings.context_characters/4).min(100),draft_cache:None,device:if gpu{"CUDA 引擎（未量測 GPU 使用率）"}else{"cpu"}.into()});
            }thread::sleep(Duration::from_millis(100));
        }Err("直譯模型載入超過 90 秒".into())
    }

    /// 完整結果才加入前文；逐字暫譯只回呼畫面，不保存為正式歷史。
    pub fn translate(&mut self,source:&str,language:&str,glossary:&[Term],commit:bool,partial:&mut dyn FnMut(&str))->Result<String,String>{
        if source.trim().is_empty() || source.chars().count()>512{return Err("直譯原文空白或過長，請縮短分段".into());}
        if self.processes.cancelled(){return Err("工作階段已取消".into());}
        if let Some(cache)=self.draft_cache.take(){
            if cache.source==source && cache.language==language && cache.glossary==glossary{
                let text=cache.translation.clone();partial(&text);
                if commit{self.remember(source,&text);}else{self.draft_cache=Some(cache);}
                self.diagnostics.event("direct_translation","draft_cache_hit",None,None);return Ok(text);
            }
        }
        let request=json!({"messages":[{"role":"user","content":prompt(source,language,glossary,&self.context)}],"stream":true,"temperature":0,"top_k":20,"top_p":0.6,"repeat_penalty":1.05,"max_tokens":256,"cache_prompt":true});
        let started=Instant::now();let response=self.client.post(&self.endpoint).json(&request).send().and_then(|r|r.error_for_status()).map_err(|e|if e.is_timeout(){"本機直譯逾時"}else{"本機直譯連線失敗"})?;
        let text=read_stream(response,&self.processes,partial)?;
        self.diagnostics.event("direct_translation","completed",None,Some(started.elapsed().as_secs_f64()*1000.0));
        if commit{self.remember(source,&text);}else{self.draft_cache=Some(DraftCache{source:source.into(),language:language.into(),glossary:glossary.into(),translation:text.clone()});}Ok(text)
    }
    /// 只有定稿才提交前文；相同暫譯轉定稿時可重用，避免重算與重複上下文。
    fn remember(&mut self,source:&str,text:&str){
        if self.context_limit==0{return;}
        self.context.push_back((source.chars().rev().take(self.context_limit).collect::<Vec<_>>().into_iter().rev().collect(),text.chars().take(self.context_limit).collect()));while self.context.len()>2{self.context.pop_front();}
    }
}
impl Drop for DirectTranslator{fn drop(&mut self){if let Ok(mut child)=self.child.lock(){let _=child.kill();let _=child.wait();}}}

/// 逐行限制 SSE 大小、檢查結束原因，截斷或序列錯誤不假裝已完成翻譯。
pub fn read_stream(input:impl Read,processes:&Processes,partial:&mut dyn FnMut(&str))->Result<String,String>{
    let mut input=BufReader::new(input);let mut text=String::new();let mut finish=None;let mut done=false;let mut bytes=0usize;
    loop{
        if processes.cancelled(){return Err("工作階段已取消".into());}
        let mut line=Vec::new();let count=input.by_ref().take(65_537).read_until(b'\n',&mut line).map_err(|_|"直譯串流中斷或逾時")?;
        if count==0{break;}bytes+=count;if count>65_536 || bytes>2_000_000{return Err("直譯回應超過大小上限".into());}
        let line=std::str::from_utf8(&line).map_err(|_|"直譯回應不是 UTF-8")?;
        let Some(data)=line.trim_end().strip_prefix("data: ") else{continue;};
        if data=="[DONE]"{done=true;break;}
        let message:Value=serde_json::from_str(data).map_err(|_|"直譯回應格式無效")?;
        if message.get("error").is_some(){return Err("直譯引擎回報錯誤".into());}
        if let Some(choice)=message["choices"].as_array().and_then(|v|v.first()){
            if let Some(chunk)=choice["delta"]["content"].as_str().filter(|v|!v.is_empty()){
                text.push_str(chunk);if text.len()>100_000{return Err("直譯文字超過大小上限".into());}partial(&text);
            }
            if let Some(reason)=choice["finish_reason"].as_str(){finish=Some(reason.to_string());}
        }
    }
    if !done || finish.as_deref()!=Some("stop") || text.trim().is_empty(){return Err("直譯尚未完整結束，請縮短片段或重新開始".into());}
    Ok(text.trim().to_string())
}
