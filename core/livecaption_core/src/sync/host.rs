use super::*;
use crate::engine::LiveState;
use chrono::Datelike;
use rustls::{pki_types::PrivatePkcs8KeyDer, ServerConfig, ServerConnection, StreamOwned};
use std::{
    collections::{HashMap, VecDeque},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{sync_channel, RecvTimeoutError, SyncSender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use tungstenite::{
    handshake::server::{ErrorResponse, Request, Response},
    Message,
};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerInfo {
    pub id: String,
    pub name: String,
    pub connected: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingInfo {
    pub id: String,
    pub name: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSnapshot {
    pub running: bool,
    pub address: String,
    pub port: u16,
    pub fingerprint: String,
    pub peers: Vec<PeerInfo>,
    pub pending: Vec<PendingInfo>,
    pub pairing_expires_at: Option<i64>,
    pub skipped_events: usize,
}

struct Device {
    info: PeerInfo,
    token_hash: Vec<u8>,
}
struct Pending {
    name: String,
    decision: SyncSender<Option<(String, String)>>,
}
struct Connection {
    socket: TcpStream,
    deadline: Option<Instant>,
    device: Option<String>,
}
struct Peer {
    sender: SyncSender<String>,
    floor: Option<(String, u64)>,
    initial_draft: Option<String>,
    joined: Instant,
}
struct HostState {
    devices: HashMap<String, Device>,
    pending: HashMap<String, Pending>,
    connections: HashMap<String, Connection>,
    peers: HashMap<String, Peer>,
    ticket: Option<(Vec<u8>, Instant, i64)>,
    skipped: usize,
    source: Arc<Mutex<LiveState>>,
}

/// TLS/WSS 傳送服務，明確指定私有位址；憑證、配對碼與 token 不寫磁碟。
pub struct SyncHost {
    address: String,
    port: u16,
    certificate: String,
    fingerprint: String,
    state: Arc<Mutex<HostState>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl SyncHost {
    /// 只有明確命令呼叫此方法；一般初始化不開啟任何監聽埠。
    pub fn start(address: &str, port: u16, source: Arc<Mutex<LiveState>>) -> Result<Self, String> {
        let ip = private_address(address)?;
        let listener =
            TcpListener::bind((ip, port)).map_err(|_| "無法監聽指定的本機／區網位址與連接埠")?;
        listener
            .set_nonblocking(true)
            .map_err(|_| "無法設定同步監聽")?;
        let port = listener
            .local_addr()
            .map_err(|_| "無法取得同步連接埠")?
            .port();
        let mut params =
            rcgen::CertificateParams::new(vec![ip.to_string(), "livecaption.local".into()])
                .map_err(|_| "無法建立本機憑證")?;
        let now = chrono::Utc::now();
        let before = now - chrono::Duration::days(1);
        let after = now + chrono::Duration::days(2);
        params.not_before =
            rcgen::date_time_ymd(before.year(), before.month() as u8, before.day() as u8);
        params.not_after =
            rcgen::date_time_ymd(after.year(), after.month() as u8, after.day() as u8);
        params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ServerAuth];
        let key = rcgen::KeyPair::generate().map_err(|_| "無法建立工作階段憑證")?;
        let certificate = params
            .self_signed(&key)
            .map_err(|_| "無法簽署工作階段憑證")?;
        let der = certificate.der().clone();
        let fingerprint = Sha256::digest(der.as_ref())
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect();
        let encoded = URL_SAFE_NO_PAD.encode(der.as_ref());
        let tls = ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|_| "無法設定 TLS 1.3")?
        .with_no_client_auth()
        .with_single_cert(
            vec![der],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .map_err(|_| "無法設定同步憑證")?;
        let state = Arc::new(Mutex::new(HostState {
            devices: HashMap::new(),
            pending: HashMap::new(),
            connections: HashMap::new(),
            peers: HashMap::new(),
            ticket: None,
            skipped: 0,
            source: source.clone(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let shared = state.clone();
        let stopping = stop.clone();
        let tls = Arc::new(tls);
        // 起點設在現有字幕之後，開始傳送與新裝置加入都不補送歷史。
        let watermark = {
            lock(&source)
                .captions
                .back()
                .map(|c| (c.session_id.clone(), c.sequence))
        };
        let worker = thread::Builder::new()
            .name("Caption WSS host".into())
            .spawn(move || run(listener, tls, shared, stopping, source, watermark))
            .map_err(|_| "無法建立同步服務執行緒")?;
        Ok(Self {
            address: ip.to_string(),
            port,
            certificate: encoded,
            fingerprint,
            state,
            stop,
            worker: Some(worker),
        })
    }
    pub fn snapshot(&self) -> HostSnapshot {
        let state = lock(&self.state);
        HostSnapshot {
            running: !self.stop.load(Ordering::Acquire),
            address: self.address.clone(),
            port: self.port,
            fingerprint: self.fingerprint.clone(),
            peers: state.devices.values().map(|d| d.info.clone()).collect(),
            pending: state
                .pending
                .iter()
                .map(|(id, p)| PendingInfo {
                    id: id.clone(),
                    name: p.name.clone(),
                })
                .collect(),
            pairing_expires_at: state
                .ticket
                .as_ref()
                .filter(|(_, until, _)| *until > Instant::now())
                .map(|(_, _, at)| *at),
            skipped_events: state.skipped,
        }
    }
    /// 一次性邀請五分鐘有效；產生新邀請立即使前一個尚未使用的邀請失效。
    pub fn invitation(&self) -> Result<String, String> {
        if self.stop.load(Ordering::Acquire) {
            return Err("請先開啟字幕傳送".into());
        }
        let ticket = random_id(32)?;
        let until = Instant::now() + Duration::from_secs(300);
        let at = (chrono::Utc::now() + chrono::Duration::minutes(5)).timestamp();
        lock(&self.state).ticket = Some((digest(&ticket), until, at));
        Invitation {
            version: PROTOCOL_VERSION,
            address: self.address.clone(),
            port: self.port,
            certificate: self.certificate.clone(),
            ticket,
        }
        .encode()
    }
    /// 有效邀請仍須來源端核准；每個裝置使用獨立的高熵工作階段授權。
    pub fn approve(&self, id: &str, allow: bool) -> Result<(), String> {
        let mut state = lock(&self.state);
        if !state.pending.contains_key(id) {
            return Err("配對請求已結束或逾時".into());
        }
        if allow && state.devices.len() >= 16 {
            return Err("本次工作階段最多授權 16 個裝置，請先撤銷未使用裝置".into());
        }
        let authorization = if allow {
            Some((random_id(16)?, random_id(32)?))
        } else {
            None
        };
        let pending = state.pending.remove(id).unwrap();
        if let Some((device, token)) = &authorization {
            state.devices.insert(
                device.clone(),
                Device {
                    info: PeerInfo {
                        id: device.clone(),
                        name: pending.name,
                        connected: false,
                    },
                    token_hash: digest(token),
                },
            );
        }
        let issued = authorization.as_ref().map(|(id, _)| id.clone());
        if pending.decision.send(authorization).is_err() {
            if let Some(id) = issued {
                state.devices.remove(&id);
            }
            return Err("接收裝置已中斷，請重新產生配對邀請".into());
        }
        Ok(())
    }
    /// 撤銷立即使重連授權失效，並關閉該裝置所有連線。
    pub fn revoke(&self, id: &str) -> Result<(), String> {
        let mut state = lock(&self.state);
        if state.devices.remove(id).is_none() {
            return Err("找不到已授權裝置".into());
        }
        for connection in state
            .connections
            .values()
            .filter(|c| c.device.as_deref() == Some(id))
        {
            let _ = connection.socket.shutdown(Shutdown::Both);
        }
        Ok(())
    }
    /// 關閉本服務自己的 socket 後再 join，不影響其他應用程式。
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        {
            let mut state = lock(&self.state);
            state.ticket = None;
            state.pending.clear();
            for c in state.connections.values() {
                let _ = c.socket.shutdown(Shutdown::Both);
            }
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        let mut state = lock(&self.state);
        state.devices.clear();
        state.peers.clear();
    }
}
impl Drop for SyncHost {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run(
    listener: TcpListener,
    tls: Arc<ServerConfig>,
    state: Arc<Mutex<HostState>>,
    stop: Arc<AtomicBool>,
    source: Arc<Mutex<LiveState>>,
    mut watermark: Option<(String, u64)>,
) {
    let mut workers: Vec<JoinHandle<()>> = Vec::new();
    let mut accepted = VecDeque::new();
    let mut last_draft = None;
    let mut event_id = 0u64;
    while !stop.load(Ordering::Acquire) {
        while accepted
            .front()
            .is_some_and(|t: &Instant| t.elapsed() > Duration::from_secs(1))
        {
            accepted.pop_front();
        }
        if let Ok((socket, _)) = listener.accept() {
            if accepted.len() >= 8 || lock(&state).connections.len() >= 8 {
                let _ = socket.shutdown(Shutdown::Both);
            } else if let (Ok(id), Ok(control)) = (random_id(16), socket.try_clone()) {
                accepted.push_back(Instant::now());
                lock(&state).connections.insert(
                    id.clone(),
                    Connection {
                        socket: control,
                        deadline: Some(Instant::now() + Duration::from_secs(8)),
                        device: None,
                    },
                );
                let shared = state.clone();
                let tls = tls.clone();
                let stopping = stop.clone();
                let cleanup_id = id.clone();
                match thread::Builder::new()
                    .name("Caption WSS peer".into())
                    .spawn(move || {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            handle(socket, tls, &shared, &stopping, &cleanup_id)
                        }));
                        let mut state = lock(&shared);
                        state.pending.remove(&cleanup_id);
                        state.peers.remove(&cleanup_id);
                        if let Some(connection) = state.connections.remove(&cleanup_id) {
                            if let Some(device) = connection.device {
                                let connected = state
                                    .connections
                                    .values()
                                    .any(|c| c.device.as_ref() == Some(&device));
                                if let Some(d) = state.devices.get_mut(&device) {
                                    d.info.connected = connected;
                                }
                            }
                        }
                    }) {
                    Ok(worker) => workers.push(worker),
                    Err(_) => {
                        if let Some(c) = lock(&state).connections.remove(&id) {
                            let _ = c.socket.shutdown(Shutdown::Both);
                        }
                    }
                }
            }
        }
        {
            let shared = lock(&state);
            for c in shared
                .connections
                .values()
                .filter(|c| c.deadline.is_some_and(|d| Instant::now() > d))
            {
                let _ = c.socket.shutdown(Shutdown::Both);
            }
        }
        let (completed, draft, observed) = {
            let live = lock(&source);
            let current = live.captions.back().map(|c| &c.session_id);
            let completed = live
                .captions
                .iter()
                .filter(|c| {
                    current == Some(&c.session_id)
                        && watermark
                            .as_ref()
                            .is_none_or(|(s, n)| s != &c.session_id || c.sequence > *n)
                })
                .cloned()
                .collect::<Vec<_>>();
            let draft = live
                .translation_preview
                .clone()
                .or_else(|| live.preview.clone());
            (completed, draft, Instant::now())
        };
        for caption in completed {
            watermark = Some((caption.session_id.clone(), caption.sequence));
            event_id += 1;
            broadcast(
                &state,
                observed,
                ServerMessage::Caption {
                    event_id,
                    finalized: true,
                    caption,
                },
            );
        }
        let draft_key = draft.as_ref().and_then(|c| serde_json::to_string(c).ok());
        if draft_key != last_draft {
            last_draft = draft_key;
            if let Some(caption) = draft {
                event_id += 1;
                broadcast(
                    &state,
                    observed,
                    ServerMessage::Caption {
                        event_id,
                        finalized: false,
                        caption,
                    },
                );
            }
        }
        let mut index = 0;
        while index < workers.len() {
            if workers[index].is_finished() {
                let _ = workers.swap_remove(index).join();
            } else {
                index += 1;
            }
        }
        thread::sleep(Duration::from_millis(40));
    }
    for c in lock(&state).connections.values() {
        let _ = c.socket.shutdown(Shutdown::Both);
    }
    for worker in workers {
        let _ = worker.join();
    }
}
fn broadcast(state: &Arc<Mutex<HostState>>, observed: Instant, event: ServerMessage) {
    if let ServerMessage::Caption { caption, .. } = &event {
        if validate_caption(caption).is_err() {
            lock(state).skipped += 1;
            return;
        }
    }
    let Ok(text) = serde_json::to_string(&event) else {
        return;
    };
    if text.len() > MAX_MESSAGE {
        lock(state).skipped += 1;
        return;
    }
    let mut state = lock(state);
    let mut slow = Vec::new();
    for (id, peer) in &state.peers {
        if !eligible(peer, &event, observed) {
            continue;
        }
        if peer.sender.try_send(text.clone()).is_err() {
            slow.push(id.clone());
        }
    }
    for id in slow {
        state.skipped += 1;
        if let Some(c) = state.connections.get(&id) {
            let _ = c.socket.shutdown(Shutdown::Both);
        }
    }
}

/// 每個接收端有自己的加入邊界，排除加入前已暫存在來源畫面的文字與舊批次。
fn eligible(peer: &Peer, event: &ServerMessage, observed: Instant) -> bool {
    if observed <= peer.joined {
        return false;
    }
    if let ServerMessage::Caption {
        caption, finalized, ..
    } = event
    {
        if peer.floor.as_ref().is_some_and(|(session, sequence)| {
            session == &caption.session_id && caption.sequence <= *sequence
        }) {
            return false;
        }
        if !finalized
            && peer.initial_draft.as_ref().is_some_and(|initial| {
                serde_json::to_string(caption).is_ok_and(|key| &key == initial)
            })
        {
            return false;
        }
    }
    true
}
fn handle(
    mut socket: TcpStream,
    tls: Arc<ServerConfig>,
    state: &Arc<Mutex<HostState>>,
    stop: &AtomicBool,
    id: &str,
) -> Result<(), String> {
    // Windows 的 accept 可能繼承 listener 的非阻塞模式；TLS 工作執行緒明確採限時阻塞 I/O。
    socket.set_nonblocking(false).map_err(|_| "socket")?;
    socket
        .set_read_timeout(Some(Duration::from_secs(3)))
        .map_err(|_| "socket")?;
    socket
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|_| "socket")?;
    let _ = socket.set_nodelay(true);
    let mut session = ServerConnection::new(tls).map_err(|_| "TLS")?;
    while session.is_handshaking() {
        session.complete_io(&mut socket).map_err(|_| "TLS")?;
    }
    let stream = HandshakeLimit::new(StreamOwned::new(session, socket));
    let mut ws = tungstenite::accept_hdr_with_config(
        stream,
        |req: &Request, response: Response| -> Result<Response, ErrorResponse> {
            if req.uri().path() != "/ws" || req.uri().query().is_some() {
                return Err(tungstenite::http::Response::builder()
                    .status(404)
                    .body(Some("Not found".into()))
                    .unwrap());
            }
            Ok(response)
        },
        Some(ws_config()),
    )
    .map_err(|_| "WebSocket")?;
    ws.get_mut().finished();
    let message = ws.read().map_err(|_| "授權")?;
    let text = message.to_text().map_err(|_| "授權")?;
    if text.len() > 2048 {
        return Err("授權".into());
    }
    let auth: ClientMessage = serde_json::from_str(text).map_err(|_| "授權")?;
    let authorization = match auth {
        ClientMessage::Pair {
            version,
            ticket,
            name,
        } => {
            if version != PROTOCOL_VERSION
                || name.trim().is_empty()
                || name.chars().count() > 80
                || name.chars().any(char::is_control)
            {
                return Err("授權".into());
            }
            let (receiver, valid) = {
                let mut state = lock(state);
                let valid = state.ticket.as_ref().is_some_and(|(hash, until, _)| {
                    *until > Instant::now() && matches(hash, &ticket)
                });
                if !valid {
                    return Err("授權".into());
                }
                state.ticket = None;
                let (sender, receiver) = sync_channel(1);
                state.pending.insert(
                    id.into(),
                    Pending {
                        name: name.trim().into(),
                        decision: sender,
                    },
                );
                if let Some(c) = state.connections.get_mut(id) {
                    c.deadline = Some(Instant::now() + Duration::from_secs(90));
                }
                (receiver, valid)
            };
            let _ = valid;
            ws.send(Message::Text(
                serde_json::to_string(&ServerMessage::Pending)
                    .unwrap()
                    .into(),
            ))
            .map_err(|_| "連線")?;
            ws.get_mut()
                .inner
                .sock
                .set_read_timeout(Some(Duration::from_millis(100)))
                .map_err(|_| "socket")?;
            let started = Instant::now();
            loop {
                if stop.load(Ordering::Acquire) || started.elapsed() > Duration::from_secs(90) {
                    return Err("配對逾時".into());
                }
                match receiver.recv_timeout(Duration::from_millis(20)) {
                    Ok(decision) => break decision,
                    Err(RecvTimeoutError::Disconnected) => return Err("配對結束".into()),
                    Err(RecvTimeoutError::Timeout) => {}
                }
                match ws.read() {
                    Ok(Message::Ping(_) | Message::Pong(_)) => {
                        let _ = ws.flush();
                    }
                    Err(ref e) if transient(e) => {}
                    _ => return Err("配對連線結束".into()),
                }
            }
        }
        ClientMessage::Resume {
            version,
            id: device,
            token,
        } => {
            let state = lock(state);
            if version != PROTOCOL_VERSION
                || !state
                    .devices
                    .get(&device)
                    .is_some_and(|d| matches(&d.token_hash, &token))
            {
                drop(state);
                let _ = ws.send(Message::Text(
                    serde_json::to_string(&ServerMessage::Denied)
                        .unwrap()
                        .into(),
                ));
                return Ok(());
            }
            Some((device, String::new()))
        }
    };
    let Some((device, token)) = authorization else {
        let _ = ws.send(Message::Text(
            serde_json::to_string(&ServerMessage::Denied)
                .unwrap()
                .into(),
        ));
        return Ok(());
    };
    let (sender, receiver) = sync_channel(32);
    let source = lock(state).source.clone();
    let (floor, initial_draft, joined) = {
        let source = lock(&source);
        let floor = source
            .captions
            .back()
            .map(|c| (c.session_id.clone(), c.sequence));
        let draft = source
            .translation_preview
            .as_ref()
            .or(source.preview.as_ref())
            .and_then(|c| serde_json::to_string(c).ok());
        (floor, draft, Instant::now())
    };
    {
        let mut state = lock(state);
        let Some(d) = state.devices.get_mut(&device) else {
            return Err("授權已撤銷".into());
        };
        d.info.connected = true;
        if let Some(c) = state.connections.get_mut(id) {
            c.device = Some(device.clone());
            c.deadline = None;
        }
        state.peers.insert(
            id.into(),
            Peer {
                sender,
                floor,
                initial_draft,
                joined,
            },
        );
    }
    let ready = if token.is_empty() {
        ServerMessage::Ready
    } else {
        ServerMessage::Paired { id: device, token }
    };
    ws.send(Message::Text(serde_json::to_string(&ready).unwrap().into()))
        .map_err(|_| "連線")?;
    ws.get_mut()
        .inner
        .sock
        .set_read_timeout(Some(Duration::from_millis(180)))
        .map_err(|_| "socket")?;
    let mut ping = Instant::now();
    while !stop.load(Ordering::Acquire) {
        for text in receiver.try_iter() {
            ws.send(Message::Text(text.into())).map_err(|_| "傳送")?;
        }
        if ping.elapsed() > Duration::from_secs(8) {
            ws.send(Message::Ping(Vec::new().into()))
                .map_err(|_| "連線")?;
            ping = Instant::now();
        }
        match ws.read() {
            Ok(Message::Close(_)) => break,
            Ok(Message::Ping(_) | Message::Pong(_)) => {
                let _ = ws.flush();
            }
            Ok(_) => return Err("不接受接收端控制或資料上傳".into()),
            Err(ref e) if transient(e) => continue,
            Err(_) => break,
        }
    }
    Ok(())
}
