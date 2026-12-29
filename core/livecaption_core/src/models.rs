use reqwest::blocking::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs::{self, File}, io::{Read, Write}, path::{Path, PathBuf}, time::Duration};

pub const RUNTIME_VERSION: &str = "v1.9.2";
pub const MODEL_NAMES: &[&str] = &["tiny", "base", "small", "medium", "large-v3"];

/// 固定官方 Windows x64 資產；CUDA 選項僅由明確的安裝操作下載。
pub fn runtime_asset(backend:&str)->Result<&'static str,String>{
    match backend {"cpu"=>Ok("whisper-bin-x64.zip"),"cuda"=>Ok("whisper-cublas-12.4.0-bin-x64.zip"),_=>Err("不支援的辨識運算後端".into())}
}

/// 官方下載器，使用系統憑證驗證與上游 SHA-256，不執行安裝指令碼。
pub struct ModelManager { client: Client, directory: PathBuf }
impl ModelManager {
    /// 每個下載工作持有獨立客戶端，串流落地以限制記憶體。
    pub fn new(directory: &Path) -> Result<Self, String> {
        fs::create_dir_all(directory).map_err(|e| e.to_string())?;
        let client = Client::builder().user_agent("LiveCaptionAI/0.1.0").timeout(Duration::from_secs(3600)).build().map_err(|e| e.without_url().to_string())?;
        Ok(Self { client, directory: directory.into() })
    }
    /// 取得官方 JSON 中繼資料，HTTP 錯誤不回顯下載網址中的簽名。
    fn metadata(&self, url: &str) -> Result<Value, String> {
        self.client.get(url).send().and_then(|r| r.error_for_status()).and_then(|r| r.json()).map_err(|e| e.without_url().to_string())
    }
    /// 從同一個不可變 Hugging Face revision 下載多語言模型。
    pub fn speech_model(&self, name: &str, progress: &dyn Fn(String)) -> Result<PathBuf, String> {
        if !MODEL_NAMES.contains(&name) { return Err("不支援的辨識模型".into()); }
        let metadata = self.metadata("https://huggingface.co/api/models/ggerganov/whisper.cpp?blobs=true")?;
        let filename = format!("ggml-{name}.bin");
        let revision = metadata["sha"].as_str().ok_or("模型版本資料不完整")?;
        if revision.len()!=40 || !revision.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("模型版本無效".into()); }
        let entry = metadata["siblings"].as_array().ok_or("模型清單不存在")?.iter().find(|f| f["rfilename"]==filename).ok_or("官方模型不存在")?;
        let hash = entry["lfs"]["sha256"].as_str().ok_or("官方未提供模型 SHA-256")?;
        let path = self.directory.join(&filename);
        self.checked(&format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/{revision}/{filename}"), &path, hash, progress)?;
        Ok(path)
    }
    /// 使用已驗證具備 Windows CPU 引擎的固定官方發布，避免 latest 沒有資產。
    pub fn runtime(&self, progress: &dyn Fn(String)) -> Result<PathBuf, String> {
        self.runtime_for("cpu",progress)
    }
    /// 自動 CUDA 安裝一併準備 CPU／tiny 備援；只能由明確安裝命令呼叫。
    pub fn prepare_speech(&self,backend:&str,model:&str,automatic:bool,progress:&dyn Fn(String))->Result<(PathBuf,PathBuf),String>{
        runtime_asset(backend)?;
        if !MODEL_NAMES.contains(&model){return Err("不支援的辨識模型".into());}
        if automatic && backend=="cuda"{
            progress("先準備 CPU／tiny 備援，再安裝 CUDA／base".into());
            self.runtime_for("cpu",progress)?;self.speech_model("tiny",progress)?;
        }
        Ok((self.runtime_for(backend,progress)?,self.speech_model(model,progress)?))
    }
    /// CUDA 封裝由官方提供，下載、解壓與 SHA-256 驗證都在專案資料目錄完成。
    pub fn runtime_for(&self,backend:&str,progress:&dyn Fn(String))->Result<PathBuf,String>{
        if !cfg!(all(target_os="windows",target_arch="x86_64")) { return Err("此下載選項僅適用 Windows x64；iOS 不執行外部 EXE".into()); }
        let metadata = self.metadata(&format!("https://api.github.com/repos/ggml-org/whisper.cpp/releases/tags/{RUNTIME_VERSION}"))?;
        let name=runtime_asset(backend)?;
        let asset = metadata["assets"].as_array().ok_or("官方發布清單無效")?.iter().find(|a| a["name"]==name).ok_or("官方引擎資產不存在")?;
        let hash = asset["digest"].as_str().and_then(|h| h.strip_prefix("sha256:")).ok_or("官方未提供引擎 SHA-256")?;
        let path = self.directory.join(if backend=="cpu"{"whisper-runtime.zip"}else{"whisper-runtime-cuda.zip"});
        self.checked(asset["browser_download_url"].as_str().ok_or("引擎網址不存在")?, &path, hash, progress)?;
        let target = self.directory.join(if backend=="cpu"{format!("runtime-{RUNTIME_VERSION}")}else{format!("runtime-{RUNTIME_VERSION}-cuda")});
        fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let mut server = None;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(|e| e.to_string())?;
            let relative = entry.enclosed_name().ok_or("官方 ZIP 包含越界路徑")?.to_path_buf();
            let output = target.join(&relative);
            if entry.is_dir() { fs::create_dir_all(&output).map_err(|e| e.to_string())?; continue; }
            fs::create_dir_all(output.parent().ok_or("引擎路徑無效")?).map_err(|e| e.to_string())?;
            let mut file = File::create(&output).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut file).map_err(|e| e.to_string())?;
            if relative.file_name().is_some_and(|n| n=="whisper-server.exe") { server=Some(output); }
        }
        fs::write(target.join("source.json"),serde_json::to_vec_pretty(&serde_json::json!({"version":RUNTIME_VERSION,"asset":name,"sha256":hash,"url":asset["browser_download_url"],"backend":backend})).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
        server.ok_or_else(|| "官方套件沒有 whisper-server.exe".into())
    }
    /// SHA-256 相符才提升 .part；快取亦重新驗證，異常檔案不啟用。
    fn checked(&self, url: &str, path: &Path, expected: &str, progress: &dyn Fn(String)) -> Result<(), String> {
        if expected.len()!=64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) { return Err("官方 SHA-256 無效".into()); }
        if path.exists() && Self::hash(path)?.eq_ignore_ascii_case(expected) { progress("既有檔案 SHA-256 驗證通過".into()); return Ok(()); }
        let temporary=path.with_extension("part");
        let result=(|| {
            let mut response=self.client.get(url).send().and_then(|r| r.error_for_status()).map_err(|e| e.without_url().to_string())?;
            let length=response.content_length();
            if length.is_some_and(|n| n>5_000_000_000) { return Err("下載超過 5GB 上限".into()); }
            let mut file=File::create(&temporary).map_err(|e| e.to_string())?; let mut bytes=0u64; let mut buffer=[0u8;131072];
            let mut last=std::time::Instant::now();
            loop {
                let count=response.read(&mut buffer).map_err(|e| e.to_string())?; if count==0 { break; }
                bytes+=count as u64; if bytes>5_000_000_000 { return Err("下載超過 5GB 上限".into()); }
                file.write_all(&buffer[..count]).map_err(|e| e.to_string())?;
                if last.elapsed().as_millis()>300 { progress(format!("已下載 {:.1} MB",bytes as f64/1_048_576.0)); last=std::time::Instant::now(); }
            }
            file.sync_all().map_err(|e| e.to_string())?; drop(file);
            if length.is_some_and(|n| n!=bytes) { return Err("下載長度不符".into()); }
            if !Self::hash(&temporary)?.eq_ignore_ascii_case(expected) { return Err("SHA-256 與官方資料不符".into()); }
            fs::rename(&temporary,path).map_err(|e| e.to_string())?; progress("下載完成，SHA-256 已驗證".into()); Ok(())
        })();
        if temporary.exists() { let _=fs::remove_file(temporary); }
        result
    }
    /// 以固定大小區塊驗證模型，不整份載入記憶體。
    fn hash(path: &Path) -> Result<String,String> {
        let mut file=File::open(path).map_err(|e| e.to_string())?; let mut hasher=Sha256::new(); let mut buffer=[0u8;131072];
        loop { let n=file.read(&mut buffer).map_err(|e| e.to_string())?; if n==0 { break; } hasher.update(&buffer[..n]); }
        Ok(hasher.finalize().iter().map(|byte|format!("{byte:02x}")).collect())
    }
}
