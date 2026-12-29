use livecaption_core::{config::Settings, dispatch, offline::{self, Paths}};
use serde_json::{json, Value};
use std::{fs, path::PathBuf};

/// 所有模型與 Python 都是檔案測試替身；不讀取使用者設定、不執行推論或下載。
fn directory(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../artifacts/offline-link/tests")
        .join(format!("{name}-{}-{}", std::process::id(), chrono::Utc::now().timestamp_micros()));
    fs::create_dir_all(&root).unwrap(); root.canonicalize().unwrap()
}
fn installation(root: &std::path::Path) -> (PathBuf, Paths) {
    let project = root.join("project");
    let paths = Paths { python: project.join(".tools/offline-python/Scripts/python.exe"),
        bridge: project.join("providers/local/argos_bridge.py"), models: project.join("runtime-data/translation-models") };
    fs::create_dir_all(paths.python.parent().unwrap()).unwrap(); fs::write(&paths.python, b"fixture").unwrap();
    fs::create_dir_all(paths.bridge.parent().unwrap()).unwrap(); fs::write(&paths.bridge, b"# fixture").unwrap();
    fs::create_dir_all(paths.models.join("en_zh/model")).unwrap();
    fs::write(paths.models.join("en_zh/metadata.json"), b"{}").unwrap();
    fs::write(paths.models.join("en_zh/model/model.bin"), b"fixture").unwrap();
    (project, paths)
}
fn executable(project: &std::path::Path) -> PathBuf { project.join("apps/livecaption/build/windows/x64/runner/Release/livecaption.exe") }

#[test]
fn exe_using_another_data_directory_links_existing_project_without_copying_models() {
    let root = directory("different-data"); let (project, paths) = installation(&root);
    let app_data = root.join("appdata"); fs::create_dir_all(&app_data).unwrap();
    let mut settings = Settings::default();
    assert!(!offline::status(&settings, &app_data).ready);
    assert_eq!(offline::try_auto_link(&mut settings, &app_data, &executable(&project)).unwrap(), Some(project));
    assert!(offline::status(&settings, &app_data).ready);
    assert_eq!(PathBuf::from(&settings.offline_models_path), paths.models);
    assert!(!app_data.join("translation-models").exists());
    assert!(Settings::load(&app_data).unwrap().offline_python_path.ends_with("python.exe"));
}

#[test]
fn linking_backs_up_and_preserves_preferences_history_and_source_files() {
    let root = directory("preserve"); let (project, paths) = installation(&root);
    let app_data = root.join("appdata"); fs::create_dir_all(&app_data).unwrap();
    let mut settings = Settings::default(); settings.auto_hardware = false; settings.cpu_threads = 7;
    settings.light_theme = true; settings.source_language = "ja".into(); settings.device_name = "existing device".into();
    settings.save(&app_data).unwrap(); let original = fs::read(app_data.join("settings.json")).unwrap();
    fs::write(app_data.join("history.db"), b"unchanged history").unwrap();
    let source_settings = project.join("runtime-data/settings.json"); fs::write(&source_settings, b"source file remains unchanged").unwrap();
    paths.save_link(&mut settings, &app_data).unwrap();
    let backup = fs::read_dir(&app_data).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with("settings.before-offline-link-")).unwrap();
    assert_eq!(fs::read(backup.path()).unwrap(), original);
    assert_eq!(fs::read(app_data.join("history.db")).unwrap(), b"unchanged history");
    assert_eq!(fs::read(source_settings).unwrap(), b"source file remains unchanged");
    assert_eq!(settings.cpu_threads, 7); assert_eq!(settings.source_language, "ja");
    assert!(settings.light_theme); assert!(!settings.auto_hardware); assert_eq!(settings.device_name, "existing device");
}

#[test]
fn complete_custom_environment_is_not_overwritten_by_discovery() {
    let root = directory("custom"); let (project, paths) = installation(&root);
    let app_data = root.join("appdata"); fs::create_dir_all(&app_data).unwrap();
    let mut settings = Settings::default(); paths.save_link(&mut settings, &app_data).unwrap();
    let before = fs::read(app_data.join("settings.json")).unwrap();
    assert!(offline::try_auto_link(&mut settings, &app_data, &executable(&project)).unwrap().is_none());
    assert_eq!(fs::read(app_data.join("settings.json")).unwrap(), before);
    assert_eq!(fs::read_dir(&app_data).unwrap().count(), 1);
}

#[test]
fn empty_model_folder_is_not_treated_as_installed() {
    let root = directory("missing"); let (project, paths) = installation(&root);
    fs::rename(paths.models.join("en_zh"), root.join("unused-fixture")).unwrap();
    assert!(!paths.status().ready); assert_eq!(paths.status().missing, vec!["翻譯語言模型套件"]);
    let app_data = root.join("appdata"); fs::create_dir_all(&app_data).unwrap(); let mut settings = Settings::default();
    assert!(offline::try_auto_link(&mut settings, &app_data, &executable(&project)).unwrap().is_none());
    assert!(!app_data.join("settings.json").exists());
}

#[test]
fn selected_runtime_data_and_stale_absolute_paths_find_local_installation() {
    let root = directory("portable"); let (project, paths) = installation(&root);
    fs::write(project.join("runtime-data/settings.json"), serde_json::to_vec(&json!({
        "offlinePythonPath":"Z:/old-computer/python.exe", "offlineBridgePath":"Z:/old-computer/bridge.py", "offlineModelsPath":"Z:/old-computer/models"
    })).unwrap()).unwrap();
    let found = offline::find_existing(&project.join("runtime-data")).unwrap(); assert_eq!(found.models, paths.models);
    assert_eq!(found.python, paths.python); assert_eq!(found.bridge, paths.bridge);
}

/// 真正核心命令只連結三欄，缺少環境時在任何擷取前回報可操作的提示。
#[test]
fn backend_links_selected_folder_and_preflights_missing_environment() {
    let root = directory("commands"); let (project, _) = installation(&root);
    let app_data = root.join("appdata"); fs::create_dir_all(&app_data).unwrap();
    let call = |value: Value| serde_json::from_str::<Value>(&dispatch(&value.to_string())).unwrap();
    assert_eq!(call(json!({"op":"init","root":app_data}))["data"]["offlineTranslation"]["ready"], false);
    let start = call(json!({"op":"start"})); assert_eq!(start["ok"], false);
    assert!(start["error"].as_str().unwrap().contains("連結既有"));
    let linked = call(json!({"op":"linkOffline","folder":project})); assert_eq!(linked["ok"], true);
    assert_eq!(linked["data"]["offlineTranslation"]["ready"], true);
    assert_eq!(linked["data"]["live"]["running"], false); assert_eq!(linked["data"]["downloadBusy"], false);
}
