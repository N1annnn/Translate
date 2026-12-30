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
    /// 明確同意官方自訂授權後才下載直譯權重；來源固定 revision 並核對官方 LFS 雜湊。
    pub fn direct_translation(&self,backend:&str,license_accepted:bool,progress:&dyn Fn(String))->Result<(PathBuf,PathBuf),String>{
        if !license_accepted{return Err("請先確認 HY-MT 模型授權與使用地區".into());}
        if !cfg!(all(target_os="windows",target_arch="x86_64")){return Err("此直譯引擎安裝選項只提供 Windows x64".into());}
        let server=self.direct_runtime(backend,progress)?;
        let directory=self.directory.join("hy-mt1.5-1.8b");fs::create_dir_all(&directory).map_err(|e|e.to_string())?;
        let url=format!("https://huggingface.co/tencent/HY-MT1.5-1.8B-GGUF/resolve/{}/{}",crate::direct::MODEL_REVISION,crate::direct::MODEL_NAME);
        let model=directory.join(crate::direct::MODEL_NAME);self.checked(&url,&model,crate::direct::MODEL_SHA256,progress)?;
        let license_url=format!("https://huggingface.co/tencent/HY-MT1.5-1.8B-GGUF/resolve/{}/License.txt",crate::direct::MODEL_REVISION);
        let license_path=directory.join("License.txt");
        if !license_path.is_file(){
            let mut response=self.client.get(&license_url).send().and_then(|r|r.error_for_status()).map_err(|e|e.without_url().to_string())?;
            let mut bytes=Vec::new();response.by_ref().take(100_001).read_to_end(&mut bytes).map_err(|_|"模型授權文件下載失敗")?;
            if bytes.len()>100_000 || !bytes.starts_with(b"TENCENT HY COMMUNITY LICENSE"){return Err("模型授權文件格式無效".into());}
            fs::write(&license_path,bytes).map_err(|e|e.to_string())?;
        }
        fs::write(directory.join("source.json"),serde_json::to_vec_pretty(&serde_json::json!({"repository":"tencent/HY-MT1.5-1.8B-GGUF","revision":crate::direct::MODEL_REVISION,"url":url,"sha256":crate::direct::MODEL_SHA256,"license":"Tencent HY Community License","licenseUrl":license_url,"licenseLocalSha256":Self::hash(&license_path)?,"territoryAcknowledgedByUser":true})).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
        Ok((server,model))
    }
    /// CPU 與 CUDA 都來自固定官方 llama.cpp；CUDA 安裝同時準備 CPU 備援，但不更新驅動。
    fn direct_runtime(&self,backend:&str,progress:&dyn Fn(String))->Result<PathBuf,String>{
        let assets:Vec<(&str,&str)>=match backend{
            "cpu"=>vec![("llama-b13810-bin-win-cpu-x64.zip","569042e4175c4c478a426aed1d6493c658fe41ae4217b60791125d998faa8e88")],
            "cuda"=>{self.direct_runtime("cpu",progress)?;vec![("llama-b13810-bin-win-cuda-12.4-x64.zip","a86ca76b4547d140fbd43d5410149126d15260302edc144d4f76548700269f32"),("cudart-llama-bin-win-cuda-12.4-x64.zip","8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6")]},
            _=>return Err("不支援的直譯引擎".into())};
        let target=self.directory.join(format!("translation-runtime-{}-{backend}",crate::direct::RUNTIME_VERSION));fs::create_dir_all(&target).map_err(|e|e.to_string())?;
        let mut server=None;let mut sources=Vec::new();
        for (asset,hash) in assets{
            let url=format!("https://github.com/ggml-org/llama.cpp/releases/download/{}/{asset}",crate::direct::RUNTIME_VERSION);
            let archive=self.directory.join(asset);self.checked(&url,&archive,hash,progress)?;
            let mut zip=zip::ZipArchive::new(File::open(archive).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
            for n in 0..zip.len(){let mut entry=zip.by_index(n).map_err(|e|e.to_string())?;let relative=entry.enclosed_name().ok_or("直譯引擎 ZIP 路徑越界")?.to_path_buf();let output=target.join(&relative);
                if entry.is_dir(){fs::create_dir_all(&output).map_err(|e|e.to_string())?;continue;}
                fs::create_dir_all(output.parent().ok_or("直譯引擎路徑無效")?).map_err(|e|e.to_string())?;
                std::io::copy(&mut entry,&mut File::create(&output).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
                if relative.file_name().is_some_and(|n|n=="llama-server.exe"){server=Some(output);}
            }sources.push(serde_json::json!({"asset":asset,"url":url,"sha256":hash}));
        }
        let license_url=format!("https://raw.githubusercontent.com/ggml-org/llama.cpp/{}/LICENSE",crate::direct::RUNTIME_VERSION);
        if !target.join("LICENSE").is_file(){let bytes=self.client.get(&license_url).send().and_then(|r|r.error_for_status()).and_then(|r|r.bytes()).map_err(|e|e.without_url().to_string())?;if bytes.len()>100_000{return Err("引擎授權文件過大".into());}fs::write(target.join("LICENSE"),bytes).map_err(|e|e.to_string())?;}
        fs::write(target.join("source.json"),serde_json::to_vec_pretty(&serde_json::json!({"version":crate::direct::RUNTIME_VERSION,"backend":backend,"license":"MIT","licenseUrl":license_url,"sources":sources})).map_err(|e|e.to_string())?).map_err(|e|e.to_string())?;
        server.ok_or_else(||"官方直譯引擎缺少 llama-server.exe".into())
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
