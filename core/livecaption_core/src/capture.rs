use serde::Serialize;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

/// 真實播放端點，不以麥克風收錄系統音訊。
#[derive(Clone, Serialize)]
pub struct AudioDevice { pub id: String, pub name: String }

#[cfg(target_os="windows")]
mod windows {
    use super::*;
    use std::{collections::VecDeque, thread, time::{Duration, Instant}};
    use wasapi::{DeviceEnumerator, Direction, WaveFormat, SampleType, StreamMode};
    #[link(name="ole32")]
    extern "system" { fn CoUninitialize(); }
    /// COM 與音訊物件在同一個執行緒初始化、釋放。
    struct Com;
    impl Com { fn new() -> Result<Self,String> { wasapi::initialize_mta().ok().map_err(|e| e.to_string())?; Ok(Self) } }
    impl Drop for Com { fn drop(&mut self) { unsafe { CoUninitialize(); } } }

    /// 列出實際啟用的播放裝置。
    pub fn devices() -> Result<Vec<AudioDevice>,String> {
        let _com=Com::new()?; let enumerator=DeviceEnumerator::new().map_err(|e| e.to_string())?;
        let mut result=vec![AudioDevice{id:"default".into(),name:"跟隨系統預設輸出".into()}];
        for entry in &enumerator.get_device_collection(Direction::Render).map_err(|e| e.to_string())? {
            let device=entry.map_err(|e| e.to_string())?;
            result.push(AudioDevice{id:device.get_id().map_err(|e| e.to_string())?,name:device.get_friendlyname().map_err(|e| e.to_string())?});
        }
        Ok(result)
    }
    /// WASAPI shared loopback 由 Windows 轉成 16kHz 單聲道，不改變系統播放音量。
    pub fn run(id: &str, active: Arc<AtomicBool>, mut samples: impl FnMut(Vec<f32>), mut status: impl FnMut(String)) -> Result<(),String> {
        let _com=Com::new()?;
        while active.load(Ordering::Relaxed) {
            let result=(|| {
                let enumerator=DeviceEnumerator::new().map_err(|e| e.to_string())?;
                let device=if id=="default" {enumerator.get_default_device(Direction::Render)} else {enumerator.get_device(id)}.map_err(|e| e.to_string())?;
                let opened=device.get_id().map_err(|e| e.to_string())?;
                let mut client=device.get_iaudioclient().map_err(|e| e.to_string())?;
                let format=WaveFormat::new(32,32,SampleType::Float,16000,1,None);
                client.initialize_client(&format,Direction::Capture,StreamMode::PollingShared{autoconvert:true,buffer_duration_hns:1_000_000},None).map_err(|e| e.to_string())?;
                let reader=client.get_audiocaptureclient().map_err(|e| e.to_string())?;
                let mut queue=VecDeque::with_capacity(6400); client.start_stream().map_err(|e| e.to_string())?;
                status("音訊擷取中 · WASAPI · 16kHz 單聲道".into());
                let mut checked=Instant::now(); let mut last_data=Instant::now();
                while active.load(Ordering::Relaxed) {
                    reader.read_from_device_to_deque(&mut queue).map_err(|e| e.to_string())?;
                    if !queue.is_empty() {
                        if queue.len()>16000*4*2 { return Err("裝置音訊佇列超過兩秒，重新開啟端點".into()); }
                        let bytes=queue.drain(..).collect::<Vec<_>>();
                        let pcm=bytes.chunks_exact(4).map(|b| {let v=f32::from_le_bytes(b.try_into().unwrap()); if v.is_finite() {v.clamp(-1.0,1.0)} else {0.0}}).collect();
                        samples(pcm); last_data=Instant::now();
                    } else if last_data.elapsed()>Duration::from_millis(40) {samples(vec![0.0;160]);}
                    if id=="default" && checked.elapsed()>Duration::from_secs(1) {
                        let current=enumerator.get_default_device(Direction::Render).and_then(|d| d.get_id()).map_err(|e| e.to_string())?;
                        if current!=opened {status("預設輸出已切換，正在恢復".into()); break;}
                        checked=Instant::now();
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                let _=client.stop_stream(); Ok::<(),String>(())
            })();
            if let Err(error)=result {status(format!("音訊端點暫不可用，正在恢復：{error}"));}
            if active.load(Ordering::Relaxed) {thread::sleep(Duration::from_millis(500));}
        }
        Ok(())
    }
}

#[cfg(target_os="windows")]
pub use windows::{devices,run};

/// 非 Windows 平台不顯示不存在的 WASAPI 裝置。
#[cfg(not(target_os="windows"))]
pub fn devices() -> Result<Vec<AudioDevice>,String> { Ok(Vec::new()) }
/// iOS 必須經公開原生音訊介面接入，不能假裝有跨 App loopback。
#[cfg(not(target_os="windows"))]
pub fn run(_id:&str,_active:Arc<AtomicBool>,_samples:impl FnMut(Vec<f32>),_status:impl FnMut(String)) -> Result<(),String> {Err("此平台尚未接入原生音訊擷取，請使用字幕接收模式".into())}
