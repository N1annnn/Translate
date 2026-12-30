use livecaption_core::{audio::decode_wav,config::Settings,direct::DirectTranslator,providers::{Processes,Whisper},text::Term};
use serde_json::{json,Value};
use std::{fs,path::PathBuf,time::Instant};

/// 明確指定 ignored 才執行；使用已安裝模型與本機合成語音，不開啟音訊裝置或下載。
#[test]
#[ignore]
fn korean_local_models_benchmark(){
    let root=PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf();
    let data=root.join("runtime-data");let out=root.join("artifacts/quality-latency");fs::create_dir_all(&out).unwrap();
    let corpus:Value=serde_json::from_str(&fs::read_to_string(root.join("tests/fixtures/korean_quality.json")).unwrap()).unwrap();let cases=corpus["cases"].as_array().unwrap();
    let mut settings=Settings::load(&data).unwrap();settings.auto_hardware=false;settings.cpu_threads=4;settings.source_language="ko".into();settings.local_translation_engine="hy".into();settings.hy_license_accepted=true;
    settings.hy_server_path=data.join("models/translation-runtime-b13810-cpu/llama-server.exe").to_string_lossy().into();settings.hy_model_path=data.join("models/hy-mt1.5-1.8b").join(livecaption_core::direct::MODEL_NAME).to_string_lossy().into();settings.hy_backend="cpu".into();settings.translation_device="cpu".into();
    let mut terms=Vec::new();for (source,target) in [("지우","Jiwoo"),("해원","Haewon"),("설윤","Sullyoon"),("릴리","Lily"),("배이","Bae"),("규진","Kyujin"),("엔믹스","NMIXX")]{terms.push(Term{source:source.into(),target:target.into(),language:"ko".into(),topic:"name".into(),profile:"synthetic".into()});}
    let mut report=json!({"kind":"local-models-synthetic-corpus","cases":64,"referencesHumanCertified":false,"audioCaptured":false,"liveAudioOrScreenLatencyValidated":false,"paidRequests":false,"threads":4,"translation":[],"speech":[],"earlyDraft":[]});
    let processes=Processes::new();let clock=Instant::now();let mut translator=DirectTranslator::start(&settings,&data,&processes).unwrap();report["translationLoadMs"]=json!(clock.elapsed().as_secs_f64()*1000.0);
    for case in cases{
        let clock=Instant::now();let mut first=None;let mut four=None;
        let result=translator.translate(case["source"].as_str().unwrap(),"ko",&terms,false,&mut |s|{let ms=clock.elapsed().as_secs_f64()*1000.0;first.get_or_insert(ms);if s.chars().filter(|c|('\u{4e00}'..='\u{9fff}').contains(c)).count()>=4{four.get_or_insert(ms);}});
        let row=json!({"id":case["id"],"category":case["category"],"source":case["source"],"reference":case["reference"],"translation":result.as_ref().ok(),"error":result.as_ref().err(),"firstTokenMs":first,"firstFourHanMs":four,"totalMs":clock.elapsed().as_secs_f64()*1000.0});
        report["translation"].as_array_mut().unwrap().push(row);fs::write(out.join("korean-64.json"),serde_json::to_vec_pretty(&report).unwrap()).unwrap();
    }
    drop(translator);processes.stop();
    for realtime in [false,true]{
        settings.speech_realtime=realtime;let processes=Processes::new();let speech=Whisper::start(&settings,&data,&processes).unwrap();
        for (i,case) in cases.iter().enumerate(){
            if !realtime && i>=12{break;}
            let wav=fs::read(out.join("synthetic-audio").join(format!("{}.wav",case["id"].as_str().unwrap()))).unwrap();let samples=decode_wav(&wav).unwrap();let clock=Instant::now();let result=speech.recognize(&samples,"ko");
            report["speech"].as_array_mut().unwrap().push(json!({"id":case["id"],"realtime":realtime,"source":case["source"],"recognized":result.as_ref().ok().map(|v|&v.0),"error":result.as_ref().err(),"audioMs":samples.len() as f64/16.0,"computeMs":clock.elapsed().as_secs_f64()*1000.0}));
            if realtime && i<12{let length=samples.len().min(10240);let clock=Instant::now();let result=speech.recognize(&samples[..length],"ko");report["earlyDraft"].as_array_mut().unwrap().push(json!({"id":case["id"],"audioMs":length as f64/16.0,"recognized":result.as_ref().ok().map(|v|&v.0),"computeMs":clock.elapsed().as_secs_f64()*1000.0}));}
            fs::write(out.join("korean-64.json"),serde_json::to_vec_pretty(&report).unwrap()).unwrap();
        }drop(speech);processes.stop();
    }
    assert!(report["translation"].as_array().unwrap().iter().all(|v|v["error"].is_null()));
    assert!(report["speech"].as_array().unwrap().iter().all(|v|v["error"].is_null()));
}
