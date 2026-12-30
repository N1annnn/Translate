use crate::config::Settings;
use serde::Serialize;
use std::{fs, path::{Path, PathBuf}};

pub const SETTING_KEYS: &[&str] = &["offlinePythonPath", "offlineBridgePath", "offlineModelsPath", "localTranslationEngine", "hyServerPath", "hyModelPath", "hyBackend", "hyLicenseAccepted", "speechRealtime", "sourceLanguage", "translationProvider"];

/// 只檢查本機檔案是否齊全；真正套件相容性與模型載入留給翻譯 Provider 驗證。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub ready: bool,
    pub missing: Vec<String>,
    pub package_count: usize,
    pub message: String,
}

/// 三個連結一併驗證及保存，不匯入來源的字幕、憑證或其他使用者偏好。
#[derive(Clone, Debug)]
pub struct Paths { pub python: PathBuf, pub bridge: PathBuf, pub models: PathBuf }

impl Paths {
    fn from_settings(settings: &Settings, root: &Path) -> Self {
        Self { python: Settings::resolve(root, &settings.offline_python_path),
            bridge: Settings::resolve(root, &settings.offline_bridge_path), models: Settings::resolve(root, &settings.offline_models_path) }
    }

    /// 目錄存在不等於模型已安裝；檢查 Argos 套件的 metadata 與 model.bin。
    pub fn status(&self) -> Status {
        let package_count = fs::read_dir(&self.models).ok().into_iter().flatten().take(128).flatten()
            .filter(|entry| entry.path().join("metadata.json").is_file() && entry.path().join("model/model.bin").is_file()).count();
        let mut missing = Vec::new();
        if !self.python.is_file() { missing.push("Python 執行檔".into()); }
        if !self.bridge.is_file() { missing.push("翻譯橋接程式".into()); }
        if !self.models.is_dir() || package_count == 0 { missing.push("翻譯語言模型套件".into()); }
        let ready = missing.is_empty();
        let message = if ready { format!("已連結離線翻譯檔案（{package_count} 個套件）；開始時才載入模型") }
            else { format!("未連結完整離線環境：缺少{}。已安裝者請按「連結既有離線翻譯環境」選擇專案或 runtime-data 資料夾。", missing.join("、")) };
        Status { ready, missing, package_count, message }
    }

    /// 先備份原設定，再只更新三個翻譯路徑；不開始音訊、推論或下載。
    pub fn save_link(&self, settings: &mut Settings, root: &Path) -> Result<(), String> {
        let status = self.status(); if !status.ready { return Err(status.message); }
        let mut updated = settings.clone();
        updated.offline_python_path = self.python.to_string_lossy().into();
        updated.offline_bridge_path = self.bridge.to_string_lossy().into();
        updated.offline_models_path = self.models.to_string_lossy().into();
        updated.validate()?;
        let previous = root.join("settings.json");
        if previous.is_file() {
            let backup = root.join(format!("settings.before-offline-link-{}.json", chrono::Utc::now().timestamp_micros()));
            fs::copy(&previous, backup).map_err(|_| "原設定無法備份，尚未變更翻譯連結")?;
        }
        updated.save(root)?; *settings = updated; Ok(())
    }
}

/// 所有平台共用的路徑檢查；不執行 Python，也不讀取字幕資料庫。
pub fn status(settings: &Settings, root: &Path) -> Status { if settings.local_translation_engine=="hy" {crate::direct::status(settings,root)}else{Paths::from_settings(settings, root).status()} }

/// 連結直譯檔案只改本機路徑；授權須由此使用者事先明確確認。
pub fn link_existing(settings:&mut Settings,root:&Path,folder:&Path)->Result<(),String>{
    if settings.local_translation_engine!="hy" {return find_existing(folder)?.save_link(settings,root);}
    if !folder.is_absolute() || !folder.is_dir(){return Err("請選擇已安裝模型的完整資料夾路徑".into());}
    let (server,model,backend)=crate::direct::find_existing(folder).ok_or("所選資料夾沒有完整 HY-MT 模型與 llama.cpp 引擎")?;
    let mut updated=settings.clone();updated.hy_server_path=server.to_string_lossy().into();updated.hy_model_path=model.to_string_lossy().into();updated.hy_backend=backend;
    let status=crate::direct::status(&updated,root);if !status.ready{return Err(status.message);}
    let previous=root.join("settings.json");if previous.is_file(){fs::copy(previous,root.join(format!("settings.before-direct-link-{}.json",chrono::Utc::now().timestamp_micros()))).map_err(|_|"無法備份原設定，尚未變更連結")?;}
    updated.save(root)?;*settings=updated;Ok(())
}

fn from_data_directory(root: &Path) -> Option<Paths> {
    let file = root.join("settings.json");
    if fs::metadata(&file).ok()?.len() > 131_072 { return None; }
    let text = fs::read_to_string(file).ok()?;
    let data: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let value = |key: &str| data[key].as_str().filter(|v| !v.is_empty()).map(|v| Settings::resolve(root, v));
    let paths = Paths { python: value("offlinePythonPath")?, bridge: value("offlineBridgePath")?, models: value("offlineModelsPath")? };
    paths.status().ready.then_some(paths)
}

fn project_paths(project: &Path, data: &Path) -> Option<Paths> {
    let paths = Paths { python: project.join(".tools/offline-python/Scripts/python.exe"),
        bridge: project.join("providers/local/argos_bridge.py"), models: data.join("translation-models") };
    paths.status().ready.then_some(paths)
}

/// 使用者可選專案或資料目錄；僅嘗試固定結構，不掃描整顆磁碟。
pub fn find_existing(folder: &Path) -> Result<Paths, String> {
    if !folder.is_absolute() || !folder.is_dir() { return Err("請選擇既有專案或 runtime-data 的完整資料夾路徑".into()); }
    for candidate in folder.ancestors().take(3) {
        if let Some(paths) = from_data_directory(candidate).or_else(|| from_data_directory(&candidate.join("runtime-data"))) { return Ok(paths); }
        if let Some(paths) = project_paths(candidate, &candidate.join("runtime-data")).or_else(|| project_paths(candidate, folder)) { return Ok(paths); }
    }
    Err("所選位置沒有完整 Python、argos_bridge.py 與 Argos 語言模型；請選擇執行過 setup-offline.ps1 的專案或 runtime-data 資料夾".into())
}

/// EXE 在專案內時可自動連結；獨立搬到其他資料夾的測試包由使用者選擇原專案。
pub fn try_auto_link(settings: &mut Settings, root: &Path, executable: &Path) -> Result<Option<PathBuf>, String> {
    if status(settings, root).ready { return Ok(None); }
    let locations = root.ancestors().take(3).chain(executable.parent().into_iter().flat_map(|p| p.ancestors().take(8)));
    for project in locations {
        if settings.local_translation_engine=="hy" {
            if settings.hy_license_accepted && crate::direct::find_existing(project).is_some(){link_existing(settings,root,project)?;return Ok(Some(project.into()));}
            continue;
        }
        // 只有明確的 LiveCaption 專案結構才自動讀取其資料目錄。
        if !project.join("providers/local/argos_bridge.py").is_file() || !project.join(".tools/offline-python/Scripts/python.exe").is_file() { continue; }
        if let Ok(paths) = find_existing(project) { paths.save_link(settings, root)?; return Ok(Some(project.to_path_buf())); }
    }
    Ok(None)
}
