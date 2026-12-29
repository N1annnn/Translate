use livecaption_core::{config::Settings,hardware::{self,HardwareInfo},models::ModelManager,providers,dispatch};
use serde_json::json;
use std::{fs,io::{self,BufRead},path::PathBuf,sync::{Arc,atomic::{AtomicBool,Ordering}},thread,time::Duration};

/// 主要核心的實際診斷入口，所有音訊操作都必須由明確參數啟動。
fn main(){if let Err(error)=run(){eprintln!("{error}");std::process::exit(1);}}

/// 安裝、既有音訊辨識、WASAPI 及 JSON stdin 共用產品相同程式碼。
fn run()->Result<(),String>{
    let args:Vec<String>=std::env::args().collect();
    let value=|key:&str|args.iter().position(|a|a==key).and_then(|i|args.get(i+1)).cloned();
    let root=PathBuf::from(value("--data-dir").unwrap_or_else(||"runtime-data".into()));
    let root=if root.is_absolute(){root}else{std::env::current_dir().map_err(|e|e.to_string())?.join(root)};
    fs::create_dir_all(&root).map_err(|e|e.to_string())?;
    if args.iter().any(|a|a=="--hardware-report"){
        let hardware=HardwareInfo::detect();let mut settings=Settings::load(&root)?;
        let plan=hardware::apply_automatic(&mut settings,&root,&hardware);
        let report=json!({"hardware":hardware,"hardwarePlan":plan,"autoHardware":settings.auto_hardware,"audioCaptured":false,"downloads":false,"inferenceMeasured":false});
        fs::write(root.join("hardware-report.json"),serde_json::to_vec_pretty(&report).unwrap()).map_err(|e|e.to_string())?;
        println!("{report}");return Ok(());
    }
    if args.iter().any(|a|a=="--setup-local"){
        let mut settings=Settings::load(&root)?;let manager=ModelManager::new(&root.join("models"))?;
        let progress=|s|println!("{s}");
        let requested=value("--runtime").unwrap_or_else(||"auto".into());let automatic=requested=="auto";
        let hardware=HardwareInfo::detect();let profile=hardware.recommended();
        let backend=if automatic{profile.backend}else{requested};
        let name=if automatic{profile.model}else{value("--model").unwrap_or_else(||"tiny".into())};
        let (server,model)=manager.prepare_speech(&backend,&name,automatic,&progress)?;
        settings.auto_hardware=automatic;settings.local_server_path=server.to_string_lossy().into();settings.speech_backend=backend;
        settings.local_model_path=model.to_string_lossy().into();hardware::apply_automatic(&mut settings,&root,&hardware);
        settings.save(&root)?;println!("本機模型安裝完成");return Ok(());
    }
    if args.iter().any(|a|a=="--speech-smoke"){
        let report=providers::speech_smoke(&Settings::load(&root)?,&root,&PathBuf::from(value("--wav").ok_or("需要 --wav")?))?;
        let report=json!({"passed":true,"result":report});fs::write(root.join("rust-speech-smoke.json"),serde_json::to_vec_pretty(&report).unwrap()).map_err(|e|e.to_string())?;
        println!("{report}");return Ok(());
    }
    if args.iter().any(|a|a=="--capture-smoke"){
        let devices=livecaption_core::capture::devices()?;let active=Arc::new(AtomicBool::new(true));let stop=active.clone();
        thread::spawn(move||{thread::sleep(Duration::from_secs(3));stop.store(false,Ordering::Relaxed);});
        let mut samples=0usize;let mut peak=0f32;let mut states=Vec::new();
        livecaption_core::capture::run("default",active,|data|{samples+=data.len();peak=data.iter().fold(peak,|a,b|a.max(b.abs()));},|state|{if states.len()<20{states.push(state);}})?;
        let opened=states.iter().any(|s|s.starts_with("音訊擷取中"));let report=json!({"passed":opened&&samples>0,"captureOpened":opened,"samples":samples,"peak":peak,"states":states,"devices":devices,"savedAudio":false});
        fs::write(root.join("rust-capture-smoke.json"),serde_json::to_vec_pretty(&report).unwrap()).map_err(|e|e.to_string())?;println!("{report}");
        if !opened{return Err("WASAPI 無法開啟；已保存真實診斷結果".into());}return Ok(());
    }
    println!("{}",dispatch(&json!({"op":"init","root":root}).to_string()));
    for line in io::stdin().lock().lines(){println!("{}",dispatch(&line.map_err(|e|e.to_string())?));}Ok(())
}
