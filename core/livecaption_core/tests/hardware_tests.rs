use livecaption_core::{config::Settings, dispatch, hardware::{self, CudaDevice, HardwareInfo}, models::RUNTIME_VERSION};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// 能力與檔案測試替身只驗證決策，不能當成 RTX 3070／模型實測。
fn cpu() -> HardwareInfo {
    HardwareInfo { platform: "windows".into(), cpu_name: "fixture CPU".into(), logical_cpus: 12,
        memory_bytes: 16 * 1024 * 1024 * 1024, cuda_driver_version: None, cuda_devices: vec![], notes: vec![] }
}
fn rtx() -> HardwareInfo {
    let mut h = cpu(); h.memory_bytes = 32 * 1024 * 1024 * 1024; h.cuda_driver_version = Some(12040);
    h.cuda_devices.push(CudaDevice { name: "fixture RTX 3070".into(), memory_bytes: 8 * 1024 * 1024 * 1024, compute_major: 8, compute_minor: 6 }); h
}
fn directory(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/hardware-auto/tests")
        .join(format!("{name}-{}-{}", std::process::id(), chrono::Utc::now().timestamp_nanos_opt().unwrap()));
    std::fs::create_dir_all(&path).unwrap(); path
}
fn installed(root: &Path, backend: &str, model: &str) {
    let suffix = if backend == "cuda" { "-cuda" } else { "" };
    let runtime = root.join("models").join(format!("runtime-{RUNTIME_VERSION}{suffix}/bin"));
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::write(runtime.join("whisper-server.exe"), b"not an engine; selection test only").unwrap();
    std::fs::write(root.join(format!("models/ggml-{model}.bin")), b"not a model; selection test only").unwrap();
}

#[test]
fn cpu_and_rtx_have_different_conservative_profiles() {
    let c = cpu().recommended(); let g = rtx().recommended();
    assert_eq!((&*c.backend, &*c.model, &*c.translation_device), ("cpu", "tiny", "cpu"));
    assert_eq!((&*g.backend, &*g.model, &*g.translation_device), ("cuda", "base", "auto"));
    assert_eq!(c.cpu_threads, 4); assert_eq!(g.cpu_threads, 2);
    assert!(g.segment_seconds < c.segment_seconds); assert_eq!(g.queue_limit, 2);
}

#[test]
fn direct_model_reselects_only_installed_runtime_and_keeps_license(){
    let root=directory("direct-runtime");installed(&root,"cpu","tiny");
    for backend in ["cpu","cuda"] {let path=root.join(format!("models/translation-runtime-{}-{backend}",livecaption_core::direct::RUNTIME_VERSION));std::fs::create_dir_all(&path).unwrap();std::fs::write(path.join("llama-server.exe"),b"fixture only").unwrap();}
    let mut s=Settings{local_translation_engine:"hy".into(),hy_license_accepted:false,..Settings::default()};
    hardware::apply_automatic(&mut s,&root,&rtx());assert_eq!(s.hy_backend,"cuda");assert_eq!(s.translation_device,"auto");assert_eq!(s.segment_seconds,2.4);assert!(!s.hy_license_accepted);
    hardware::apply_automatic(&mut s,&root,&cpu());assert_eq!(s.hy_backend,"cpu");assert_eq!(s.translation_device,"cpu");assert!(s.hy_server_path.contains("b13810-cpu"));
}

#[test]
fn absent_old_or_inadequate_cuda_stays_on_cpu() {
    let mut h = rtx(); h.cuda_driver_version = None; assert_eq!(h.recommended().backend, "cpu");
    h.cuda_driver_version = Some(12030); assert_eq!(h.recommended().backend, "cpu");
    h.cuda_driver_version = Some(12040); h.cuda_devices[0].memory_bytes = 1024 * 1024 * 1024;
    assert_eq!(h.recommended().backend, "cpu"); h.cuda_devices[0].memory_bytes *= 8;
    h.cuda_devices[0].compute_major = 3; assert_eq!(h.recommended().backend, "cpu");
    h = rtx(); h.platform = "ios".into(); assert_eq!(h.recommended().backend, "cpu");
    h = cpu(); h.logical_cpus = 1; h.memory_bytes = 4 * 1024 * 1024 * 1024;
    assert_eq!(h.recommended().cpu_threads, 1);
}

#[test]
fn copied_data_reselects_portable_paths_and_low_latency_parameters() {
    let root = directory("switch"); installed(&root, "cpu", "tiny"); installed(&root, "cuda", "base");
    let mut s = Settings::default(); s.speech_backend = "cuda".into(); s.local_server_path = "Z:/missing-old-pc/server.exe".into();
    s.segment_seconds = 10.0; s.cpu_threads = 16;
    let c = hardware::apply_automatic(&mut s, &root, &cpu());
    assert_eq!(s.speech_backend, "cpu"); assert_eq!(s.translation_device, "cpu"); assert_eq!(s.cpu_threads, 4);
    assert_eq!(s.segment_seconds, 1.5); assert!(!Path::new(&s.local_server_path).is_absolute());
    assert!(c.runtime_ready && c.model_ready); assert!(s.local_model_path.ends_with("ggml-tiny.bin"));
    let g = hardware::apply_automatic(&mut s, &root, &rtx());
    assert_eq!(s.speech_backend, "cuda"); assert_eq!(s.cpu_threads, 2); assert!(g.recommended_installed);
    assert!(s.local_server_path.contains("-cuda")); assert!(s.local_model_path.ends_with("ggml-base.bin"));
    let fallback = hardware::cpu_fallback(&s, &root).unwrap();
    assert_eq!(fallback.speech_backend, "cpu"); assert_eq!(fallback.translation_device, "cpu");
    assert!(fallback.local_model_path.ends_with("ggml-tiny.bin"));
}

#[test]
fn missing_cuda_uses_installed_cpu_without_downloading() {
    let root = directory("missing-cuda"); installed(&root, "cpu", "tiny"); let mut s = Settings::default();
    let plan = hardware::apply_automatic(&mut s, &root, &rtx());
    assert_eq!(plan.recommended.backend, "cuda"); assert_eq!(plan.applied.backend, "cpu");
    assert!(plan.runtime_ready && plan.model_ready); assert!(!plan.recommended_installed);
    assert!(!root.join(format!("models/runtime-{RUNTIME_VERSION}-cuda")).exists());
    assert!(plan.message.contains("尚未安裝"));
}

#[test]
fn incomplete_files_are_reported_and_large_models_are_not_auto_selected() {
    let root = directory("missing"); let mut s = Settings::default();
    let plan = hardware::apply_automatic(&mut s, &root, &cpu());
    assert!(!plan.runtime_ready && !plan.model_ready); assert!(!root.join("models").exists());
    assert!(hardware::cpu_fallback(&s, &root).is_none());
    installed(&root, "cpu", "medium");
    let plan = hardware::apply_automatic(&mut s, &root, &cpu());
    assert!(plan.runtime_ready && !plan.model_ready); assert!(s.local_model_path.is_empty());
}

#[test]
fn manual_settings_survive_detection_and_legacy_settings_enable_auto() {
    let root = directory("manual"); let mut s = Settings::default(); s.auto_hardware = false;
    s.segment_seconds = 2.8; s.cpu_threads = 7; s.speech_backend = "cuda".into(); s.local_model_path = "custom-model.bin".into();
    let before = serde_json::to_value(&s).unwrap(); hardware::apply_automatic(&mut s, &root, &cpu());
    assert_eq!(before, serde_json::to_value(&s).unwrap());
    let legacy: Settings = serde_json::from_value(json!({"schemaVersion":1})).unwrap(); assert!(legacy.auto_hardware);
    s.save(&root).unwrap(); assert!(!Settings::load(&root).unwrap().auto_hardware);
}

/// 真正核心命令驗證自動／手動切換，不啟動辨識或任何下載。
#[test]
fn backend_switches_mode_and_hardware_query_never_starts_audio_or_downloads() {
    let root = directory("commands");
    let call = |value: Value| serde_json::from_str::<Value>(&dispatch(&value.to_string())).unwrap();
    let first = call(json!({"op":"init","root":root})); assert_eq!(first["ok"], true);
    assert!(first["data"]["hardware"]["logicalCpus"].as_u64().unwrap() > 0);
    assert_eq!(first["data"]["settings"]["autoHardware"], true);
    assert_eq!(call(json!({"op":"settings","changes":{"segmentSeconds":2.8}}))["ok"], false);
    let manual = call(json!({"op":"settings","changes":{"autoHardware":false,"segmentSeconds":2.8,"cpuThreads":3}}));
    assert_eq!(manual["ok"], true); let refreshed = call(json!({"op":"refreshHardware"}));
    assert_eq!(refreshed["data"]["settings"]["segmentSeconds"], 2.8);
    let automatic = call(json!({"op":"settings","changes":{"autoHardware":true}})); assert_eq!(automatic["ok"], true);
    assert_eq!(automatic["data"]["live"]["running"], false); assert_eq!(automatic["data"]["downloadBusy"], false);
    assert_eq!(automatic["data"]["paidRequests"], false); assert!(!root.join("models").exists());
}
