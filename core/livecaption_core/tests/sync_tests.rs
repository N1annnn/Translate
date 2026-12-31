use livecaption_core::{
    dispatch,
    engine::LiveState,
    sync::{private_address, validate_caption, Invitation, SyncHost, SyncReceiver},
    text::Caption,
};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

fn view() -> Arc<Mutex<LiveState>> {
    Arc::new(Mutex::new(LiveState::default()))
}
fn wait(mut check: impl FnMut() -> bool) {
    let clock = Instant::now();
    while !check() {
        assert!(
            clock.elapsed() < Duration::from_secs(8),
            "條件逾時；未輸出任何授權內容"
        );
        thread::sleep(Duration::from_millis(20));
    }
}
fn caption(sequence: u64, translation: &str) -> Caption {
    Caption {
        session_id: "synthetic-sync".into(),
        sequence,
        start_seconds: 0.0,
        end_seconds: 1.0,
        source: "自行編寫的同步測試原文".into(),
        translation: translation.into(),
        language: "ko".into(),
        speech_model: "synthetic fixture; no model".into(),
        translation_model: "synthetic fixture; no translation".into(),
        speech_ms: 0.0,
        translation_ms: 0.0,
        end_to_end_ms: 0.0,
        source_device: "本機測試來源".into(),
    }
}

#[test]
fn tls_pairing_approval_drafts_finals_no_history_and_revocation() {
    let source = view();
    source
        .lock()
        .unwrap()
        .complete_caption(caption(1, "不應自動傳送的舊字幕"));
    let mut host = SyncHost::start("127.0.0.1", 0, source.clone()).unwrap();
    let invitation = host.invitation().unwrap();
    let target = view();
    let mut receiver = SyncReceiver::start(&invitation, "本機接收端", target.clone()).unwrap();
    wait(|| !host.snapshot().pending.is_empty());
    assert!(target.lock().unwrap().captions.is_empty());
    assert!(!receiver.snapshot().connected);
    source
        .lock()
        .unwrap()
        .complete_caption(caption(2, "核准前的字幕不補送"));
    let request = host.snapshot().pending[0].id.clone();
    host.approve(&request, true).unwrap();
    wait(|| receiver.snapshot().connected);
    assert!(target.lock().unwrap().captions.is_empty());
    source
        .lock()
        .unwrap()
        .update_translation_preview(caption(3, "暫譯甲"));
    wait(|| {
        target
            .lock()
            .unwrap()
            .translation_preview
            .as_ref()
            .is_some_and(|c| c.translation == "暫譯甲")
    });
    source
        .lock()
        .unwrap()
        .update_translation_preview(caption(3, "暫譯甲乙"));
    wait(|| {
        target
            .lock()
            .unwrap()
            .translation_preview
            .as_ref()
            .is_some_and(|c| c.translation == "暫譯甲乙")
    });
    source
        .lock()
        .unwrap()
        .complete_caption(caption(3, "正式定稿"));
    wait(|| target.lock().unwrap().captions.len() == 1);
    assert!(target.lock().unwrap().translation_preview.is_none());
    thread::sleep(Duration::from_millis(250));
    assert_eq!(target.lock().unwrap().captions.len(), 1);
    let public = serde_json::to_string(&host.snapshot()).unwrap()
        + &serde_json::to_string(&receiver.snapshot()).unwrap();
    assert!(
        !public.contains("\"token\"")
            && !public.contains("\"ticket\"")
            && !public.contains("PRIVATE KEY")
    );
    let id = receiver.snapshot().device_id.unwrap();
    host.revoke(&id).unwrap();
    wait(|| !receiver.snapshot().running);
    assert!(receiver.snapshot().error.is_some());
    let clock = Instant::now();
    receiver.stop();
    host.stop();
    assert!(clock.elapsed() < Duration::from_secs(2));
    host.stop();
    receiver.stop();
}
#[test]
fn pending_cancellation_and_one_use_invitation_are_enforced() {
    let mut host = SyncHost::start("127.0.0.1", 0, view()).unwrap();
    let invite = host.invitation().unwrap();
    let mut receiver = SyncReceiver::start(&invite, "取消接收端", view()).unwrap();
    wait(|| !host.snapshot().pending.is_empty());
    let clock = Instant::now();
    receiver.stop();
    assert!(clock.elapsed() < Duration::from_secs(2));
    wait(|| host.snapshot().pending.is_empty());
    let mut replay = SyncReceiver::start(&invite, "已使用的邀請", view()).unwrap();
    wait(|| !replay.snapshot().running);
    assert!(!replay.snapshot().connected);
    assert!(host.snapshot().pending.is_empty());
    replay.stop();
    host.stop();
}
#[test]
fn replacing_invitation_and_explicit_denial_never_authorize_receiver() {
    let mut host = SyncHost::start("127.0.0.1", 0, view()).unwrap();
    let old = host.invitation().unwrap();
    let current = host.invitation().unwrap();
    let mut first = SyncReceiver::start(&old, "舊邀請", view()).unwrap();
    wait(|| !first.snapshot().running);
    assert!(host.snapshot().pending.is_empty());
    first.stop();
    let target = view();
    let mut second = SyncReceiver::start(&current, "拒絕的接收端", target.clone()).unwrap();
    wait(|| !host.snapshot().pending.is_empty());
    let id = host.snapshot().pending[0].id.clone();
    host.approve(&id, false).unwrap();
    wait(|| !second.snapshot().running);
    assert!(second.snapshot().error.is_some());
    assert!(host.snapshot().peers.is_empty());
    assert!(target.lock().unwrap().captions.is_empty());
    second.stop();
    host.stop();
}
#[test]
fn wrong_pinned_certificate_never_reaches_approval_or_receives_captions() {
    let mut a = SyncHost::start("127.0.0.1", 0, view()).unwrap();
    let mut b = SyncHost::start("127.0.0.1", 0, view()).unwrap();
    let mut wrong = Invitation::decode(&a.invitation().unwrap()).unwrap();
    let other = Invitation::decode(&b.invitation().unwrap()).unwrap();
    wrong.certificate = other.certificate;
    let target = view();
    let mut receiver =
        SyncReceiver::start(&wrong.encode().unwrap(), "錯誤憑證測試", target.clone()).unwrap();
    wait(|| !receiver.snapshot().running);
    assert!(a.snapshot().pending.is_empty());
    assert!(a.snapshot().peers.is_empty());
    assert!(target.lock().unwrap().captions.is_empty());
    receiver.stop();
    a.stop();
    b.stop();
}
#[test]
fn private_endpoints_protocol_and_caption_bounds() {
    for value in [
        "0.0.0.0",
        "8.8.8.8",
        "255.255.255.255",
        "::1",
        "example.com",
        "169.254.1.2",
    ] {
        assert!(private_address(value).is_err());
    }
    for value in ["127.0.0.1", "192.168.1.2", "10.1.2.3", "172.16.1.2"] {
        assert!(private_address(value).is_ok());
    }
    assert!(Invitation::decode("not an invitation").is_err());
    assert!(Invitation::decode(&"x".repeat(20000)).is_err());
    let mut c = caption(1, "合法");
    assert!(validate_caption(&c).is_ok());
    c.speech_ms = f64::NAN;
    assert!(validate_caption(&c).is_err());
    c.speech_ms = 0.0;
    c.translation = "字".repeat(30_000);
    assert!(validate_caption(&c).is_err());
}
#[test]
fn initialization_does_not_listen_and_shutdown_releases_service() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../artifacts/device-sync/tests")
        .join(format!(
            "command-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
    std::fs::create_dir_all(&root).unwrap();
    let call = |value: Value| serde_json::from_str::<Value>(&dispatch(&value.to_string())).unwrap();
    let init = call(json!({"op":"init","root":root}));
    assert!(init["ok"].as_bool().unwrap());
    assert!(init["data"]["syncHost"].is_null());
    assert!(init["data"]["syncReceiver"].is_null());
    assert_eq!(init["data"]["live"]["running"], false);
    for invalid in [json!(-1), json!(65536), json!("not-port")] {
        assert_eq!(
            call(json!({"op":"syncHostStart","address":"127.0.0.1","port":invalid}))["ok"],
            false
        );
    }
    assert_eq!(
        call(json!({"op":"syncHostStart","address":"0.0.0.0","port":0}))["ok"],
        false
    );
    assert_eq!(
        call(json!({"op":"syncHostStart","address":"127.0.0.1","port":0}))["data"]["syncHost"]
            ["running"],
        true
    );
    let stopped = call(json!({"op":"shutdown"}));
    assert!(stopped["data"]["syncHost"].is_null());
    assert!(stopped["data"]["syncReceiver"].is_null());
    assert_eq!(stopped["data"]["live"]["running"], false);
}

#[test]
fn backend_receives_without_models_and_does_not_save_remote_history() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../artifacts/device-sync/tests")
        .join(format!(
            "receiver-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
    std::fs::create_dir_all(&root).unwrap();
    let settings = livecaption_core::config::Settings {
        save_history: true,
        ..Default::default()
    };
    settings.save(&root).unwrap();
    let call = |value: Value| serde_json::from_str::<Value>(&dispatch(&value.to_string())).unwrap();
    let initialized = call(json!({"op":"init","root":root}));
    assert_eq!(initialized["data"]["offlineTranslation"]["ready"], false);
    let source = view();
    let mut host = SyncHost::start("127.0.0.1", 0, source.clone()).unwrap();
    let invitation = host.invitation().unwrap();
    assert_eq!(
        call(json!({"op":"syncConnect","invitation":invitation,"name":"無模型接收端"}))["ok"],
        true
    );
    wait(|| !host.snapshot().pending.is_empty());
    host.approve(&host.snapshot().pending[0].id, true).unwrap();
    wait(|| call(json!({"op":"snapshot"}))["data"]["syncReceiver"]["connected"] == true);
    assert_eq!(call(json!({"op":"start"}))["ok"], false);
    source
        .lock()
        .unwrap()
        .complete_caption(caption(1, "無模型接收測試"));
    wait(|| {
        call(json!({"op":"snapshot"}))["data"]["receivedLive"]["captions"]
            .as_array()
            .is_some_and(|c| c.len() == 1)
    });
    assert_eq!(call(json!({"op":"history"}))["data"], json!([]));
    let stopped = call(json!({"op":"shutdown"}));
    assert_eq!(stopped["data"]["receivedLive"]["running"], false);
    assert_eq!(stopped["data"]["live"]["running"], false);
    host.stop();
}
