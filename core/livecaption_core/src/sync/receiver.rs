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
        }
    }
}
struct Credential {
    id: String,
    token: Zeroizing<String>,
}

/// 共用 WSS 接收器；只信任這次邀請的憑證，不修改系統信任或接受任意憑證。
pub struct SyncReceiver {
    state: Arc<Mutex<ReceiverSnapshot>>,
    active: Arc<AtomicBool>,
    socket: Arc<Mutex<Option<TcpStream>>>,
    worker: Option<JoinHandle<()>>,
    live: Arc<Mutex<LiveState>>,
}
impl SyncReceiver {
    /// 貼上邀請並明確連線；不擷取音訊、載入模型、寫字幕歷史或保存授權。
    pub fn start(
        invitation: &str,
        name: &str,
        live: Arc<Mutex<LiveState>>,
    ) -> Result<Self, String> {
        let invitation = Invitation::decode(invitation)?;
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
                    )
                }));
                if result.is_err() {
                    lock(&public).error = Some("接收執行緒發生內部錯誤，已停止".into());
                }
                running.store(false, Ordering::Release);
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
        })
    }
    pub fn snapshot(&self) -> ReceiverSnapshot {
        lock(&self.state).clone()
    }
    /// 先關閉本接收器自己的 socket，再等待執行緒結束，取消可重複呼叫。
    pub fn stop(&mut self) {
        self.active.store(false, Ordering::Release);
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
) {
    let mut credential = None;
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
        );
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
        if credential.is_none() {
            lock(state).error = Some(
                "配對未完成，請確認位址、區網與來源端核准；邀請使用過或逾時時請重新產生".into(),
            );
            break;
        }
        lock(state).status = "連線中斷，正以本次工作階段授權重新連線".into();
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
    let server_name = ServerName::try_from(invitation.address.clone()).map_err(|_| "protocol")?;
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
    let mut heard = Instant::now();
    let mut ping = Instant::now();
    while active.load(Ordering::Acquire) {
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
                ServerMessage::Paired { id, token } if !authorized && credential.is_none() => {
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
                    authorized = true;
                    let mut state = lock(state);
                    state.device_id = Some(id);
                    state.connected = true;
                    state.awaiting_approval = false;
                    state.status = "已加密連線，等待新字幕".into();
                    lock(live).status = state.status.clone();
                }
                ServerMessage::Ready if !authorized && credential.is_some() => {
                    authorized = true;
                    let mut state = lock(state);
                    state.connected = true;
                    state.awaiting_approval = false;
                    state.status = "已重新連線，等待新字幕".into();
                }
                ServerMessage::Denied => return Err("denied"),
                ServerMessage::Caption {
                    event_id,
                    finalized,
                    caption,
                } if authorized => {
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
