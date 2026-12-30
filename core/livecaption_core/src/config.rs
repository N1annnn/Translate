use serde::{Deserialize, Serialize};
use std::{fs, path::{Path, PathBuf}};

/// 所有平台共用設定；金鑰由原生憑證服務處理，不放在此格式。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub schema_version: u32,
    pub audio_device_id: String,
    pub source_language: String,
    pub speech_realtime: bool,
    pub translation_provider: String,
    pub local_translation_engine: String,
    pub hy_server_path: String,
    pub hy_model_path: String,
    pub hy_backend: String,
    pub hy_license_accepted: bool,
    pub auto_hardware: bool,
    pub translation_device: String,
    pub speech_backend: String,
    pub local_server_path: String,
    pub local_model_path: String,
    pub offline_python_path: String,
    pub offline_bridge_path: String,
    pub offline_models_path: String,
    pub save_history: bool,
    pub light_theme: bool,
    pub segment_seconds: f64,
    pub silence_seconds: f64,
    pub overlap_seconds: f64,
    pub voice_threshold: f64,
    pub queue_limit: usize,
    pub speech_timeout_seconds: f64,
    pub translation_timeout_seconds: f64,
    pub cpu_threads: usize,
    pub context_characters: usize,
    pub subtitle_seconds: f64,
    pub font_size: f64,
    pub source_font_size: f64,
    pub background_opacity: f64,
    pub bilingual: bool,
    pub overlay_enabled: bool,
    pub overlay_bounds: Vec<f64>,
    pub click_through: bool,
    pub overlay_locked: bool,
    pub font_family: String,
    pub text_color: String,
    pub source_color: String,
    pub subtitle_lines: usize,
    pub dictionary_profile: String,
    pub device_name: String,
}

impl Default for Settings {
    /// 預設採免費本機模式，啟動時不擷取音訊、不開啟雲端。
    fn default() -> Self {
        Self { schema_version: 1, audio_device_id: "default".into(), source_language: "auto".into(), speech_realtime: true,
            translation_provider: "local".into(), local_translation_engine: "argos".into(), hy_server_path: String::new(), hy_model_path: String::new(), hy_backend: "cpu".into(), hy_license_accepted: false,
            auto_hardware: true, translation_device: "auto".into(), speech_backend: "cpu".into(), local_server_path: String::new(), local_model_path: String::new(),
            offline_python_path: String::new(), offline_bridge_path: String::new(), offline_models_path: String::new(),
            save_history: false, light_theme: false, segment_seconds: 1.5, silence_seconds: 0.35, overlap_seconds: 0.2,
            voice_threshold: 0.009, queue_limit: 2, speech_timeout_seconds: 15.0, translation_timeout_seconds: 15.0, cpu_threads: 0, context_characters: 2000, subtitle_seconds: 7.0,
            font_size: 32.0, source_font_size: 20.0, background_opacity: 0.7, bilingual: true, overlay_enabled: true,
            overlay_bounds:Vec::new(), click_through:false, overlay_locked:false, font_family:String::new(),
            text_color:"#FFFFFF".into(),source_color:"#B8C7DF".into(),subtitle_lines:3,
            dictionary_profile: "NMIXX".into(), device_name: "LiveCaption".into() }
    }
}

impl Settings {
    /// 限制佇列、模型輸入及字幕外觀，拒絕不支援的 Provider。
    pub fn validate(&mut self) -> Result<(), String> {
        if [self.segment_seconds, self.silence_seconds, self.overlap_seconds, self.voice_threshold, self.speech_timeout_seconds, self.translation_timeout_seconds, self.subtitle_seconds, self.font_size, self.source_font_size, self.background_opacity].iter().any(|v| !v.is_finite()) {
            return Err("時間、音量及外觀設定必須是有限數值".into());
        }
        self.segment_seconds = self.segment_seconds.clamp(1.0, 20.0);
        self.silence_seconds = self.silence_seconds.clamp(0.2, 2.0);
        self.overlap_seconds = self.overlap_seconds.clamp(0.0, 0.5);
        self.voice_threshold = self.voice_threshold.clamp(0.001, 0.1);
        self.queue_limit = self.queue_limit.clamp(1, 20);
        self.speech_timeout_seconds = self.speech_timeout_seconds.clamp(2.0, 120.0);
        self.translation_timeout_seconds = self.translation_timeout_seconds.clamp(2.0, 120.0);
        self.cpu_threads = self.cpu_threads.min(16);
        self.context_characters = self.context_characters.min(8000);
        self.subtitle_seconds = self.subtitle_seconds.clamp(1.0, 30.0);
        self.font_size = self.font_size.clamp(14.0, 80.0);
        self.source_font_size = self.source_font_size.clamp(10.0, 64.0);
        self.background_opacity = self.background_opacity.clamp(0.0, 1.0);
        self.subtitle_lines=self.subtitle_lines.clamp(1,8);
        if self.overlay_bounds.len()!=4 || self.overlay_bounds.iter().any(|v|!v.is_finite()) {self.overlay_bounds.clear();}
        if !["local", "source"].contains(&self.translation_provider.as_str()) {
            return Err("Flutter / Rust 版本目前只啟用免費本機翻譯或僅辨識模式".into());
        }
        if !["argos", "hy"].contains(&self.local_translation_engine.as_str()) || !["cpu", "cuda"].contains(&self.hy_backend.as_str()) {
            return Err("不支援的離線翻譯模型或引擎".into());
        }
        if !["auto", "cpu", "cuda"].contains(&self.translation_device.as_str()) || !["cpu", "cuda"].contains(&self.speech_backend.as_str()) {
            return Err("不支援的本機運算裝置".into());
        }
        if self.device_name.chars().count() > 80 || self.dictionary_profile.chars().count() > 80 {
            return Err("裝置或設定檔名稱過長".into());
        }
        Ok(())
    }

    /// 自動模式保留部分 CPU 給音訊與畫面，避免兩個本機模型同時占滿所有核心。
    pub fn inference_threads(&self) -> usize {
        if self.cpu_threads > 0 { self.cpu_threads } else { (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2) / 2).clamp(1, 4) }
    }

    /// 損壞設定保留原檔並回報錯誤，避免無聲覆寫使用者內容。
    pub fn load(root: &Path) -> Result<Self, String> {
        let path = root.join("settings.json");
        if !path.exists() { return Ok(Self::default()); }
        let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
        let mut settings: Self = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|_| "設定檔無法讀取，請保留 settings.json 後檢查格式".to_string())?;
        settings.validate()?;
        Ok(settings)
    }

    /// 同磁碟原子替換設定檔；不保存原始音訊。
    pub fn save(&self, root: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        fs::write(root.join("settings.json.tmp"), bytes).map_err(|e| e.to_string())?;
        fs::rename(root.join("settings.json.tmp"), root.join("settings.json")).map_err(|e| e.to_string())
    }

    /// 相對路徑以資料目錄解讀，避免依賴開發者電腦的固定位置。
    pub fn resolve(root: &Path, value: &str) -> PathBuf {
        let path = PathBuf::from(value);
        if path.is_absolute() { path } else { root.join(path) }
    }
}
