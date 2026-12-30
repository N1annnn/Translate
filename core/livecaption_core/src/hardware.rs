use crate::{config::Settings, models::RUNTIME_VERSION};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CONTROLLED_SETTINGS: &[&str] = &["speechBackend", "translationDevice", "localServerPath", "localModelPath", "cpuThreads", "segmentSeconds", "silenceSeconds", "overlapSeconds", "queueLimit"];

/// 硬體能力快照不是速度測量；Windows 以系統 API 與 NVIDIA 驅動查詢。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareInfo {
    pub platform: String,
    pub cpu_name: String,
    pub logical_cpus: usize,
    pub memory_bytes: u64,
    pub cuda_driver_version: Option<i32>,
    pub cuda_devices: Vec<CudaDevice>,
    pub notes: Vec<String>,
}

/// 僅回報驅動實際列舉的 CUDA 裝置，不由顯示卡名稱猜測支援性。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CudaDevice {
    pub name: String,
    pub memory_bytes: u64,
    pub compute_major: i32,
    pub compute_minor: i32,
}

/// 低延遲起始設定；不代表已完成該硬體或語言的效能驗收。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    pub backend: String,
    pub model: String,
    pub translation_device: String,
    pub cpu_threads: usize,
    pub segment_seconds: f64,
    pub silence_seconds: f64,
    pub overlap_seconds: f64,
    pub queue_limit: usize,
}

/// 區分建議、已安裝後實際套用及缺少檔案，避免把驅動偵測當成 GPU 推論成功。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwarePlan {
    pub recommended: Profile,
    pub applied: Profile,
    pub runtime_ready: bool,
    pub model_ready: bool,
    pub recommended_installed: bool,
    pub message: String,
}

impl HardwareInfo {
    /// 此查詢不錄音、不下載、不安裝驅動，也不依賴 CUDA Toolkit 或 nvidia-smi。
    pub fn detect() -> Self {
        let mut info = Self {
            platform: std::env::consts::OS.into(), cpu_name: "未取得 CPU 名稱".into(),
            logical_cpus: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
            memory_bytes: 0, cuda_driver_version: None, cuda_devices: Vec::new(), notes: Vec::new(),
        };
        #[cfg(windows)] windows::detect(&mut info);
        #[cfg(not(windows))] info.notes.push("此平台尚未提供自動 CUDA 引擎；使用 CPU 建議".into());
        info
    }

    /// 固定官方 CUDA 12.4 引擎採保守條件，舊驅動或低顯存保留 CPU。
    pub fn recommended(&self) -> Profile {
        let cuda = self.platform == "windows" && self.cuda_driver_version.unwrap_or(0) >= 12040
            && self.cuda_devices.iter().any(|d| d.compute_major >= 5 && d.memory_bytes >= 2 * 1024 * 1024 * 1024);
        profile(if cuda { "cuda" } else { "cpu" }, self.logical_cpus, self.memory_bytes)
    }
}

/// CPU 留部分核心給音訊與畫面；GPU 以較短分段開始，仍需使用者實測品質。
fn profile(backend: &str, logical: usize, memory: u64) -> Profile {
    let cuda = backend == "cuda";
    let thread_cap = if memory > 0 && memory < 6 * 1024 * 1024 * 1024 { 2 } else { 4 };
    Profile {
        backend: backend.into(), model: if cuda { "base" } else { "tiny" }.into(),
        translation_device: if cuda { "auto" } else { "cpu" }.into(),
        cpu_threads: if cuda { 2 } else { (logical / 2).clamp(1, thread_cap) },
        segment_seconds: if cuda { 1.0 } else { 1.5 }, silence_seconds: if cuda { 0.25 } else { 0.35 },
        overlap_seconds: if cuda { 0.15 } else { 0.2 }, queue_limit: 2,
    }
}

/// 只在官方快取目錄內尋找引擎，限制深度／筆數並且不追蹤目錄連結。
fn find_server(directory: &Path, depth: usize, budget: &mut usize) -> Option<PathBuf> {
    if depth == 0 { return None; }
    for entry in std::fs::read_dir(directory).ok()?.flatten() {
        if *budget == 0 { return None; } *budget -= 1;
        let Ok(kind) = entry.file_type() else { continue; };
        if kind.is_symlink() { continue; }
        if kind.is_file() && entry.file_name() == "whisper-server.exe" { return Some(entry.path()); }
        if kind.is_dir() { if let Some(path) = find_server(&entry.path(), depth - 1, budget) { return Some(path); } }
    }
    None
}

/// 已知後端相符的自訂檔案亦可沿用；換電腦後優先重新解讀資料目錄快取。
fn server_path(settings: &Settings, root: &Path, backend: &str) -> Option<PathBuf> {
    let suffix = if backend == "cuda" { "-cuda" } else { "" };
    let cached = root.join("models").join(format!("runtime-{RUNTIME_VERSION}{suffix}"));
    find_server(&cached, 5, &mut 512).or_else(|| {
        let path = Settings::resolve(root, &settings.local_server_path);
        (settings.speech_backend == backend && !settings.local_server_path.is_empty() && path.is_file()).then_some(path)
    })
}

/// 偏好建議的小模型；只有 tiny／base 可作自動備援，避免沿用大型模型拖慢 CPU。
fn model_path(settings: &Settings, root: &Path, preferred: &str) -> Option<PathBuf> {
    for name in [preferred, if preferred == "tiny" { "base" } else { "tiny" }] {
        let filename = format!("ggml-{name}.bin");
        let cached = root.join("models").join(&filename);
        if cached.is_file() { return Some(cached); }
        let custom = Settings::resolve(root, &settings.local_model_path);
        if custom.file_name().is_some_and(|f| f == filename.as_str()) && custom.is_file() { return Some(custom); }
    }
    None
}

/// 資料目錄內保存相對路徑，讓整份資料移至另一台時可以重新選擇引擎。
fn portable(root: &Path, path: Option<PathBuf>) -> String {
    path.map(|p| p.strip_prefix(root).unwrap_or(&p).to_string_lossy().into_owned()).unwrap_or_default()
}

fn apply_profile(settings: &mut Settings, root: &Path, selected: &Profile) {
    let server = server_path(settings, root, &selected.backend);
    let model = model_path(settings, root, &selected.model);
    settings.local_server_path = portable(root, server);
    settings.local_model_path = portable(root, model);
    settings.speech_backend = selected.backend.clone();
    settings.translation_device = selected.translation_device.clone();
    settings.cpu_threads = selected.cpu_threads;
    settings.segment_seconds = selected.segment_seconds;
    settings.silence_seconds = selected.silence_seconds;
    settings.overlap_seconds = selected.overlap_seconds;
    settings.queue_limit = selected.queue_limit;
}

/// 直譯只選已安裝且符合驅動的引擎；不因偵測到顯卡而下載模型或改授權。
fn apply_translation_runtime(settings:&mut Settings,root:&Path,hardware:&HardwareInfo){
    if settings.local_translation_engine!="hy"{return;}
    let cuda=hardware.recommended().backend=="cuda" && hardware.cuda_devices.iter().any(|d|d.memory_bytes>=4*1024*1024*1024);
    let model=Settings::resolve(root,&settings.hy_model_path);let server=Settings::resolve(root,&settings.hy_server_path);
    let mut locations=vec![root.join("models")];
    if let Some(parent)=model.parent().and_then(|p|p.parent()){locations.push(parent.into());}
    if let Some(parent)=server.parent().and_then(|p|p.parent()){locations.push(parent.into());}
    for backend in if cuda {vec!["cuda","cpu"]}else{vec!["cpu"]}{
        for models in &locations{
            let runtime=models.join(format!("translation-runtime-{}-{backend}",crate::direct::RUNTIME_VERSION));
            for path in [runtime.join("llama-server.exe"),runtime.join("bin/llama-server.exe")]{
                if path.is_file(){settings.hy_server_path=portable(root,Some(path));settings.hy_backend=backend.into();settings.translation_device=if backend=="cuda"{"auto"}else{"cpu"}.into();return;}
            }
        }
    }
}

/// 開啟自動模式才改模型與效能；缺少 CUDA 引擎時先套 CPU，下載始終由按鈕觸發。
pub fn apply_automatic(settings: &mut Settings, root: &Path, hardware: &HardwareInfo) -> HardwarePlan {
    let mut recommended = hardware.recommended();
    if settings.speech_realtime && settings.local_translation_engine=="hy" {recommended.segment_seconds=2.4;recommended.silence_seconds=0.24;}
    let recommended_installed = server_path(settings, root, &recommended.backend).is_some()
        && root.join("models").join(format!("ggml-{}.bin", recommended.model)).is_file();
    let mut message = if settings.auto_hardware { "已依硬體套用低延遲起始設定；實際速度尚待測試" } else { "手動模式：保留目前引擎、模型與效能設定" }.to_string();
    if settings.auto_hardware {
        let mut selected = if recommended.backend == "cuda" && server_path(settings, root, "cuda").is_none() {
            message = "偵測到可用 CUDA 驅動，但尚未安裝 CUDA 引擎；目前先選 CPU，請按安裝自動建議".into();
            profile("cpu", hardware.logical_cpus, hardware.memory_bytes)
        } else { recommended.clone() };
        if settings.speech_realtime && settings.local_translation_engine=="hy" {selected.segment_seconds=2.4;selected.silence_seconds=0.24;}
        apply_profile(settings, root, &selected);
        apply_translation_runtime(settings,root,hardware);
    }
    let runtime_ready = !settings.local_server_path.is_empty() && Settings::resolve(root, &settings.local_server_path).is_file();
    let model_ready = !settings.local_model_path.is_empty() && Settings::resolve(root, &settings.local_model_path).is_file();
    if !runtime_ready || !model_ready { message.push_str("；辨識檔案未齊全，請按安裝自動建議（不會自動下載）"); }
    let applied = Profile {
        backend: settings.speech_backend.clone(), model: Path::new(&settings.local_model_path).file_stem().and_then(|n| n.to_str()).unwrap_or("未安裝").trim_start_matches("ggml-").into(),
        translation_device: settings.translation_device.clone(), cpu_threads: settings.inference_threads(),
        segment_seconds: settings.segment_seconds, silence_seconds: settings.silence_seconds,
        overlap_seconds: settings.overlap_seconds, queue_limit: settings.queue_limit,
    };
    HardwarePlan { recommended, applied, runtime_ready, model_ready, recommended_installed, message }
}

/// CUDA 啟動失敗只改當次工作階段；CPU 備援檔案缺少時回報，不暗中下載。
pub fn cpu_fallback(settings: &Settings, root: &Path) -> Option<Settings> {
    let mut fallback = settings.clone();
    apply_profile(&mut fallback, root, &profile("cpu", std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2), 0));
    (!fallback.local_server_path.is_empty() && !fallback.local_model_path.is_empty()).then_some(fallback)
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::{ffi::CStr, mem::{size_of, size_of_val, zeroed}, ptr::null_mut};
    use windows_sys::Win32::{Foundation::{FreeLibrary, HMODULE}, System::{
        LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32},
        Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
    }};

    fn wide(value: &str) -> Vec<u16> { value.encode_utf16().chain(Some(0)).collect() }
    struct Driver(HMODULE);
    impl Drop for Driver { fn drop(&mut self) { unsafe { FreeLibrary(self.0); } } }

    /// 符號只由 System32 的 NVIDIA 驅動載入，不從工作目錄搜尋 DLL。
    unsafe fn symbol<T: Copy>(driver: &Driver, name: &[u8]) -> Result<T, String> {
        let address = GetProcAddress(driver.0, name.as_ptr()).ok_or("CUDA 驅動缺少必要查詢介面")?;
        Ok(std::mem::transmute_copy(&address))
    }

    pub(super) fn detect(info: &mut HardwareInfo) {
        unsafe {
            let mut memory: MEMORYSTATUSEX = zeroed(); memory.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut memory) != 0 { info.memory_bytes = memory.ullTotalPhys; }
            let mut name = [0u16; 256]; let mut size = size_of_val(&name) as u32;
            if RegGetValueW(HKEY_LOCAL_MACHINE, wide("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0").as_ptr(), wide("ProcessorNameString").as_ptr(), RRF_RT_REG_SZ, null_mut(), name.as_mut_ptr().cast(), &mut size) == 0 {
                info.cpu_name = String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(name.len())]).trim().into();
            }
            let module = LoadLibraryExW(wide("nvcuda.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if module.is_null() { info.notes.push("未找到 NVIDIA CUDA 驅動，使用 CPU".into()); return; }
            if let Err(error) = query_cuda(&Driver(module), info) { info.notes.push(error); }
        }
    }

    /// 僅初始化驅動並列舉能力，不建立推論 context 或讀取音訊。
    unsafe fn query_cuda(driver: &Driver, info: &mut HardwareInfo) -> Result<(), String> {
        let init: unsafe extern "system" fn(u32) -> i32 = symbol(driver, b"cuInit\0")?;
        let version: unsafe extern "system" fn(*mut i32) -> i32 = symbol(driver, b"cuDriverGetVersion\0")?;
        let count: unsafe extern "system" fn(*mut i32) -> i32 = symbol(driver, b"cuDeviceGetCount\0")?;
        let get: unsafe extern "system" fn(*mut i32, i32) -> i32 = symbol(driver, b"cuDeviceGet\0")?;
        let name: unsafe extern "system" fn(*mut i8, i32, i32) -> i32 = symbol(driver, b"cuDeviceGetName\0")?;
        let memory: unsafe extern "system" fn(*mut usize, i32) -> i32 = symbol(driver, b"cuDeviceTotalMem_v2\0")?;
        let capability: unsafe extern "system" fn(*mut i32, *mut i32, i32) -> i32 = symbol(driver, b"cuDeviceComputeCapability\0")?;
        let mut driver_version = 0;
        if version(&mut driver_version) == 0 { info.cuda_driver_version = Some(driver_version); }
        let status = init(0);
        if status != 0 { return Err(format!("CUDA 驅動初始化失敗（代碼 {status}），使用 CPU")); }
        let mut devices = 0;
        if count(&mut devices) != 0 { return Err("CUDA 裝置查詢失敗，使用 CPU".into()); }
        for ordinal in 0..devices.clamp(0, 16) {
            let (mut device, mut major, mut minor, mut bytes) = (0, 0, 0, 0usize);
            let mut label = [0i8; 256];
            if get(&mut device, ordinal) != 0 || name(label.as_mut_ptr(), 255, device) != 0
                || memory(&mut bytes, device) != 0 || capability(&mut major, &mut minor, device) != 0 { continue; }
            info.cuda_devices.push(CudaDevice { name: CStr::from_ptr(label.as_ptr()).to_string_lossy().into(), memory_bytes: bytes as u64, compute_major: major, compute_minor: minor });
        }
        if info.cuda_devices.is_empty() { info.notes.push("NVIDIA 驅動沒有回報可用 CUDA 裝置，使用 CPU".into()); }
        else if driver_version < 12040 { info.notes.push("CUDA 驅動版本低於自動模式的 12.4 保守門檻，使用 CPU；不會自動更新驅動".into()); }
        Ok(())
    }
}
