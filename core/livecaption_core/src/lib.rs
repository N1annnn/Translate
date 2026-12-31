//! LiveCaption AI 共用核心；C ABI 邊界只接受版本化 JSON，付費 Provider 尚未啟用。
pub mod audio;
pub mod capture;
pub mod config;
pub mod diagnostics;
pub mod direct;
pub mod engine;
pub mod hardware;
pub mod models;
pub mod native_overlay;
pub mod offline;
pub mod overlay;
pub mod providers;
pub mod queue;
pub mod store;
pub mod sync;
pub mod text;

use config::Settings;
use engine::{LiveState,Session};
use serde_json::{json,Value};
use std::{ffi::{CStr,CString,c_char},fs,path::PathBuf,sync::{Arc,Mutex,OnceLock},thread};

/// 全域僅保存單一 App 內容；模型與音訊的工作由有界工作階段管理。
struct Backend {root:PathBuf,settings:Arc<Mutex<Settings>>,store:store::Store,live:Arc<Mutex<LiveState>>,session:Option<Session>,overlay:Option<native_overlay::Overlay>,download_busy:Arc<Mutex<bool>>,hardware:hardware::HardwareInfo,hardware_plan:Arc<Mutex<hardware::HardwarePlan>>,sync_host:Option<sync::SyncHost>,sync_receiver:Option<sync::SyncReceiver>,received_live:Arc<Mutex<LiveState>>,caption_source:String,sync_addresses:Vec<String>,sync_vault:sync::vault::SyncVault,dictionary_inbox:Arc<Mutex<sync::dictionary::DictionaryInbox>>}
static BACKEND:OnceLock<Mutex<Option<Backend>>>=OnceLock::new();

impl Backend {
    /// 明確初始化資料位置，不隱式開啟擷取、下載或區網服務。
    fn new(root:PathBuf)->Result<Self,String> {
        if !root.is_absolute(){return Err("資料目錄必須是絕對路徑".into());}
        fs::create_dir_all(&root).map_err(|e|e.to_string())?;
        let mut settings=Settings::load(&root)?;let store=store::Store::new(&root)?;
        let hardware=hardware::HardwareInfo::detect();let plan=hardware::apply_automatic(&mut settings,&root,&hardware);
        let sync_vault=sync::vault::SyncVault::new(&root);
        Ok(Self{root,settings:Arc::new(Mutex::new(settings)),store,live:Arc::new(Mutex::new(LiveState::default())),session:None,overlay:None,download_busy:Arc::new(Mutex::new(false)),hardware,hardware_plan:Arc::new(Mutex::new(plan)),sync_host:None,sync_receiver:None,received_live:Arc::new(Mutex::new(LiveState::default())),caption_source:"local".into(),sync_addresses:sync::local_addresses(),sync_vault,dictionary_inbox:Arc::new(Mutex::new(sync::dictionary::DictionaryInbox::default()))})
    }
    /// 硬體與引擎設定僅能在停止且無下載時切換，避免中途改變執行中的模型。
    fn ensure_idle(&self)->Result<(),String>{
        if self.session.as_ref().is_some_and(|s|s.running()){return Err("請先停止音訊擷取再變更硬體設定".into());}
        if self.sync_receiver.as_ref().is_some_and(|s|s.snapshot().running){return Err("請先停止字幕接收再變更模型設定".into());}
        if *self.download_busy.lock().unwrap(){return Err("請等待模型下載完成再變更硬體設定".into());}Ok(())
    }
    /// 明確重測或開始時更新能力；輪詢快照只讀快取，不反覆載入驅動。
    fn refresh_hardware(&mut self)->Result<(),String>{
        self.ensure_idle()?;self.hardware=hardware::HardwareInfo::detect();
        let mut settings=self.settings.lock().unwrap();let plan=hardware::apply_automatic(&mut settings,&self.root,&self.hardware);
        settings.save(&self.root)?;*self.hardware_plan.lock().unwrap()=plan;Ok(())
    }
    /// 依平台回報真實能力，尚未接入的音訊與懸浮功能不當成已完成。
    fn snapshot(&self)->Result<Value,String> {
        let settings=self.settings.lock().unwrap().clone();let offline_status=offline::status(&settings,&self.root);
        Ok(json!({"apiVersion":1,"coreVersion":env!("CARGO_PKG_VERSION"),"build":option_env!("LIVECAPTION_BUILD").unwrap_or("development"),"platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,
            "capabilities":{"systemAudio":cfg!(target_os="windows"),"microphone":false,"overlay":cfg!(target_os="windows"),"deviceSync":true,"replayKit":false,"pictureInPicture":false,"cloud":false},
            "settings":settings,"live":*self.live.lock().unwrap(),"downloadBusy":*self.download_busy.lock().unwrap(),"dataDirectory":self.root,
            "hardware":self.hardware,"hardwarePlan":*self.hardware_plan.lock().unwrap(),"offlineTranslation":offline_status,
            "syncHost":self.sync_host.as_ref().map(|h|h.snapshot()),"syncReceiver":self.sync_receiver.as_ref().map(|r|r.snapshot()),"receivedLive":*self.received_live.lock().unwrap(),"captionSource":self.caption_source,
            "syncAddresses":self.sync_addresses,
            "pairing":self.sync_vault.snapshot(),"dictionaryInbox":self.dictionary_inbox.lock().unwrap().snapshot(),
            "paidRequests":false,"limitations":["前置語音篩選使用能量門檻","HY 暫譯可能隨句尾修正；Argos 韓日文經英文轉譯", "尚未驗證真人韓文從發聲到畫面穩定在 1 秒內","iOS 原生音訊與 PiP 尚未完成","雲端 Provider 尚未移植至 Rust 版本","硬體建議不是實際速度測量；CUDA 相依性仍需啟動驗證"]}))
    }
    /// 所有功能命令均有實際後端；不存在的操作直接回傳錯誤。
    fn command(&mut self,request:&Value)->Result<Value,String> {
        match required(request,"op")? {
            "snapshot"=>self.snapshot(),
            "syncRefreshAddresses"=>{self.sync_addresses=sync::local_addresses();self.snapshot()},
            "syncRefreshPairing"=>{self.sync_vault.refresh();self.snapshot()},
            "syncHostStart"=>{
                if self.sync_host.as_ref().is_some_and(|h|h.snapshot().running){return Err("字幕傳送已開啟".into());}
                if self.sync_receiver.as_ref().is_some_and(|r|r.snapshot().running){return Err("請先停止接收，避免字幕循環轉送".into());}
                let port=match request.get("port"){Some(value)=>value.as_u64().ok_or("連接埠需為 0～65535 的整數")?,None=>51060};let port=u16::try_from(port).map_err(|_|"連接埠需為 0～65535")?;
                let vault=if sync::vault::SyncVault::supported(){Some(self.sync_vault.clone())}else{None};
                let host=sync::SyncHost::start_with_storage(required(request,"address")?,port,self.live.clone(),vault,self.dictionary_inbox.clone())?;if self.caption_source!="local"{self.overlay=None;}self.caption_source="local".into();self.sync_receiver=None;self.sync_host=Some(host);self.snapshot()
            },
            "syncHostStop"=>{self.sync_host=None;self.snapshot()},
            "syncInvitation"=>Ok(json!({"invitation":self.sync_host.as_ref().ok_or("請先開啟字幕傳送")?.invitation()?})),
            "syncApprove"=>{self.sync_host.as_ref().ok_or("字幕傳送尚未開啟")?.approve_remember(required(request,"id")?,request["allow"].as_bool().ok_or("需要明確的核准或拒絕選擇")?,request["remember"].as_bool().unwrap_or(false))?;self.snapshot()},
            "syncRevoke"=>{let id=required(request,"id")?;if let Some(host)=self.sync_host.as_ref(){host.revoke(id)?;}else{self.sync_vault.revoke(id)?;}self.snapshot()},
            // 先停止可能仍在保存授權的工作執行緒，再移除，避免斷線同時把來源存回。
            "syncForget"=>{let id=required(request,"id")?;if self.sync_receiver.as_ref().is_some_and(|r|r.snapshot().fingerprint==id){self.sync_receiver=None;}self.sync_vault.forget(id)?;self.snapshot()},
            "syncReconnect"=>{
                if self.session.as_ref().is_some_and(|s|s.running()) || self.sync_host.as_ref().is_some_and(|s|s.snapshot().running){return Err("請先停止本機翻譯與字幕傳送，再切換成接收端".into());}
                let address=match request.get("address"){Some(v)=>Some(v.as_str().ok_or("位址必須是字串")?),None=>None};
                let port=match request.get("port"){Some(v)=>Some(u16::try_from(v.as_u64().ok_or("連接埠需為整數")?).map_err(|_|"連接埠無效")?),None=>None};
                self.sync_receiver=None;let receiver=sync::SyncReceiver::reconnect(self.sync_vault.clone(),required(request,"id")?,address,port,self.received_live.clone(),self.dictionary_inbox.clone())?;
                self.overlay=None;self.caption_source="remote".into();self.sync_receiver=Some(receiver);self.snapshot()
            },
            "syncConnect"=>{
                if self.session.as_ref().is_some_and(|s|s.running()) || self.sync_host.as_ref().is_some_and(|s|s.snapshot().running){return Err("請先停止本機翻譯與字幕傳送，再切換成接收端".into());}
                self.sync_receiver=None;let receiver=sync::SyncReceiver::start_with_storage(required(request,"invitation")?,request["name"].as_str().unwrap_or("字幕接收裝置"),self.received_live.clone(),request["remember"].as_bool().unwrap_or(false),Some(self.sync_vault.clone()),self.dictionary_inbox.clone())?;
                self.overlay=None;self.caption_source="remote".into();self.sync_receiver=Some(receiver);self.snapshot()
            },
            "syncDisconnect"=>{self.sync_receiver=None;self.snapshot()},
            "syncDictionarySend"=>{
                let bundle=sync::dictionary::DictionaryBundle::new(self.store.terms(request["profile"].as_str().unwrap_or(""))?)?;
                if let Some(host)=self.sync_host.as_ref(){host.send_dictionary(required(request,"peerId")?,bundle)?;}
                else if let Some(receiver)=self.sync_receiver.as_ref(){receiver.send_dictionary(bundle)?;}else{return Err("請先連線已核准裝置".into());}
                self.snapshot()
            },
            "syncDictionaryPreview"=>{
                let inbox=self.dictionary_inbox.lock().unwrap();let pending=inbox.pending.as_ref().ok_or("沒有待確認的字典")?;
                if pending.bundle.id!=required(request,"id")?{return Err("待確認字典已變更，請重新整理".into());}
                Ok(json!({"id":pending.bundle.id,"sender":pending.sender,"preview":self.store.preview_dictionary(&pending.bundle.entries)?}))
            },
            "syncDictionaryApply"=>{
                let mut inbox=self.dictionary_inbox.lock().unwrap();let pending=inbox.pending.as_ref().ok_or("沒有待確認的字典")?;
                if pending.bundle.id!=required(request,"id")?{return Err("待確認字典已變更，請重新整理".into());}
                let result=self.store.merge_dictionary(&pending.bundle.entries,required(request,"policy")?,required(request,"revision")?)?;
                inbox.pending=None;Ok(json!(result))
            },
            "syncDictionaryDiscard"=>{self.dictionary_inbox.lock().unwrap().discard(required(request,"id")?)?;self.snapshot()},
            "shutdown"=>{if let Some(mut session)=self.session.take(){session.stop();}self.sync_host=None;self.sync_receiver=None;self.overlay=None;self.snapshot()},
            "refreshHardware"=>{self.refresh_hardware()?;self.snapshot()},
            "discoverOffline"=>{
                self.ensure_idle()?;
                let executable=std::env::current_exe().map_err(|_|"無法取得程式位置，請手動連結既有翻譯環境")?;
                let mut settings=self.settings.lock().unwrap();offline::try_auto_link(&mut settings,&self.root,&executable)?;drop(settings);self.snapshot()
            },
            "linkOffline"=>{
                self.ensure_idle()?;
                let mut settings=self.settings.lock().unwrap();offline::link_existing(&mut settings,&self.root,&PathBuf::from(required(request,"folder")?))?;drop(settings);self.snapshot()
            },
            "overlayShow"=>{if !self.overlay.as_ref().is_some_and(|o|o.exists()){self.overlay=None;let source=if self.caption_source=="remote"{self.received_live.clone()}else{self.live.clone()};self.overlay=Some(native_overlay::Overlay::start(self.root.clone(),self.settings.clone(),source)?);}Ok(json!(self.overlay.as_ref().unwrap().info()?))},
            "overlayInfo"=>Ok(json!(self.overlay.as_ref().ok_or("字幕視窗尚未建立")?.info()?)),
            "overlayHide"=>{if let Some(overlay)=self.overlay.as_ref(){overlay.hide();}Ok(json!({"hidden":true}))},
            "overlayClose"=>{self.overlay=None;Ok(json!({"closed":true}))},
            "devices"=>Ok(json!(capture::devices()?)),
            "configureOverlay"=>{overlay::configure(request["clickThrough"].as_bool().unwrap_or(false),request["windowHandle"].as_u64())?;Ok(json!({"configured":true}))},
            "settings"=>{
                let changes=request["changes"].as_object().ok_or("需要 settings changes")?;
                let controls_hardware=changes.keys().any(|key|hardware::CONTROLLED_SETTINGS.contains(&key.as_str()) || key=="autoHardware");
                if controls_hardware || changes.keys().any(|key|offline::SETTING_KEYS.contains(&key.as_str())){self.ensure_idle()?;}
                let mut config=self.settings.lock().unwrap();let mut merged=serde_json::to_value(&*config).map_err(|e|e.to_string())?;
                for (key,value) in changes {merged[key]=value.clone();}
                let mut updated:Settings=serde_json::from_value(merged).map_err(|e|e.to_string())?;updated.validate()?;
                if updated.auto_hardware && changes.keys().any(|key|hardware::CONTROLLED_SETTINGS.contains(&key.as_str())){return Err("請先切換手動模式，或使用硬體自動設定".into());}
                let plan=hardware::apply_automatic(&mut updated,&self.root,&self.hardware);updated.save(&self.root)?;*config=updated;*self.hardware_plan.lock().unwrap()=plan;drop(config);self.snapshot()
            },
            "start"=>{
                if self.sync_receiver.as_ref().is_some_and(|r|r.snapshot().running){return Err("請先停止字幕接收，再開始本機翻譯".into());}
                if self.session.as_ref().is_some_and(|s|s.running()){return Err("工作階段已啟動".into());}
                if *self.download_busy.lock().unwrap(){return Err("請等待模型下載完成".into());}
                {let settings=self.settings.lock().unwrap();if settings.translation_provider=="local"{let status=offline::status(&settings,&self.root);if !status.ready{return Err(status.message);}}}
                self.session=None;self.sync_receiver=None;if self.caption_source!="local"{self.overlay=None;}self.caption_source="local".into();self.refresh_hardware()?;self.session=Some(Session::start(self.root.clone(),self.settings.lock().unwrap().clone(),self.store.clone(),self.live.clone())?);self.snapshot()
            },
            "stop"=>{if let Some(mut session)=self.session.take(){session.stop();}self.snapshot()},
            "dictionary"=>Ok(json!(self.store.terms(request["profile"].as_str().unwrap_or(""))?)),
            "putTerm"=>{let term:text::Term=serde_json::from_value(request["term"].clone()).map_err(|e|e.to_string())?;self.store.put_term(&term)?;Ok(json!(self.store.terms("")?))},
            "deleteTerm"=>{let term:text::Term=serde_json::from_value(request["term"].clone()).map_err(|e|e.to_string())?;self.store.delete_term(&term)?;Ok(json!(self.store.terms("")?))},
            "importDictionary"=>{
                let entries:Vec<text::Term>=serde_json::from_value(request["entries"].clone()).map_err(|e|e.to_string())?;if entries.len()>10000{return Err("字典最多 10000 筆".into());}
                if !entries.is_empty(){let preview=self.store.preview_dictionary(&entries)?;self.store.merge_dictionary(&entries,"useIncoming",&preview.revision)?;}Ok(json!(self.store.terms("")?))
            },
            "history"=>Ok(json!(self.store.history(request["query"].as_str().unwrap_or(""),request["day"].as_str().unwrap_or(""),request["session"].as_str().unwrap_or(""))?)),
            "deleteSession"=>{self.store.delete_session(required(request,"session")?)?;Ok(json!({"deleted":true}))},
            "export"=>{
                let format=required(request,"format")?;if !["txt","json","csv","srt","vtt"].contains(&format){return Err("不支援的格式".into());}
                let rows=self.store.history(request["query"].as_str().unwrap_or(""),request["day"].as_str().unwrap_or(""),request["session"].as_str().unwrap_or(""))?;
                if rows.is_empty(){return Err("沒有可匯出的字幕".into());}
                let directory=self.root.join("exports");fs::create_dir_all(&directory).map_err(|e|e.to_string())?;
                let path=directory.join(format!("LiveCaption-{}.{}",chrono::Local::now().format("%Y%m%d-%H%M%S"),format));
                fs::write(&path,text::export(&rows,format)?).map_err(|e|e.to_string())?;Ok(json!({"path":path,"count":rows.len()}))
            },
            "setupDirectTranslation"=>{
                self.ensure_idle()?;
                if request["licenseAccepted"].as_bool()!=Some(true){return Err("請先確認 HY-MT 授權與適用地區；未開始下載".into());}
                let backend=request["backend"].as_str().unwrap_or("cpu").to_string();
                if !["cpu","cuda"].contains(&backend.as_str()){return Err("不支援的直譯引擎".into());}
                *self.download_busy.lock().unwrap()=true;
                let root=self.root.clone();let settings=self.settings.clone();let live=self.live.clone();let busy=self.download_busy.clone();let hardware=self.hardware.clone();let plan=self.hardware_plan.clone();
                thread::spawn(move||{
                    let result=(||{
                        let manager=models::ModelManager::new(&root.join("models"))?;
                        let (server,model)=manager.direct_translation(&backend,true,&|message|{live.lock().unwrap().status=message;})?;
                        let mut settings=settings.lock().unwrap();let mut updated=settings.clone();
                        updated.hy_server_path=server.to_string_lossy().into();updated.hy_model_path=model.to_string_lossy().into();updated.hy_backend=backend;updated.hy_license_accepted=true;updated.local_translation_engine="hy".into();updated.translation_provider="local".into();
                        *plan.lock().unwrap()=hardware::apply_automatic(&mut updated,&root,&hardware);updated.validate()?;updated.save(&root)?;*settings=updated;Ok::<(),String>(())
                    })();
                    live.lock().unwrap().status=match result{Ok(())=>"白話直譯已準備好；按開始後才載入與擷取".into(),Err(e)=>format!("直譯模型安裝失敗：{e}")};*busy.lock().unwrap()=false;
                });self.snapshot()
            },
            "setupSpeech"=>{
                self.ensure_idle()?;
                let automatic=request["runtime"].as_str().unwrap_or("auto")=="auto";
                if automatic{self.refresh_hardware()?;}
                let recommendation=self.hardware.recommended();
                let name=if automatic{recommendation.model}else{request["model"].as_str().unwrap_or("tiny").to_string()};if !models::MODEL_NAMES.contains(&name.as_str()){return Err("不支援的辨識模型".into());}
                let runtime=if automatic{recommendation.backend}else{request["runtime"].as_str().unwrap_or("cpu").to_string()};models::runtime_asset(&runtime)?;
                {let mut busy=self.download_busy.lock().unwrap();if *busy{return Err("已有下載進行中".into());}*busy=true;}
                let root=self.root.clone();let settings=self.settings.clone();let live=self.live.clone();let busy=self.download_busy.clone();let hardware=self.hardware.clone();let hardware_plan=self.hardware_plan.clone();
                thread::spawn(move|| {
                    let result=(|| {
                        let manager=models::ModelManager::new(&root.join("models"))?;let progress=|message|{live.lock().unwrap().status=message;};
                        let (server,model)=manager.prepare_speech(&runtime,&name,automatic,&progress)?;
                        let mut settings=settings.lock().unwrap();settings.auto_hardware=automatic;settings.speech_backend=runtime;settings.local_server_path=server.to_string_lossy().into();settings.local_model_path=model.to_string_lossy().into();Ok::<(),String>(())
                    })();
                    let saved={let mut settings=settings.lock().unwrap();if automatic{settings.auto_hardware=true;}*hardware_plan.lock().unwrap()=hardware::apply_automatic(&mut settings,&root,&hardware);settings.save(&root)};
                    let result=result.and(saved);
                    live.lock().unwrap().status=match result{Ok(())=>"本機辨識引擎與模型已準備好".into(),Err(error)=>format!("模型安裝失敗：{error}")};*busy.lock().unwrap()=false;
                });self.snapshot()
            },
            _=>Err("不支援的核心操作".into())
        }
    }
}

/// 取得必要字串欄位，避免不完整輸入觸發 panic。
fn required<'a>(value:&'a Value,key:&str)->Result<&'a str,String>{value[key].as_str().ok_or_else(||format!("缺少字串欄位 {key}"))}

/// CLI 與 Flutter 共用的版本化命令處理，錯誤不回傳輸入全文。
pub fn dispatch(input:&str)->String {
    let result=(|| {
        if input.len()>1_000_000{return Err("核心請求超過大小上限".into());}
        let request:Value=serde_json::from_str(input).map_err(|_|"核心請求 JSON 無效".to_string())?;
        let mut backend=BACKEND.get_or_init(||Mutex::new(None)).lock().map_err(|_|"核心狀態無法使用")?;
        if request["op"]=="init" {
            let root=PathBuf::from(required(&request,"root")?);
            if let Some(previous)=backend.as_mut(){if let Some(mut session)=previous.session.take(){session.stop();}}
            *backend=Some(Backend::new(root)?);
            return backend.as_ref().unwrap().snapshot();
        }
        backend.as_mut().ok_or("核心尚未初始化")?.command(&request)
    })();
    match result{Ok(data)=>json!({"ok":true,"data":data}).to_string(),Err(error)=>json!({"ok":false,"error":error}).to_string()}
}

/// Dart FFI 入口；呼叫端必須提供有效、NUL 結尾的 UTF-8，並呼叫 lc_string_free。
/// # Safety
/// input 必須指向本次呼叫期間仍有效的 C 字串，不可傳入懸空指標。
#[no_mangle]
pub unsafe extern "C" fn lc_command(input:*const c_char)->*mut c_char {
    let output=std::panic::catch_unwind(|| {
        if input.is_null(){return json!({"ok":false,"error":"輸入指標為空"}).to_string();}
        match CStr::from_ptr(input).to_str(){Ok(text)=>dispatch(text),Err(_)=>json!({"ok":false,"error":"輸入不是 UTF-8"}).to_string()}
    }).unwrap_or_else(|_|json!({"ok":false,"error":"核心發生內部錯誤"}).to_string());
    CString::new(output).unwrap().into_raw()
}

/// 僅釋放 lc_command 配置的回傳字串，不接受其他配置器的指標。
/// # Safety
/// pointer 必須是尚未釋放的 lc_command 回傳值，且只能釋放一次。
#[no_mangle]
pub unsafe extern "C" fn lc_string_free(pointer:*mut c_char){if !pointer.is_null(){drop(CString::from_raw(pointer));}}
