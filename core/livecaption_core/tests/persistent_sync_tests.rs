//! 只使用獨立 artifacts、目前 Windows 帳戶 DPAPI 與 localhost；不擷取音訊或讀取使用者配對。
use livecaption_core::{
    engine::LiveState,
    store::Store,
    sync::{
        dictionary::{DictionaryBundle, DictionaryInbox},
        vault::SyncVault,
        SyncHost, SyncReceiver,
    },
    text::Term,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

fn root(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../artifacts/permanent-sync/tests")
        .join(format!(
            "{}-{}-{name}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
    std::fs::create_dir_all(&path).unwrap();
    path
}
fn live() -> Arc<Mutex<LiveState>> {
    Arc::new(Mutex::new(LiveState::default()))
}
fn inbox() -> Arc<Mutex<DictionaryInbox>> {
    Arc::new(Mutex::new(DictionaryInbox::default()))
}
fn wait(mut check: impl FnMut() -> bool) {
    let clock = Instant::now();
    while !check() {
        assert!(
            clock.elapsed() < Duration::from_secs(12),
            "同步測試逾時；不輸出授權內容"
        );
        thread::sleep(Duration::from_millis(20));
    }
}
fn term(source: &str, target: &str) -> Term {
    Term {
        source: source.into(),
        target: target.into(),
        language: "ko".into(),
        topic: "同步測試".into(),
        profile: "test-sync".into(),
    }
}

#[test]
#[cfg(windows)]
fn dpapi_pairing_survives_recreation_and_revocation_survives_restart() {
    let a = root("source");
    let b = root("receiver");
    let vault_a = SyncVault::new(&a);
    let vault_b = SyncVault::new(&b);
    let mut host =
        SyncHost::start_with_storage("127.0.0.1", 0, live(), Some(vault_a.clone()), inbox())
            .unwrap();
    let fingerprint = host.snapshot().fingerprint;
    let invitation = host.invitation().unwrap();
    let mut receiver = SyncReceiver::start_with_storage(
        &invitation,
        "永久測試接收端",
        live(),
        true,
        Some(vault_b.clone()),
        inbox(),
    )
    .unwrap();
    wait(|| !host.snapshot().pending.is_empty());
    assert!(host.snapshot().pending[0].remember_requested);
    host.approve_remember(&host.snapshot().pending[0].id, true, true)
        .unwrap();
    wait(|| receiver.snapshot().connected);
    assert!(receiver.snapshot().remembered);
    assert_eq!(vault_a.snapshot().peers.len(), 1);
    assert_eq!(vault_b.snapshot().sources.len(), 1);
    let device = receiver.snapshot().device_id.unwrap();
    receiver.stop();
    host.stop();
    drop(receiver);
    drop(host);
    drop(vault_a);
    drop(vault_b);
    // 重新建立所有服務與儲存物件，驗證憑證與個別授權來自磁碟，不是舊物件記憶體。
    let vault_a = SyncVault::new(&a);
    let vault_b = SyncVault::new(&b);
    let mut host =
        SyncHost::start_with_storage("127.0.0.1", 0, live(), Some(vault_a.clone()), inbox())
            .unwrap();
    assert_eq!(fingerprint, host.snapshot().fingerprint);
    let mut receiver = SyncReceiver::reconnect(
        vault_b.clone(),
        &fingerprint,
        Some("127.0.0.1"),
        Some(host.snapshot().port),
        live(),
        inbox(),
    )
    .unwrap();
    wait(|| receiver.snapshot().connected);
    assert!(host.snapshot().pending.is_empty());
    assert_eq!(vault_b.sources().unwrap()[0].port, host.snapshot().port);
    let public = serde_json::to_string(&vault_b.snapshot()).unwrap()
        + &serde_json::to_string(&host.snapshot()).unwrap();
    assert!(
        !public.contains("\"token\"")
            && !public.contains("\"key\"")
            && !public.contains("\"certificate\"")
    );
    let db = rusqlite::Connection::open(b.join("sync-secrets.db")).unwrap();
    let blob: Vec<u8> = db
        .query_row("SELECT protected FROM vault", [], |r| r.get(0))
        .unwrap();
    let text = String::from_utf8_lossy(&blob);
    assert!(
        !text.contains("永久測試接收端")
            && !text.contains("\"token\"")
            && !text.contains("\"key\"")
    );
    host.revoke(&device).unwrap();
    wait(|| !receiver.snapshot().running);
    receiver.stop();
    host.stop();
    drop(host);
    let mut host =
        SyncHost::start_with_storage("127.0.0.1", 0, live(), Some(SyncVault::new(&a)), inbox())
            .unwrap();
    assert!(host.snapshot().peers.is_empty());
    let mut rejected = SyncReceiver::reconnect(
        vault_b.clone(),
        &fingerprint,
        None,
        Some(host.snapshot().port),
        live(),
        inbox(),
    )
    .unwrap();
    wait(|| !rejected.snapshot().running);
    assert!(rejected.snapshot().error.is_some());
    assert!(host.snapshot().pending.is_empty());
    vault_b.forget(&fingerprint).unwrap();
    assert!(vault_b.snapshot().sources.is_empty());
    rejected.stop();
    host.stop();
}

#[test]
#[cfg(windows)]
fn saved_pairing_rejects_a_different_server_without_replacing_saved_endpoint() {
    let a = root("trusted-source");
    let b = root("pinned-receiver");
    let va = SyncVault::new(&a);
    let vb = SyncVault::new(&b);
    let mut trusted =
        SyncHost::start_with_storage("127.0.0.1", 0, live(), Some(va), inbox()).unwrap();
    let original_port = trusted.snapshot().port;
    let fingerprint = trusted.snapshot().fingerprint;
    let mut receiver = SyncReceiver::start_with_storage(
        &trusted.invitation().unwrap(),
        "固定信任測試",
        live(),
        true,
        Some(vb.clone()),
        inbox(),
    )
    .unwrap();
    wait(|| !trusted.snapshot().pending.is_empty());
    trusted
        .approve_remember(&trusted.snapshot().pending[0].id, true, true)
        .unwrap();
    wait(|| receiver.snapshot().connected);
    receiver.stop();
    trusted.stop();
    let mut other = SyncHost::start("127.0.0.1", 0, live()).unwrap();
    let mut receiver = SyncReceiver::reconnect(
        vb.clone(),
        &fingerprint,
        None,
        Some(other.snapshot().port),
        live(),
        inbox(),
    )
    .unwrap();
    wait(|| receiver.snapshot().status.starts_with("連線中斷"));
    assert!(!receiver.snapshot().connected && other.snapshot().pending.is_empty());
    assert_eq!(vb.sources().unwrap()[0].port, original_port);
    receiver.stop();
    other.stop();
}

#[test]
#[cfg(windows)]
fn permanent_pairing_requires_both_sides_to_opt_in() {
    for (sender_remembers, receiver_remembers) in [(false, true), (true, false), (false, false)] {
        let a = root("opt-in-a");
        let b = root("opt-in-b");
        let va = SyncVault::new(&a);
        let vb = SyncVault::new(&b);
        let mut host =
            SyncHost::start_with_storage("127.0.0.1", 0, live(), Some(va.clone()), inbox())
                .unwrap();
        let mut receiver = SyncReceiver::start_with_storage(
            &host.invitation().unwrap(),
            "僅本次測試端",
            live(),
            receiver_remembers,
            Some(vb.clone()),
            inbox(),
        )
        .unwrap();
        wait(|| !host.snapshot().pending.is_empty());
        host.approve_remember(&host.snapshot().pending[0].id, true, sender_remembers)
            .unwrap();
        wait(|| receiver.snapshot().connected);
        assert!(!receiver.snapshot().remembered);
        assert!(va.snapshot().peers.is_empty());
        assert!(vb.snapshot().sources.is_empty());
        receiver.stop();
        host.stop();
    }
}

#[test]
#[cfg(windows)]
fn corrupted_vault_is_preserved_and_local_dictionary_still_works() {
    let path = root("corrupt");
    let vault = SyncVault::new(&path);
    assert!(vault.snapshot().error.is_none());
    let db = rusqlite::Connection::open(path.join("sync-secrets.db")).unwrap();
    db.execute(
        "INSERT INTO vault(id,protected) VALUES(1,?)",
        [b"corrupted protected data".as_slice()],
    )
    .unwrap();
    vault.refresh();
    assert!(vault.snapshot().error.is_some());
    assert!(SyncHost::start_with_storage("127.0.0.1", 0, live(), Some(vault), inbox()).is_err());
    let preserved: Vec<u8> = db
        .query_row("SELECT protected FROM vault", [], |r| r.get(0))
        .unwrap();
    assert_eq!(preserved, b"corrupted protected data");
    let store = Store::new(&path).unwrap();
    store.put_term(&term("本機", "仍可編輯")).unwrap();
    assert_eq!(store.terms("test-sync").unwrap().len(), 1);
}

#[test]
fn dictionary_roundtrip_is_bidirectional_and_never_applies_without_confirmation() {
    let source = Store::new(&root("dictionary-source")).unwrap();
    let target = Store::new(&root("dictionary-target")).unwrap();
    source.put_term(&term("새말", "新詞")).unwrap();
    source.put_term(&term("충돌", "收到的譯名")).unwrap();
    target.put_term(&term("충돌", "本機譯名")).unwrap();
    let source_inbox = inbox();
    let target_inbox = inbox();
    let mut host =
        SyncHost::start_with_storage("127.0.0.1", 0, live(), None, source_inbox.clone()).unwrap();
    let mut receiver = SyncReceiver::start_with_storage(
        &host.invitation().unwrap(),
        "雙向字典測試",
        live(),
        false,
        None,
        target_inbox.clone(),
    )
    .unwrap();
    wait(|| !host.snapshot().pending.is_empty());
    host.approve(&host.snapshot().pending[0].id, true).unwrap();
    wait(|| receiver.snapshot().connected);
    let device = receiver.snapshot().device_id.unwrap();
    let bundle = DictionaryBundle::new(source.terms("test-sync").unwrap()).unwrap();
    let transfer = bundle.id.clone();
    host.send_dictionary(&device, bundle).unwrap();
    wait(|| target_inbox.lock().unwrap().snapshot().is_some());
    wait(|| {
        host.snapshot()
            .dictionary_transfers
            .get(&device)
            .is_some_and(|t| t.status == "received")
    });
    assert_eq!(target.terms("test-sync").unwrap().len(), 1);
    // 同時收到另一批不能覆蓋使用者尚未確認的第一批。
    host.send_dictionary(
        &device,
        DictionaryBundle::new(vec![term("또", "稍後")]).unwrap(),
    )
    .unwrap();
    wait(|| {
        host.snapshot()
            .dictionary_transfers
            .get(&device)
            .is_some_and(|t| t.status == "busy")
    });
    assert_eq!(
        target_inbox.lock().unwrap().snapshot().unwrap().id,
        transfer
    );
    let entries = source.terms("test-sync").unwrap();
    let preview = target.preview_dictionary(&entries).unwrap();
    assert_eq!((preview.added, preview.conflicts), (1, 1));
    let applied = target
        .merge_dictionary(&entries, "keepLocal", &preview.revision)
        .unwrap();
    assert_eq!((applied.added, applied.updated, applied.kept), (1, 0, 1));
    assert!(target
        .terms("test-sync")
        .unwrap()
        .iter()
        .any(|t| t.target == "本機譯名"));
    target_inbox.lock().unwrap().discard(&transfer).unwrap();
    receiver
        .send_dictionary(DictionaryBundle::new(target.terms("test-sync").unwrap()).unwrap())
        .unwrap();
    wait(|| source_inbox.lock().unwrap().snapshot().is_some());
    wait(|| {
        receiver
            .snapshot()
            .dictionary_transfer
            .is_some_and(|t| t.status == "received")
    });
    assert!(source
        .terms("test-sync")
        .unwrap()
        .iter()
        .any(|t| t.target == "收到的譯名"));
    let entries = target.terms("test-sync").unwrap();
    let preview = source.preview_dictionary(&entries).unwrap();
    source
        .merge_dictionary(&entries, "useIncoming", &preview.revision)
        .unwrap();
    assert!(source
        .terms("test-sync")
        .unwrap()
        .iter()
        .any(|t| t.target == "本機譯名"));
    assert!(
        source.history("", "", "").unwrap().is_empty()
            && target.history("", "", "").unwrap().is_empty()
    );
    receiver.stop();
    host.stop();
}

#[test]
fn dictionary_merge_rejects_stale_previews_invalid_batches_and_rolls_back_on_write_failure() {
    let path = root("atomic-merge");
    let store = Store::new(&path).unwrap();
    let entries = vec![term("一", "新譯名"), term("二", "第二筆")];
    let preview = store.preview_dictionary(&entries).unwrap();
    store.put_term(&term("一", "預覽後編輯")).unwrap();
    assert!(store
        .merge_dictionary(&entries, "useIncoming", &preview.revision)
        .is_err());
    assert_eq!(store.terms("test-sync").unwrap().len(), 1);
    let preview = store.preview_dictionary(&entries).unwrap();
    let mut invalid = entries.clone();
    invalid[1].profile = "x".repeat(81);
    assert!(store
        .merge_dictionary(&invalid, "useIncoming", &preview.revision)
        .is_err());
    assert!(store
        .preview_dictionary(&[entries[0].clone(), entries[0].clone()])
        .is_err());
    let db = rusqlite::Connection::open(path.join("livecaption-rust.db")).unwrap();
    db.execute_batch("CREATE TRIGGER fail_second BEFORE INSERT ON dictionary WHEN NEW.source='二' BEGIN SELECT RAISE(ABORT,'synthetic write failure'); END;").unwrap();
    assert!(store
        .merge_dictionary(&entries, "useIncoming", &preview.revision)
        .is_err());
    assert_eq!(store.terms("test-sync").unwrap()[0].target, "預覽後編輯");
    assert_eq!(store.terms("NMIXX").unwrap().len(), 7);
}

#[test]
fn large_dictionary_transfer_respects_limits_and_full_count() {
    let source_inbox = inbox();
    let target_inbox = inbox();
    let mut host =
        SyncHost::start_with_storage("127.0.0.1", 0, live(), None, source_inbox).unwrap();
    let mut receiver = SyncReceiver::start_with_storage(
        &host.invitation().unwrap(),
        "大量字典測試",
        live(),
        false,
        None,
        target_inbox.clone(),
    )
    .unwrap();
    wait(|| !host.snapshot().pending.is_empty());
    host.approve(&host.snapshot().pending[0].id, true).unwrap();
    wait(|| receiver.snapshot().connected);
    let entries: Vec<Term> = (0..10_000)
        .map(|n| term(&format!("test-{n:05}"), "測試譯名"))
        .collect();
    let mut oversized = entries.clone();
    oversized.push(term("extra", "上限外"));
    assert!(DictionaryBundle::new(oversized).is_err());
    let oversized: Vec<Term> = (0..2_000)
        .map(|n| term(&format!("{n}{}", "字".repeat(190)), &"字".repeat(200)))
        .collect();
    assert!(DictionaryBundle::new(oversized).is_err());
    host.send_dictionary(
        &receiver.snapshot().device_id.unwrap(),
        DictionaryBundle::new(entries).unwrap(),
    )
    .unwrap();
    wait(|| target_inbox.lock().unwrap().snapshot().is_some());
    assert_eq!(
        target_inbox.lock().unwrap().snapshot().unwrap().count,
        10_000
    );
    receiver.stop();
    host.stop();
}
