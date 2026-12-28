use serde_json::json;
use std::{fs::{self, File, OpenOptions}, io::Write, path::Path, sync::{Arc, Mutex}};

/// 每次明確開始建立獨立、限量的診斷檔；不寫入原文、譯文、音訊、路徑或憑證。
#[derive(Clone)]
pub struct Diagnostics { file: Arc<Mutex<Option<File>>> }

impl Diagnostics {
    /// 診斷寫入失敗不影響擷取；舊檔保留，供另台電腦比對階段與退出碼。
    pub fn new(root: &Path) -> Self {
        let directory = root.join("diagnostics");
        let file = fs::create_dir_all(&directory).ok().and_then(|_| OpenOptions::new().create_new(true).write(true).open(directory.join(format!("session-{}-{}.jsonl", chrono::Utc::now().timestamp_micros(), std::process::id()))).ok());
        Self { file: Arc::new(Mutex::new(file)) }
    }

    /// event、stage 與 code 必須是程式定義的標籤，不能傳入供應商回應全文。
    pub fn event(&self, stage: &str, event: &str, code: Option<i32>, milliseconds: Option<f64>) {
        let mut file = self.file.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(output) = file.as_mut() {
            if output.metadata().map(|m| m.len() > 1_000_000).unwrap_or(true) { return; }
            let value = json!({"at": chrono::Utc::now().to_rfc3339(), "version": env!("CARGO_PKG_VERSION"), "stage":stage, "event":event, "exitCode":code, "milliseconds":milliseconds});
            let _ = writeln!(output, "{value}"); let _ = output.flush();
        }
    }
}
