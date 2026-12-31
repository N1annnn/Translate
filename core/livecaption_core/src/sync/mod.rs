//! 明確啟用的區網字幕與字典同步；Windows 可選擇以 DPAPI 記住已核准裝置。
pub mod dictionary;
mod host;
mod receiver;
pub mod vault;
pub use host::SyncHost;
pub use receiver::SyncReceiver;

use crate::text::Caption;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    sync::{Mutex, MutexGuard},
};
use subtle::ConstantTimeEq;
use tungstenite::protocol::WebSocketConfig;

pub const PROTOCOL_VERSION: u32 = 2;
pub const MAX_CAPTION_MESSAGE: usize = 131_072;
pub const MAX_MESSAGE: usize = dictionary::MAX_DICTIONARY_BYTES + 65_536;
pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}

/// 只允許指定的本機／RFC1918 IPv4，不使用萬用監聽、DNS 或公網端點。
pub fn private_address(value: &str) -> Result<Ipv4Addr, String> {
    let ip: Ipv4Addr = value
        .trim()
        .parse()
        .map_err(|_| "請輸入本機或區網 IPv4 位址")?;
    if !(ip.is_loopback() || ip.is_private()) || ip.is_unspecified() || ip.is_broadcast() {
        return Err("只允許指定的本機或區網 IPv4，不接受公網／萬用位址".into());
    }
    Ok(ip)
}

/// Windows 只讀取介面位址，不建立探測連線或 socket；其他平台仍可手動輸入區網位址。
pub fn local_addresses() -> Vec<String> {
    let mut result = vec!["127.0.0.1".to_string()];
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::{
            NetworkManagement::IpHelper::*,
            Networking::WinSock::{AF_INET, SOCKADDR_IN},
        };
        let flags = GAA_FLAG_SKIP_ANYCAST
            | GAA_FLAG_SKIP_MULTICAST
            | GAA_FLAG_SKIP_DNS_SERVER
            | GAA_FLAG_SKIP_FRIENDLY_NAME;
        let mut size = 0;
        GetAdaptersAddresses(
            AF_INET as u32,
            flags,
            std::ptr::null(),
            std::ptr::null_mut(),
            &mut size,
        );
        for _ in 0..3 {
            if size == 0 || size > 1_048_576 {
                break;
            }
            let count = (size as usize).div_ceil(std::mem::size_of::<IP_ADAPTER_ADDRESSES_LH>());
            let mut buffer = vec![IP_ADAPTER_ADDRESSES_LH::default(); count];
            let status = GetAdaptersAddresses(
                AF_INET as u32,
                flags,
                std::ptr::null(),
                buffer.as_mut_ptr(),
                &mut size,
            );
            if status == 111 {
                continue;
            }
            if status != 0 {
                break;
            }
            let mut adapter = buffer.as_mut_ptr();
            let mut visited = 0;
            while !adapter.is_null() && visited < 256 {
                visited += 1;
                if (*adapter).OperStatus == 1 {
                    let mut address = (*adapter).FirstUnicastAddress;
                    let mut unicast = 0;
                    while !address.is_null() && unicast < 256 {
                        unicast += 1;
                        let socket = (*address).Address;
                        if !socket.lpSockaddr.is_null()
                            && socket.iSockaddrLength as usize >= std::mem::size_of::<SOCKADDR_IN>()
                            && (*socket.lpSockaddr).sa_family == AF_INET
                        {
                            let ipv4 = &*(socket.lpSockaddr as *const SOCKADDR_IN);
                            let ip = Ipv4Addr::from(ipv4.sin_addr.S_un.S_addr.to_ne_bytes());
                            if ip.is_private() {
                                result.push(ip.to_string());
                            }
                        }
                        address = (*address).Next;
                    }
                }
                adapter = (*adapter).Next;
            }
            break;
        }
    }
    result.sort();
    result.dedup();
    result
}
pub(crate) fn random_id(bytes: usize) -> Result<String, String> {
    let mut data = vec![0u8; bytes];
    getrandom::fill(&mut data).map_err(|_| "無法取得系統安全亂數")?;
    Ok(data.iter().map(|b| format!("{b:02x}")).collect())
}
pub(crate) fn digest(value: &str) -> Vec<u8> {
    Sha256::digest(value.as_bytes()).to_vec()
}
pub(crate) fn matches(hash: &[u8], value: &str) -> bool {
    bool::from(hash.ct_eq(&digest(value)))
}
pub(crate) fn ws_config() -> WebSocketConfig {
    WebSocketConfig::default()
        .read_buffer_size(4096)
        .write_buffer_size(0)
        .max_write_buffer_size(MAX_MESSAGE * 2)
        .max_message_size(Some(MAX_MESSAGE))
        .max_frame_size(Some(MAX_MESSAGE))
}
pub(crate) fn transient(error: &tungstenite::Error) -> bool {
    matches!(error,tungstenite::Error::Io(e) if matches!(e.kind(),std::io::ErrorKind::WouldBlock|std::io::ErrorKind::TimedOut))
}

/// TLS 之後的 HTTP 升級最多讀取 8KB，完成標準握手後改由 WebSocket 訊框上限接手。
pub(crate) struct HandshakeLimit<S> {
    pub inner: S,
    remaining: Option<usize>,
}
impl<S> HandshakeLimit<S> {
    pub fn new(inner: S) -> Self {
        Self {
            inner,
            remaining: Some(8192),
        }
    }
    pub fn finished(&mut self) {
        self.remaining = None;
    }
}
impl<S: std::io::Read> std::io::Read for HandshakeLimit<S> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        let size = match self.remaining {
            Some(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "HTTP handshake limit",
                ))
            }
            Some(n) => n.min(buffer.len()),
            None => buffer.len(),
        };
        let count = self.inner.read(&mut buffer[..size])?;
        if let Some(n) = self.remaining.as_mut() {
            *n -= count;
        }
        Ok(count)
    }
}
impl<S: std::io::Write> std::io::Write for HandshakeLimit<S> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.inner.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// 邀請含公開憑證與一次性授權；只由明確操作回傳，不寫設定、快照或日誌。
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Invitation {
    pub version: u32,
    pub address: String,
    pub port: u16,
    pub certificate: String,
    pub ticket: String,
}
impl Invitation {
    pub fn encode(&self) -> Result<String, String> {
        Ok(format!(
            "lc-pair-v2:{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).map_err(|_| "配對邀請編碼失敗")?)
        ))
    }
    pub fn decode(value: &str) -> Result<Self, String> {
        if value.trim().starts_with("lc-pair-v1:") {
            return Err("這是 0.1.5 舊版邀請，請兩端更新至 0.1.6 後重新產生邀請".into());
        }
        if value.len() > 16_384 {
            return Err("配對邀請過長".into());
        }
        let bytes = URL_SAFE_NO_PAD
            .decode(
                value
                    .trim()
                    .strip_prefix("lc-pair-v2:")
                    .ok_or("請貼上來源裝置顯示的完整配對邀請")?,
            )
            .map_err(|_| "配對邀請格式無效")?;
        let result: Self = serde_json::from_slice(&bytes).map_err(|_| "配對邀請格式無效")?;
        result.endpoint()?;
        result.certificate_der()?;
        if result.version != PROTOCOL_VERSION
            || result.ticket.len() != 64
            || !result.ticket.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("配對版本或授權資料無效".into());
        }
        Ok(result)
    }
    pub fn endpoint(&self) -> Result<SocketAddrV4, String> {
        if self.port == 0 {
            return Err("配對連接埠無效".into());
        }
        Ok(SocketAddrV4::new(
            private_address(&self.address)?,
            self.port,
        ))
    }
    pub(crate) fn certificate_der(&self) -> Result<Vec<u8>, String> {
        let bytes = URL_SAFE_NO_PAD
            .decode(&self.certificate)
            .map_err(|_| "配對憑證格式無效")?;
        if bytes.len() < 100 || bytes.len() > 8192 {
            return Err("配對憑證長度無效".into());
        }
        Ok(bytes)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum ClientMessage {
    Pair {
        version: u32,
        ticket: String,
        name: String,
        #[serde(default)]
        remember: bool,
    },
    Resume {
        version: u32,
        id: String,
        token: String,
    },
    Dictionary {
        bundle: dictionary::DictionaryBundle,
    },
    DictionaryAck {
        id: String,
        status: String,
    },
}
#[derive(Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum ServerMessage {
    Pending,
    Paired {
        id: String,
        token: String,
        remembered: bool,
    },
    Ready,
    Denied,
    Caption {
        event_id: u64,
        finalized: bool,
        caption: Caption,
    },
    Dictionary {
        bundle: dictionary::DictionaryBundle,
    },
    DictionaryAck {
        id: String,
        status: String,
    },
}

/// 不信任遠端字幕的長度與數值；接收資料不當成本機控制指令。
pub fn validate_caption(c: &Caption) -> Result<(), String> {
    let finite = [
        c.start_seconds,
        c.end_seconds,
        c.speech_ms,
        c.translation_ms,
        c.end_to_end_ms,
    ]
    .iter()
    .all(|v| v.is_finite() && *v >= 0.0);
    if !finite
        || c.end_seconds < c.start_seconds
        || c.end_seconds - c.start_seconds > 180.0
        || c.sequence == 0
        || c.session_id.is_empty()
        || c.session_id.len() > 128
        || c.source.len() > 32_768
        || c.translation.len() > 65_536
        || c.language.len() > 24
        || c.source_device.chars().count() > 80
        || c.speech_model.len() > 200
        || c.translation_model.len() > 200
    {
        return Err("收到的字幕超過協定限制".into());
    }
    Ok(())
}
