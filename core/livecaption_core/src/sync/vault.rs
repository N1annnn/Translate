//! Windows 使用者範圍 DPAPI；SQLite 交易避免兩個程式同時更新時遺失撤銷資料。
use super::*;
use crate::sync::host::PeerInfo;
use chrono::Datelike;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Identity {
    pub certificate: String,
    pub key: String,
    pub created: i64,
}
impl Drop for Identity {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AuthorizedDevice {
    pub id: String,
    pub name: String,
    pub token_hash: Vec<u8>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SavedSource {
    pub id: String,
    pub name: String,
    pub address: String,
    pub port: u16,
    pub certificate: String,
    pub device_id: String,
    pub token: String,
}
impl Drop for SavedSource {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSourceInfo {
    pub id: String,
    pub name: String,
    pub address: String,
    pub port: u16,
    pub fingerprint: String,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingSnapshot {
    pub supported: bool,
    pub peers: Vec<PeerInfo>,
    pub sources: Vec<SavedSourceInfo>,
    pub error: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct VaultData {
    version: u32,
    identity: Option<Identity>,
    devices: Vec<AuthorizedDevice>,
    sources: Vec<SavedSource>,
}
impl Default for VaultData {
    fn default() -> Self {
        Self {
            version: 1,
            identity: None,
            devices: vec![],
            sources: vec![],
        }
    }
}

/// 僅處理本程式資料目錄的加密資料，不列舉或讀取其他 Windows 憑證。
#[derive(Clone)]
pub struct SyncVault {
    path: PathBuf,
    cache: Arc<Mutex<Option<PairingSnapshot>>>,
}
impl SyncVault {
    pub fn new(root: &Path) -> Self {
        Self {
            path: root.join("sync-secrets.db"),
            cache: Arc::new(Mutex::new(None)),
        }
    }
    pub fn supported() -> bool {
        cfg!(windows)
    }
    /// 輪詢只讀公開快取；保存或明確重新整理後才重新開啟 DPAPI。
    pub fn snapshot(&self) -> PairingSnapshot {
        let mut cache = lock(&self.cache);
        if let Some(snapshot) = cache.as_ref() {
            return snapshot.clone();
        }
        let result = if Self::supported() {
            self.read().map(|data| PairingSnapshot {
                supported: true,
                peers: data
                    .devices
                    .iter()
                    .map(|d| PeerInfo {
                        id: d.id.clone(),
                        name: d.name.clone(),
                        connected: false,
                        remembered: true,
                    })
                    .collect(),
                sources: data
                    .sources
                    .iter()
                    .map(|s| SavedSourceInfo {
                        id: s.id.clone(),
                        name: s.name.clone(),
                        address: s.address.clone(),
                        port: s.port,
                        fingerprint: s.id.clone(),
                    })
                    .collect(),
                error: None,
            })
        } else {
            Ok(PairingSnapshot {
                supported: false,
                peers: vec![],
                sources: vec![],
                error: None,
            })
        };
        let snapshot = result.unwrap_or_else(|error| PairingSnapshot {
            supported: Self::supported(),
            peers: vec![],
            sources: vec![],
            error: Some(error),
        });
        *cache = Some(snapshot.clone());
        snapshot
    }
    pub fn refresh(&self) {
        *lock(&self.cache) = None;
    }
    fn open(&self) -> Result<Connection, String> {
        if !Self::supported() {
            return Err("此平台尚未接入永久配對安全儲存；可使用本次配對".into());
        }
        let db =
            Connection::open(&self.path).map_err(|_| "無法開啟配對安全儲存，未覆寫既有資料")?;
        db.busy_timeout(std::time::Duration::from_secs(3))
            .map_err(|_| "配對安全儲存忙碌")?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS vault(id INTEGER PRIMARY KEY CHECK(id=1),protected BLOB NOT NULL);")
            .map_err(|_| "配對安全儲存格式無效，未覆寫既有資料")?;
        Ok(db)
    }
    fn load(db: &Connection) -> Result<VaultData, String> {
        let bytes: Option<Vec<u8>> = db
            .query_row("SELECT protected FROM vault WHERE id=1", [], |r| r.get(0))
            .optional()
            .map_err(|_| "無法讀取配對安全儲存")?;
        let Some(bytes) = bytes else {
            return Ok(VaultData::default());
        };
        if bytes.len() > 1_048_576 {
            return Err("配對安全儲存超過大小限制，未覆寫既有資料".into());
        }
        let plain = unprotect(&bytes)?;
        let data: VaultData =
            serde_json::from_slice(&plain).map_err(|_| "配對安全儲存內容無效，未覆寫既有資料")?;
        if data.version != 1 || data.devices.len() > 16 || data.sources.len() > 16 {
            return Err("配對安全儲存版本或數量無效，未覆寫既有資料".into());
        }
        Ok(data)
    }
    fn read(&self) -> Result<VaultData, String> {
        Self::load(&self.open()?)
    }
    fn update<T>(
        &self,
        change: impl FnOnce(&mut VaultData) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut db = self.open()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| "配對安全儲存忙碌")?;
        let mut data = Self::load(&tx)?;
        let result = change(&mut data)?;
        let plain = Zeroizing::new(serde_json::to_vec(&data).map_err(|_| "配對資料編碼失敗")?);
        let protected = protect(&plain)?;
        tx.execute("INSERT INTO vault(id,protected) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET protected=excluded.protected", params![protected])
            .map_err(|_| "無法保存配對資料，原有授權未變更")?;
        tx.commit().map_err(|_| "無法完成配對資料保存")?;
        self.refresh();
        Ok(result)
    }
    pub(crate) fn identity(&self) -> Result<Identity, String> {
        self.update(|data| {
            if data.identity.is_none() {
                data.identity = Some(new_identity()?);
            }
            Ok(data.identity.as_ref().unwrap().clone())
        })
    }
    pub(crate) fn devices(&self) -> Result<Vec<AuthorizedDevice>, String> {
        Ok(self.read()?.devices)
    }
    pub fn peers(&self) -> Result<Vec<PeerInfo>, String> {
        Ok(self
            .devices()?
            .into_iter()
            .map(|d| PeerInfo {
                id: d.id,
                name: d.name,
                connected: false,
                remembered: true,
            })
            .collect())
    }
    pub(crate) fn authorize(&self, device: AuthorizedDevice) -> Result<(), String> {
        self.update(|data| {
            if data.devices.len() >= 16 {
                return Err("最多記住 16 個接收裝置，請先撤銷未使用裝置".into());
            }
            data.devices.push(device);
            Ok(())
        })
    }
    pub fn revoke(&self, id: &str) -> Result<(), String> {
        self.update(|data| {
            data.devices.retain(|d| d.id != id);
            Ok(())
        })
    }
    pub fn sources(&self) -> Result<Vec<SavedSourceInfo>, String> {
        Ok(self
            .read()?
            .sources
            .iter()
            .map(|s| SavedSourceInfo {
                id: s.id.clone(),
                name: s.name.clone(),
                address: s.address.clone(),
                port: s.port,
                fingerprint: s.id.clone(),
            })
            .collect())
    }
    pub(crate) fn source(&self, id: &str) -> Result<SavedSource, String> {
        self.read()?
            .sources
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .ok_or_else(|| "找不到已記住的來源，請重新配對".into())
    }
    pub(crate) fn save_source(&self, source: &SavedSource) -> Result<(), String> {
        self.update(|data| {
            data.sources.retain(|s| s.id != source.id);
            if data.sources.len() >= 16 {
                return Err("最多記住 16 個來源，請先移除未使用來源".into());
            }
            data.sources.push(source.clone());
            Ok(())
        })
    }
    pub fn forget(&self, id: &str) -> Result<(), String> {
        self.update(|data| {
            data.sources.retain(|s| s.id != id);
            Ok(())
        })
    }
}

/// CA 只用於這個應用程式的邀請信任，不安裝到 Windows 信任清單。
pub(crate) fn root_params(created: i64) -> Result<rcgen::CertificateParams, String> {
    let now = chrono::DateTime::from_timestamp(created, 0).ok_or("配對憑證日期無效")?;
    let before = now - chrono::Duration::days(1);
    let after = now + chrono::Duration::days(365 * 20);
    let mut params = rcgen::CertificateParams::default();
    params.distinguished_name = rcgen::DistinguishedName::new();
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "LiveCaption device pairing");
    params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Constrained(0));
    params.key_usages = vec![
        rcgen::KeyUsagePurpose::KeyCertSign,
        rcgen::KeyUsagePurpose::CrlSign,
    ];
    params.not_before =
        rcgen::date_time_ymd(before.year(), before.month() as u8, before.day() as u8);
    params.not_after = rcgen::date_time_ymd(after.year(), after.month() as u8, after.day() as u8);
    Ok(params)
}
pub(crate) fn new_identity() -> Result<Identity, String> {
    let created = chrono::Utc::now().timestamp();
    let key = rcgen::KeyPair::generate().map_err(|_| "無法建立配對憑證")?;
    let certificate = root_params(created)?
        .self_signed(&key)
        .map_err(|_| "無法簽署配對憑證")?;
    Ok(Identity {
        certificate: URL_SAFE_NO_PAD.encode(certificate.der()),
        key: URL_SAFE_NO_PAD.encode(Zeroizing::new(key.serialize_der()).as_slice()),
        created,
    })
}

#[cfg(windows)]
fn crypt(bytes: &[u8], encrypt: bool) -> Result<Zeroizing<Vec<u8>>, String> {
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let purpose = b"LiveCaption/pairing/v1/CurrentUser";
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().map_err(|_| "配對資料過長")?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let entropy = CRYPT_INTEGER_BLOB {
        cbData: purpose.len() as u32,
        pbData: purpose.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(
                "Windows 無法保護或解開配對資料；請使用原 Windows 帳戶與資料目錄，原檔未覆寫"
                    .into(),
            );
        }
        let slice = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = Zeroizing::new(slice.to_vec());
        slice.zeroize();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}
#[cfg(windows)]
fn protect(bytes: &[u8]) -> Result<Vec<u8>, String> {
    Ok(crypt(bytes, true)?.to_vec())
}
#[cfg(windows)]
fn unprotect(bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    crypt(bytes, false)
}
#[cfg(not(windows))]
fn protect(_: &[u8]) -> Result<Vec<u8>, String> {
    Err("此平台尚未接入安全儲存".into())
}
#[cfg(not(windows))]
fn unprotect(_: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    Err("此平台尚未接入安全儲存".into())
}
