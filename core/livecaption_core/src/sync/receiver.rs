use super::dictionary::{DictionaryBundle, DictionaryInbox, TransferInfo};
use super::vault::{SavedSource, SyncVault};
use super::*;
use crate::engine::LiveState;
use rustls::{
    pki_types::{CertificateDer, ServerName},
    ClientConfig, ClientConnection, RootCertStore, StreamOwned,
};
use std::{
    collections::HashMap,
    net::{Shutdown, SocketAddr, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, SyncSender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tungstenite::Message;
use zeroize::Zeroizing;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReceiverSnapshot {
    pub running: bool,
    pub connected: bool,
    pub awaiting_approval: bool,
    pub status: String,
    pub error: Option<String>,
    pub host: String,
    pub fingerprint: String,
    pub device_id: Option<String>,
    pub remembered: bool,
    pub saved_id: Option<String>,
    pub dictionary_transfer: Option<TransferInfo>,
}
impl Default for ReceiverSnapshot {
    fn default() -> Self {
        Self {
            running: false,
            connected: false,
            awaiting_approval: false,
            status: "尚未接收字幕".into(),
            error: None,
            host: String::new(),
            fingerprint: String::new(),
            device_id: None,
            remembered: false,
            saved_id: None,
            dictionary_transfer: None,
        }
    }
}
struct Credential {
    id: String,
    token: Zeroizing<String>,
}
struct ReceiverOptions {
    vault: Option<SyncVault>,
    inbox: Arc<Mutex<DictionaryInbox>>,
    outgoing: Arc<Mutex<Option<SyncSender<String>>>>,
}

/// 共用 WSS 接收器；只信任這次邀請的憑證，不修改系統信任或接受任意憑證。
pub struct SyncReceiver {
    state: Arc<Mutex<ReceiverSnapshot>>,
    active: Arc<AtomicBool>,
    socket: Arc<Mutex<Option<TcpStream>>>,
    worker: Option<JoinHandle<()>>,
    live: Arc<Mutex<LiveState>>,
    outgoing: Arc<Mutex<Option<SyncSender<String>>>>,
}
impl SyncReceiver {
    /// 貼上邀請並明確連線；預設只在本次工作階段保留授權。
    pub fn start(
        invitation: &str,
        name: &str,
        live: Arc<Mutex<LiveState>>,
    ) -> Result<Self, String> {
        Self::start_with_storage(
            invitation,
            name,
            live,
            false,
            None,
            Arc::new(Mutex::new(DictionaryInbox::default())),
        )
    }
    pub fn start_with_storage(
        invitation: &str,
        name: &str,
        live: Arc<Mutex<LiveState>>,
        remember: bool,
        vault: Option<SyncVault>,
        inbox: Arc<Mutex<DictionaryInbox>>,
    ) -> Result<Self, String> {
        if remember && (!SyncVault::supported() || vault.is_none()) {
            return Err("此平台尚未提供永久配對安全儲存，請取消記住選項".into());
        }
        Self::begin(
            Invitation::decode(invitation)?,
            name,
            live,
            if remember { vault } else { None },
            inbox,
            None,
        )
    }
    /// 只在使用者按重連後讀取本程式保存的授權；新位址仍須私有 IP 且通過原憑證驗證。
    pub fn reconnect(
        vault: SyncVault,
        id: &str,
        address: Option<&str>,
        port: Option<u16>,
        live: Arc<Mutex<LiveState>>,
        inbox: Arc<Mutex<DictionaryInbox>>,
    ) -> Result<Self, String> {
        let source = vault.source(id)?;
        let invitation = Invitation {
            version: PROTOCOL_VERSION,
            address: address.unwrap_or(&source.address).into(),
            port: port.unwrap_or(source.port),
            certificate: source.certificate.clone(),
            ticket: String::new(),
        };
        invitation.endpoint()?;
        let credential = Credential {
            id: source.device_id.clone(),
            token: Zeroizing::new(source.token.clone()),
        };
        Self::begin(
            invitation,
            &source.name,
            live,
            Some(vault),
            inbox,
            Some(credential),
        )
    }
    fn begin(
        invitation: Invitation,
        name: &str,
        live: Arc<Mutex<LiveState>>,
        vault: Option<SyncVault>,
        inbox: Arc<Mutex<DictionaryInbox>>,
        credential: Option<Credential>,
    ) -> Result<Self, String> {
        if name.trim().is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control)
        {
            return Err("接收裝置名稱需為 1～80 字且不得含控制字元".into());
        }
        let certificate = invitation.certificate_der()?;
        let fingerprint = Sha256::digest(&certificate)
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect();
        let mut roots = RootCertStore::empty();
        roots
            .add(CertificateDer::from(certificate))
            .map_err(|_| "配對憑證無效，請重新取得邀請")?;
        let tls = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| "無法設定 TLS 1.3")?
        .with_root_certificates(roots)
        .with_no_client_auth();
        let state = Arc::new(Mutex::new(ReceiverSnapshot {
            running: true,
            status: "正在連線來源裝置".into(),
            host: format!("{}:{}", invitation.address, invitation.port),
            fingerprint,
            device_id: credential.as_ref().map(|c| c.id.clone()),
            remembered: credential.is_some(),
            ..ReceiverSnapshot::default()
        }));
        let active = Arc::new(AtomicBool::new(true));
        let socket = Arc::new(Mutex::new(None));
        {
            let mut view = lock(&live);
            *view = LiveState::default();
            view.running = true;
            view.status = "正在連線來源裝置，不擷取本機音訊".into();
        }
        let view = live.clone();
        let public = state.clone();
        let running = active.clone();
        let connection = socket.clone();
        let outgoing = Arc::new(Mutex::new(None));
        let options = ReceiverOptions {
            vault,
            inbox,
            outgoing: outgoing.clone(),
        };
        let name = name.trim().to_string();
        let worker = thread::Builder::new()
            .name("Caption WSS receiver".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run(
                        invitation,
                        name,
                        Arc::new(tls),
                        &public,
                        &running,
                        &connection,
                        &view,
                        &options,
                        credential,
                    )
                }));
                if result.is_err() {
                    lock(&public).error = Some("接收執行緒發生內部錯誤，已停止".into());
                }
                running.store(false, Ordering::Release);
                *lock(&options.outgoing) = None;
                if let Some(socket) = lock(&connection).take() {
                    let _ = socket.shutdown(Shutdown::Both);
                }
                let mut state = lock(&public);
                state.running = false;
                state.connected = false;
                state.awaiting_approval = false;
                state.status = state
                    .error
                    .clone()
                    .unwrap_or_else(|| "字幕接收已停止".into());
                let mut live = lock(&view);
                live.running = false;
                live.preview = None;
                live.translation_preview = None;
                live.status = state.status.clone();
            })
            .map_err(|_| "無法建立字幕接收執行緒")?;
        Ok(Self {
            state,
            active,
            socket,
            worker: Some(worker),
            live,
            outgoing,
        })
    }
    pub fn snapshot(&self) -> ReceiverSnapshot {
        lock(&self.state).clone()
    }
    /// 接收字幕時也可明確把字典回傳來源；收到不等於對方已套用。
    pub fn send_dictionary(&self, bundle: DictionaryBundle) -> Result<(), String> {
        bundle.validate()?;
        let transfer = TransferInfo {
            id: bundle.id.clone(),
            count: bundle.entries.len(),
            status: "queued".into(),
        };
        let text = serde_json::to_string(&ClientMessage::Dictionary { bundle })
            .map_err(|_| "字典編碼失敗")?;
        let outgoing = lock(&self.outgoing);
        outgoing
            .as_ref()
            .ok_or("來源尚未連線")?
            .try_send(text)
            .map_err(|_| "上一批字典仍在傳送，請稍後再試")?;
        lock(&self.state).dictionary_transfer = Some(transfer);
        Ok(())
    }
    /// 先關閉本接收器自己的 socket，再等待執行緒結束，取消可重複呼叫。
    pub fn stop(&mut self) {
        self.active.store(false, Ordering::Release);
        *lock(&self.outgoing) = None;
        if let Some(socket) = lock(&self.socket).take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let mut state = lock(&self.state);
        state.running = false;
        state.connected = false;
        state.awaiting_approval = false;
        state.status = "字幕接收已停止".into();
        let mut live = lock(&self.live);
        live.running = false;
        live.status = state.status.clone();
    }
}
impl Drop for SyncReceiver {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    invitation: Invitation,
    name: String,
    tls: Arc<ClientConfig>,
    state: &Arc<Mutex<ReceiverSnapshot>>,
    active: &AtomicBool,
    socket: &Arc<Mutex<Option<TcpStream>>>,
    live: &Arc<Mutex<LiveState>>,
    options: &ReceiverOptions,
    mut credential: Option<Credential>,
) {
    let mut attempt = 0u32;
    let mut last_event = 0;
    let mut sequences = HashMap::new();
    while active.load(Ordering::Acquire) {
        let result = receive(
            &invitation,
            &name,
            tls.clone(),
            state,
            active,
            socket,
            live,
            &mut credential,
            &mut last_event,
            &mut sequences,
            options,
        );
        *lock(&options.outgoing) = None;
        if let Some(socket) = lock(socket).take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        {
            let mut state = lock(state);
            if state.connected {
                attempt = 0;
            }
            state.connected = false;
            state.awaiting_approval = false;
        }
        if !active.load(Ordering::Acquire) {
            break;
        }
        if result == Err("denied") {
            lock(state).error = Some("來源端未核准配對，或已撤銷接收授權".into());
            break;
        }
        if result == Err("protocol") {
            lock(state).error = Some("來源端傳回無效協定資料，已停止接收".into());
            break;
        }
        if result == Err("storage") {
            lock(state).error = Some(
                "無法安全保存配對資料，已停止；請檢查資料目錄與 Windows 帳戶，再重新配對".into(),
            );
            break;
        }
        if credential.is_none() {
            lock(state).error = Some(
                "配對未完成，請確認位址、區網與來源端核准；邀請使用過或逾時時請重新產生".into(),
            );
            break;
        }
        lock(state).status = "連線中斷，正在以已核准授權重新連線；可按停止取消".into();
        let backoff = Duration::from_secs(1u64 << attempt.min(3));
        attempt = attempt.saturating_add(1);
        let clock = Instant::now();
        while active.load(Ordering::Acquire) && clock.elapsed() < backoff {
            thread::sleep(Duration::from_millis(50));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn receive(
    invitation: &Invitation,
    name: &str,
    tls: Arc<ClientConfig>,
    state: &Arc<Mutex<ReceiverSnapshot>>,
    active: &AtomicBool,
    control: &Arc<Mutex<Option<TcpStream>>>,
    live: &Arc<Mutex<LiveState>>,
    credential: &mut Option<Credential>,
    last_event: &mut u64,
    sequences: &mut HashMap<String, u64>,
    options: &ReceiverOptions,
) -> Result<(), &'static str> {
    let endpoint = invitation.endpoint().map_err(|_| "protocol")?;
    let mut socket = TcpStream::connect_timeout(&SocketAddr::V4(endpoint), Duration::from_secs(3))
        .map_err(|_| "network")?;
    *lock(control) = Some(socket.try_clone().map_err(|_| "network")?);
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|_| "network")?;
    socket
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|_| "network")?;
    let _ = socket.set_nodelay(true);
    // 直接連私有 IP，固定驗證本程式的 DNS SAN；不查詢 DNS，也不跳過憑證驗證。
    let server_name = ServerName::try_from("livecaption.local").map_err(|_| "protocol")?;
    let mut connection = ClientConnection::new(tls, server_name).map_err(|_| "protocol")?;
    while connection.is_handshaking() {
        if !active.load(Ordering::Acquire) {
            return Ok(());
        }
        connection.complete_io(&mut socket).map_err(|_| "network")?;
    }
    let stream = HandshakeLimit::new(StreamOwned::new(connection, socket));
    let (mut ws, _) = tungstenite::client::client_with_config(
        format!("wss://{endpoint}/ws").as_str(),
        stream,
        Some(ws_config()),
    )
    .map_err(|_| "network")?;
    ws.get_mut().finished();
    let auth = match credential.as_ref() {
        Some(c) => ClientMessage::Resume {
            version: PROTOCOL_VERSION,
            id: c.id.clone(),
            token: c.token.to_string(),
        },
        None => ClientMessage::Pair {
            version: PROTOCOL_VERSION,
            ticket: invitation.ticket.clone(),
            name: name.into(),
            remember: options.vault.is_some(),
        },
    };
    ws.send(Message::Text(
        serde_json::to_string(&auth).map_err(|_| "protocol")?.into(),
    ))
    .map_err(|_| "network")?;
    ws.get_mut()
        .inner
        .sock
        .set_read_timeout(Some(Duration::from_millis(180)))
        .map_err(|_| "network")?;
    let mut authorized = false;
    let (outgoing, messages) = sync_channel::<String>(1);
    let mut heard = Instant::now();
    let mut ping = Instant::now();
    while active.load(Ordering::Acquire) {
        if authorized {
            if let Ok(text) = messages.try_recv() {
                ws.send(Message::Text(text.into())).map_err(|_| "network")?;
            }
        }
        if ping.elapsed() > Duration::from_secs(8) {
            ws.send(Message::Ping(Vec::new().into()))
                .map_err(|_| "network")?;
            ping = Instant::now();
        }
        let message = match ws.read() {
            Ok(message) => message,
            Err(ref error) if transient(error) => {
                let limit = if lock(state).awaiting_approval {
                    95
                } else {
                    30
                };
                if heard.elapsed() > Duration::from_secs(limit) {
                    return Err("network");
                }
                continue;
            }
            Err(_) => return Err("network"),
        };
        heard = Instant::now();
        match message {
            Message::Text(text) => match serde_json::from_str::<ServerMessage>(&text)
                .map_err(|_| "protocol")?
            {
                ServerMessage::Pending if !authorized && credential.is_none() => {
                    let mut state = lock(state);
                    state.awaiting_approval = true;
                    state.status = "等待來源裝置核准配對".into();
                }
                ServerMessage::Paired {
                    id,
                    token,
                    remembered,
                } if !authorized && credential.is_none() => {
                    if id.len() != 32
                        || token.len() != 64
                        || !id
                            .bytes()
                            .chain(token.bytes())
                            .all(|b| b.is_ascii_hexdigit())
                    {
                        return Err("protocol");
                    }
                    *credential = Some(Credential {
                        id: id.clone(),
                        token: Zeroizing::new(token),
                    });
                    if remembered {
                        save_source(
                            options.vault.as_ref().ok_or("protocol")?,
                            invitation,
                            name,
                            credential.as_ref().unwrap(),
                        )
                        .map_err(|_| "storage")?;
                    }
                    authorized = true;
                    *last_event = 0;
                    *lock(&options.outgoing) = Some(outgoing.clone());
                    let mut state = lock(state);
                    state.device_id = Some(id);
                    state.connected = true;
                    state.awaiting_approval = false;
                    state.remembered = remembered;
                    state.saved_id = if remembered {
                        Some(state.fingerprint.clone())
                    } else {
                        None
                    };
                    state.status = "已加密連線，等待新字幕".into();
                    lock(live).status = state.status.clone();
                }
                ServerMessage::Ready if !authorized && credential.is_some() => {
                    if lock(state).remembered {
                        save_source(
                            options.vault.as_ref().ok_or("storage")?,
                            invitation,
                            name,
                            credential.as_ref().unwrap(),
                        )
                        .map_err(|_| "storage")?;
                    }
                    authorized = true;
                    *last_event = 0;
                    *lock(&options.outgoing) = Some(outgoing.clone());
                    let mut state = lock(state);
                    state.connected = true;
                    state.awaiting_approval = false;
                    state.saved_id = if state.remembered {
                        Some(state.fingerprint.clone())
                    } else {
                        None
                    };
                    state.status = "已重新連線，等待新字幕".into();
                }
                ServerMessage::Denied => return Err("denied"),
                ServerMessage::Dictionary { bundle } if authorized => {
                    let transfer = bundle.id.clone();
                    let sender = lock(state).host.clone();
                    let status = lock(&options.inbox).offer(bundle, &sender);
                    let ack = ClientMessage::DictionaryAck {
                        id: transfer,
                        status: status.into(),
                    };
                    ws.send(Message::Text(
                        serde_json::to_string(&ack).map_err(|_| "protocol")?.into(),
                    ))
                    .map_err(|_| "network")?;
                }
                ServerMessage::DictionaryAck { id, status }
                    if authorized && dictionary::valid_ack(&id, &status) =>
                {
                    if let Some(info) = lock(state)
                        .dictionary_transfer
                        .as_mut()
                        .filter(|t| t.id == id)
                    {
                        info.status = status;
                    }
                }
                ServerMessage::Caption {
                    event_id,
                    finalized,
                    caption,
                } if authorized => {
                    if text.len() > MAX_CAPTION_MESSAGE {
                        return Err("protocol");
                    }
                    validate_caption(&caption).map_err(|_| "protocol")?;
                    if event_id <= *last_event {
                        continue;
                    }
                    *last_event = event_id;
                    let previous = sequences.get(&caption.session_id).copied().unwrap_or(0);
                    if caption.sequence <= previous {
                        continue;
                    }
                    let mut live = lock(live);
                    if finalized {
                        if sequences.len() >= 50 && !sequences.contains_key(&caption.session_id) {
                            sequences.clear();
                        }
                        sequences.insert(caption.session_id.clone(), caption.sequence);
                        live.complete_caption(caption);
                    } else {
                        live.begin_caption(caption.clone());
                        live.update_translation_preview(caption);
                    }
                    live.status = "正在接收來源端字幕，不擷取本機音訊".into();
                }
                _ => return Err("protocol"),
            },
            Message::Close(_) => return Err("network"),
            Message::Ping(_) | Message::Pong(_) => {
                let _ = ws.flush();
            }
            _ => return Err("protocol"),
        }
    }
    Ok(())
}

fn save_source(
    vault: &SyncVault,
    invitation: &Invitation,
    name: &str,
    credential: &Credential,
) -> Result<(), String> {
    let certificate = invitation.certificate_der()?;
    let id = Sha256::digest(&certificate)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    vault.save_source(&SavedSource {
        id,
        name: name.into(),
        address: invitation.address.clone(),
        port: invitation.port,
        certificate: invitation.certificate.clone(),
        device_id: credential.id.clone(),
        token: credential.token.to_string(),
    })
}
