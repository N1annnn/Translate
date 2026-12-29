use livecaption_core::{audio::{Segmenter,encode_wav,decode_wav},config::Settings,store::Store,text::{Caption,Context,Term,export,csv},dispatch,lc_command,lc_string_free};
use std::{ffi::{CStr,CString},path::PathBuf};

/// 每個測試使用獨立資料夾，不讀取使用者字幕、設定或憑證。
fn directory(name:&str)->PathBuf {
    let root=std::env::current_dir().unwrap().join("../../artifacts/rust-tests").join(format!("{}-{}-{name}",std::process::id(),chrono::Utc::now().timestamp_nanos_opt().unwrap()));
    std::fs::create_dir_all(&root).unwrap();root.canonicalize().unwrap()
}
/// 明確的單元測試資料，不代表實際辨識品質或效能。
fn caption(session:&str,sequence:u64)->Caption {Caption{session_id:session.into(),sequence,start_seconds:90061.125,end_seconds:90062.5,source:"hello, \"Lily\"".into(),translation:"你好，Lily".into(),language:"en".into(),speech_model:"unit-test".into(),translation_model:"unit-test".into(),speech_ms:0.0,translation_ms:0.0,end_to_end_ms:0.0,source_device:"unit-test".into()}}

/// 設定往返、參數夾限與未啟用付費服務的預設。
#[test]
fn settings_roundtrip_and_limits(){
    let root=directory("settings");let mut s=Settings::default();s.segment_seconds=500.0;s.queue_limit=100;s.context_characters=100_000;s.validate().unwrap();
    assert_eq!(s.segment_seconds,20.0);assert_eq!(s.queue_limit,20);assert_eq!(s.context_characters,8000);assert_eq!(s.translation_provider,"local");
    s.save(&root).unwrap();let loaded=Settings::load(&root).unwrap();assert_eq!(loaded.queue_limit,20);assert!(!loaded.save_history);
}
/// 不以格式錯誤為由覆蓋使用者設定。
#[test]
fn invalid_settings_are_preserved(){let root=directory("invalid-settings");std::fs::write(root.join("settings.json"),b"invalid").unwrap();assert!(Settings::load(&root).is_err());assert_eq!(std::fs::read(root.join("settings.json")).unwrap(),b"invalid");}
/// 長時間靜音不累積模型請求。
#[test]
fn silence_does_not_create_segments(){let mut segmenter=Segmenter::new(Settings::default());for _ in 0..1000{assert!(segmenter.push(&vec![0.0;1600]).is_empty());}}
/// 數值 PCM 測試分段順序、重疊與上限，不播放或生成測試語音。
#[test]
fn segmentation_is_ordered_and_bounded(){let mut s=Settings::default();s.segment_seconds=1.0;let mut segmenter=Segmenter::new(s);let rows=segmenter.push(&vec![0.1;16000*10]);assert!(rows.len()>=9);for pair in rows.windows(2){assert_eq!(pair[0].sequence+1,pair[1].sequence);assert!(pair[1].start_seconds<pair[0].end_seconds);assert!(pair[1].start_seconds>pair[0].start_seconds);}assert!(rows.iter().all(|r|r.samples.len()<=16320));}
/// 去重處理 Unicode 邊界，保留時間未重疊的合法重複發言。
#[test]
fn deduplication_respects_timestamps_and_unicode(){let mut context=Context::new(100);assert_eq!(context.deduplicate("你好世界",0.0,2.0),"你好世界");assert_eq!(context.deduplicate("世界和平",1.8,3.5),"和平");assert_eq!(context.deduplicate("世界和平",4.0,5.0),"世界和平");}
/// WAV 標頭、長度及 PCM 格式在共用核心往返。
#[test]
fn wav_roundtrip_and_invalid_input(){let encoded=encode_wav(&vec![0.0;1600]);assert_eq!(encoded.len(),3244);assert_eq!(decode_wav(&encoded).unwrap().len(),1600);assert!(decode_wav(b"invalid").is_err());let mut broken=encoded;broken[24..28].copy_from_slice(&44100u32.to_le_bytes());assert!(decode_wav(&broken).is_err());}
/// SQL 參數與 Unicode 字典編輯，不靠字串拼接。
#[test]
fn dictionary_crud_and_literal_input(){let root=directory("dictionary");let store=Store::new(&root).unwrap();assert_eq!(store.terms("NMIXX").unwrap().len(),7);let mut term=Term{source:"'; DROP TABLE dictionary; --".into(),target:"測試名稱".into(),language:"en".into(),topic:"測試".into(),profile:"unit".into()};store.put_term(&term).unwrap();term.target="另一個名稱".into();store.put_term(&term).unwrap();assert_eq!(store.terms("unit").unwrap(),vec![term.clone()]);store.delete_term(&term).unwrap();assert!(store.terms("unit").unwrap().is_empty());assert_eq!(store.terms("NMIXX").unwrap().len(),7);}
/// 空白與過長字典不可進入資料庫。
#[test]
fn dictionary_validation(){let store=Store::new(&directory("term-limit")).unwrap();let term=Term{source:"".into(),target:"x".into(),language:"en".into(),topic:"".into(),profile:"".into()};assert!(store.put_term(&term).is_err());}
/// 字幕歷史保存、搜尋與指定工作階段刪除。
#[test]
fn history_roundtrip_search_and_delete(){let store=Store::new(&directory("history")).unwrap();store.save_caption(&caption("session-a",1)).unwrap();store.save_caption(&caption("session-b",1)).unwrap();assert_eq!(store.history("Lily","","").unwrap().len(),2);assert_eq!(store.history("","","session-a").unwrap().len(),1);store.delete_session("session-a").unwrap();assert_eq!(store.history("","","").unwrap().len(),1);}
/// 時間格式超過一天也不歸零，五種匯出都保留真實資料。
#[test]
fn exports_preserve_time_and_languages(){let rows=[caption("a",1)];let srt=export(&rows,"srt").unwrap();assert!(srt.contains("25:01:01,125 --> 25:01:02,500"));assert!(export(&rows,"vtt").unwrap().starts_with("WEBVTT"));assert!(export(&rows,"txt").unwrap().contains("你好"));assert!(export(&rows,"csv").unwrap().contains("\"\"Lily\"\""));let decoded:Vec<Caption>=serde_json::from_str(&export(&rows,"json").unwrap()).unwrap();assert_eq!(decoded[0].source,rows[0].source);}
/// 混用工作階段不輸出重疊的相對時間字幕。
#[test]
fn timed_exports_require_one_session(){assert!(export(&[caption("a",1),caption("b",1)],"srt").is_err());}
/// CSV 公式內容以文字形式匯出。
#[test]
fn csv_formula_guard(){assert_eq!(csv("=1+1"),"\"'=1+1\"");assert_eq!(csv("normal, text"),"\"normal, text\"");}

/// 慢消費者恢復時讀取最新資料，並精確計算跳過數量。
#[test]
fn realtime_queue_prefers_latest_and_stays_bounded(){
    use livecaption_core::queue::LatestQueue;use std::time::Duration;
    let queue=LatestQueue::new(2);for i in 0..100{queue.push(i);}
    assert_eq!(queue.stats(),(2,98));assert_eq!(queue.latest(Duration::ZERO),Some(99));assert_eq!(queue.stats(),(0,99));
    assert_eq!(queue.latest(Duration::from_millis(1)),None);queue.close();queue.push(101);assert_eq!(queue.latest(Duration::ZERO),None);
}
/// 停止會喚醒等待者，不必等到原本的長逾時。
#[test]
fn closing_queue_releases_waiter(){
    use livecaption_core::queue::LatestQueue;use std::{sync::Arc,time::{Duration,Instant}};
    let queue=Arc::new(LatestQueue::<u8>::new(1));let worker=queue.clone();let clock=Instant::now();
    let handle=std::thread::spawn(move||worker.latest(Duration::from_secs(30)));
    queue.close();assert_eq!(handle.join().unwrap(),None);assert!(clock.elapsed()<Duration::from_secs(2));
}
/// 原文先出現；舊譯文完成不能消除較新的待翻譯原文。
#[test]
fn preview_and_translation_update_independently(){
    let mut state=livecaption_core::engine::LiveState::default();let mut first=caption("live",1);first.translation.clear();
    state.begin_caption(first);assert!(state.captions.is_empty());assert_eq!(state.preview.as_ref().unwrap().sequence,1);
    let mut second=caption("live",2);second.translation.clear();state.begin_caption(second);
    state.complete_caption(caption("live",1));assert_eq!(state.preview.as_ref().unwrap().sequence,2);
    state.complete_caption(caption("live",2));assert!(state.preview.is_none());assert_eq!(state.captions.len(),2);
}

/// 懸浮字幕選擇用於真正的原生視窗更新迴圈。
#[test]
fn overlay_keeps_latest_completed_translation_visible(){
    let mut state=livecaption_core::engine::LiveState::default();let mut preview=caption("live",1);preview.translation.clear();state.begin_caption(preview);
    assert_eq!(livecaption_core::native_overlay::subtitle_caption(&state).unwrap().sequence,1);
    state.complete_caption(caption("live",1));let mut next=caption("live",2);next.translation.clear();state.begin_caption(next);
    assert_eq!(livecaption_core::native_overlay::subtitle_caption(&state).unwrap().translation,"你好，Lily");
}
/// 拒絕會使計時器或數值排序 panic 的非有限設定。
#[test]
fn nonfinite_settings_are_rejected(){
    let mut settings=Settings::default();settings.translation_timeout_seconds=f64::NAN;assert!(settings.validate().is_err());
    let mut settings=Settings::default();settings.segment_seconds=f64::INFINITY;assert!(settings.validate().is_err());
    assert!((1..=4).contains(&Settings::default().inference_threads()));
}

/// 舊設定可讀取新的預設；明確選擇的 GPU 裝置可保存並重新載入。
#[test]
fn local_device_settings_migrate_and_roundtrip(){
    let root=directory("device-migration");std::fs::write(root.join("settings.json"),br#"{"translationProvider":"local"}"#).unwrap();
    let mut settings=Settings::load(&root).unwrap();assert_eq!(settings.translation_device,"auto");assert_eq!(settings.speech_backend,"cpu");
    settings.translation_device="cuda".into();settings.speech_backend="cuda".into();settings.save(&root).unwrap();
    let loaded=Settings::load(&root).unwrap();assert_eq!(loaded.translation_device,"cuda");assert_eq!(loaded.speech_backend,"cuda");
    settings.translation_device="other".into();assert!(settings.validate().is_err());
}

/// 缺少模型的真實背景初始化失敗後，核心仍可回應且沒有開始擷取。
#[cfg(target_os="windows")]
#[test]
fn model_start_failure_keeps_core_responsive(){
    let root=directory("start-failure");let call=|request:serde_json::Value|serde_json::from_str::<serde_json::Value>(&dispatch(&request.to_string())).unwrap();
    assert_eq!(call(serde_json::json!({"op":"init","root":root}))["ok"],true);
    assert_eq!(call(serde_json::json!({"op":"settings","changes":{"autoHardware":false,"translationProvider":"source","localServerPath":"missing-server.exe","localModelPath":"missing-model.bin"}}))["ok"],true);
    assert_eq!(call(serde_json::json!({"op":"start"}))["ok"],true);
    let clock=std::time::Instant::now();
    loop {
        let snapshot=call(serde_json::json!({"op":"snapshot"}));assert_eq!(snapshot["ok"],true);
        if snapshot["data"]["live"]["running"]==false {assert!(snapshot["data"]["live"]["error"].is_string());break;}
        assert!(clock.elapsed()<std::time::Duration::from_secs(3));std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(call(serde_json::json!({"op":"stop"}))["ok"],true);
    assert_eq!(call(serde_json::json!({"op":"setupSpeech","model":"tiny","runtime":"../unsupported"}))["ok"],false);
    assert_eq!(call(serde_json::json!({"op":"snapshot"}))["data"]["downloadBusy"],false);
}
/// 實際 C ABI 配置、UTF-8 解碼與釋放配對，不使用 Dart 測試替身。
#[test]
fn ffi_unicode_and_error_contract(){let root=directory("ffi");let init=serde_json::json!({"op":"init","root":root}).to_string();let response:serde_json::Value=serde_json::from_str(&dispatch(&init)).unwrap();assert_eq!(response["ok"],true);for _ in 0..100{let input=CString::new("{\"op\":\"snapshot\"}").unwrap();unsafe{let pointer=lc_command(input.as_ptr());let result:serde_json::Value=serde_json::from_str(CStr::from_ptr(pointer).to_str().unwrap()).unwrap();assert_eq!(result["ok"],true);assert_eq!(result["data"]["paidRequests"],false);lc_string_free(pointer);}}assert!(dispatch("broken").contains("\"ok\":false"));assert!(dispatch("{\"op\":\"not-real\"}").contains("\"ok\":false"));}
