//! 房间服务：校验密码、维护成员名单、转交连接信令和文字聊天，其他人用 WebSocket 连进来。它有两种用法：
//! 1. 虚拟局域网：创建房间的人在自己电脑上运行它，语音和画面在成员之间直接传输，不经过这里。
//!    房主离开后由另一位成员用同样的房间编号重新运行它，所以成员编号由各自生成，换了房主也不变。
//! 2. 自建服务器：一直开着，没有房主。语音和画面交给 `Relay` 转发。

use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, SocketAddr},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use axum::{
    extract::{
        ws::{Message, WebSocket},
        ConnectInfo, State, WebSocketUpgrade,
    },
    http::{header::ORIGIN, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::Sha256;
use tokio::sync::{mpsc, watch};

use crate::web::{self, Assets, DualListener, Peer};

/// 服务器负责的转发工作。
pub trait Relay: Send + Sync {
    /// 成员进来时告诉他怎么用语音中转
    fn access(&self, id: u32) -> Value;
    /// 成员之间的信令先经过这里；返回 true 表示已经处理，不用转交
    fn signal(&self, from: u32, to: u32, data: &Value) -> bool;
    fn state(&self, from: u32, state: &Value);
    fn joined(&self, name: &str, count: usize);
    fn left(&self, id: u32, name: &str, count: usize);
}

/// 作为服务器运行时才有的东西。
pub struct Service {
    pub listen: SocketAddr,
    pub fingerprint: [u8; 32],
    pub relay: Arc<dyn Relay>,
}

/// 浏览器看不到证书内容，只能声明自己是网页
const WEB_BINDING: &[u8] = b"web";

pub const PROTOCOL: u32 = 2;
pub const DEFAULT_PORT: u16 = 47800;
const PORT_TRIES: u16 = 10;
const MAX_MEMBERS: usize = 16;
/// 等着发给一个人的消息最多排这么多。新人进来时，其余十五人会同时各发来一份连线信息和十来个候选地址
const QUEUE: usize = 512;
const MAX_MESSAGE: usize = 2 * 1024 * 1024;
const PBKDF2_ROUNDS: u32 = 100_000;
const JOIN_TIMEOUT: Duration = Duration::from_secs(15);
const PING_EVERY: Duration = Duration::from_secs(2);
const DEAD_AFTER: Duration = Duration::from_secs(10);
/// 意外断线的人先保留位置，这段时间内连回来就当没走过
const HOLD_SEAT: Duration = Duration::from_secs(12);
const MAX_TEXT: usize = 4000;
/// 静音、头像、共享的尺寸这些，正常只有一两百字节
const MAX_STATE: usize = 2000;
const MAX_IMAGE: usize = 1_500_000;
const CHAT_COUNT: usize = 300;
/// 聊天记录会整份发给新来的人，所以限制总大小，超出时先丢旧图片
const CHAT_BYTES: usize = 6_000_000;
const MAX_FAILURES: u32 = 5;
const FAILURE_WINDOW: Duration = Duration::from_secs(60);

/// 只接受本软件和它提供的网页发起的连接，防止用户浏览器里的网页偷偷连进来。
const ALLOWED_ORIGINS: [&str; 4] = [
    "http://tauri.localhost",
    "https://tauri.localhost",
    "tauri://localhost",
    "http://localhost:1420",
];

struct Member {
    name: String,
    state: Value,
    /// 本机地址，接任房主时别人要用
    addrs: Vec<String>,
    can_host: bool,
    /// 进房先后，决定接任顺序
    seq: u64,
    /// 只有本人知道，重连时用来认领原来的位置
    secret: String,
    /// 当前是第几条连接；旧连接收尾时据此判断自己是否已被取代
    conn: u64,
    /// 连接断了，位置还给他留着
    away: bool,
    tx: mpsc::Sender<String>,
}

impl Member {
    fn info(&self, id: u32) -> Value {
        json!({"id": id, "name": self.name, "state": self.state, "addrs": self.addrs, "canHost": self.can_host, "seq": self.seq})
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Chat {
    /// 发送者生成的编号，重发时用来去重
    mid: String,
    from: u32,
    name: String,
    /// 毫秒时间戳
    at: u64,
    text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    image: Option<String>,
}

fn trim_chat(chat: &mut VecDeque<Chat>) {
    while chat.len() > CHAT_COUNT {
        chat.pop_front();
    }
    let mut total: usize = chat.iter().filter_map(|c| c.image.as_ref()).map(String::len).sum();
    for c in chat.iter_mut() {
        if total <= CHAT_BYTES {
            break;
        }
        if let Some(image) = c.image.take() {
            total -= image.len();
            c.text = format!("{}[较早的图片]", c.text);
        }
    }
}

fn is_image(s: &str) -> bool {
    s.len() <= MAX_IMAGE
        && ["png", "jpeg", "webp", "gif"].iter().any(|k| s.starts_with(&format!("data:image/{k};base64,")))
        && s.split_once(',').is_some_and(|(_, b)| b.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=".contains(&c)))
}

pub struct Room {
    pub id: String,
    pub name: String,
    pub host_name: String,
    /// 由密码派生的密钥；没有密码时为 None
    key: Option<[u8; 32]>,
    host_id: u32,
    members: Mutex<HashMap<u32, Member>>,
    chat: Mutex<VecDeque<Chat>>,
    serial: AtomicU64,
    failures: Mutex<HashMap<IpAddr, (u32, Instant)>>,
    closed: watch::Receiver<bool>,
    assets: Assets,
    service: Option<Service>,
}

impl Room {
    /// 给一位成员发消息；他不在就算了。
    pub fn tell(&self, id: u32, msg: &Value) {
        if let Some(m) = self.members.lock().unwrap().get(&id) {
            let _ = m.tx.try_send(msg.to_string());
        }
    }

    pub fn has(&self, id: u32) -> bool {
        self.members.lock().unwrap().contains_key(&id)
    }

    /// 核对密码签名。服务器走公网，签名里还要包含证书指纹：中间有人冒充时，双方看到的证书不同，签名就对不上。
    /// 返回签名里附带的那部分，服务器回签时要用同样的。
    fn verify(&self, key: &[u8; 32], nonce: &[u8], proof: &[u8]) -> Option<Vec<u8>> {
        let bindings = match &self.service {
            Some(s) => vec![s.fingerprint.to_vec(), WEB_BINDING.to_vec()],
            None => vec![Vec::new()],
        };
        // verify_slice 是常数时间比较
        bindings.into_iter().find(|b| signer(key, &[nonce, b]).verify_slice(proof).is_ok())
    }

    pub fn locked(&self) -> bool {
        self.key.is_some()
    }

    /// 房主选的头像编号，没选就是空的
    pub fn avatar(&self) -> String {
        let members = self.members.lock().unwrap();
        let id = members.get(&self.host_id).and_then(|m| m.state["avatar"].as_str()).unwrap_or_default();
        id.chars().take(24).collect()
    }

    pub fn count(&self) -> usize {
        self.members.lock().unwrap().len()
    }

    fn broadcast(&self, except: Option<u32>, msg: &Value) {
        let text = msg.to_string();
        for (id, m) in self.members.lock().unwrap().iter() {
            if Some(*id) != except {
                // 队列满说明对方已经卡死，心跳超时会把它清掉
                let _ = m.tx.try_send(text.clone());
            }
        }
    }

    fn blocked(&self, ip: IpAddr) -> bool {
        let mut f = self.failures.lock().unwrap();
        f.retain(|_, (_, at)| at.elapsed() < FAILURE_WINDOW);
        f.get(&web::source(ip)).is_some_and(|(n, _)| *n >= MAX_FAILURES)
    }

    fn record_failure(&self, ip: IpAddr) {
        let mut f = self.failures.lock().unwrap();
        let e = f.entry(web::source(ip)).or_insert((0, Instant::now()));
        e.0 += 1;
        e.1 = Instant::now();
    }
}

pub struct Host {
    pub room: Arc<Room>,
    pub port: u16,
    close: watch::Sender<bool>,
}

impl Host {
    pub fn stop(&self) {
        let _ = self.close.send(true);
    }

    pub fn closed(&self) -> watch::Receiver<bool> {
        self.close.subscribe()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

fn derive_key(password: &str, salt: &[u8]) -> [u8; 32] {
    pbkdf2::pbkdf2_hmac_array::<Sha256, 32>(password.as_bytes(), salt, PBKDF2_ROUNDS)
}

fn signer(key: &[u8; 32], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    parts.iter().for_each(|p| mac.update(p));
    mac
}

/// 别人的界面会直接拿状态来用，所以不像样的不收。
fn proper_state(state: &Value) -> bool {
    state.is_object() && state.to_string().len() <= MAX_STATE
}

/// 把用户输入的名字清理成单行短文本。
fn clean_name(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_string()
}

const NAME_LEN: usize = 24;

/// 房间里已经有人用这个名字时，在后面加上编号。界面、音量和聊天头像都靠名字区分人。
fn unique_name(name: String, taken: &[String]) -> String {
    let used = |n: &str| taken.iter().any(|t| t.to_lowercase() == n.to_lowercase());
    if !used(&name) {
        return name;
    }
    (2..)
        .map(|n| {
            let tail = format!(" {n}");
            let head: String = name.chars().take(NAME_LEN - tail.len()).collect();
            format!("{}{tail}", head.trim_end())
        })
        .find(|n| !used(n))
        .expect("a room has far fewer members than numbers")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub name: String,
    pub password: String,
    pub host_name: String,
    /// 房主自己的成员编号；服务器没有房主，填 0
    pub host_id: u32,
    /// 接任房主时沿用原来的房间编号和聊天记录
    pub id: Option<String>,
    #[serde(default)]
    pub chat: VecDeque<Chat>,
}

pub async fn start(setup: Setup, assets: Assets, tls: Option<tokio_rustls::TlsAcceptor>, service: Option<Service>) -> Result<Host, String> {
    let Setup { name, password, host_name, host_id, id, mut chat } = setup;
    let name = clean_name(&name, 32);
    if name.is_empty() {
        return Err("房间名不能为空".into());
    }
    if service.is_some() && (password.is_empty() || tls.is_none()) {
        return Err("服务器必须有密码和加密证书".into());
    }
    let salt: [u8; 16] = match id {
        Some(id) => hex::decode(id).ok().and_then(|b| b.try_into().ok()).ok_or("房间编号无效")?,
        None => rand::random(),
    };
    let key = if password.is_empty() {
        None
    } else {
        Some(tokio::task::spawn_blocking(move || derive_key(&password, &salt)).await.map_err(|e| e.to_string())?)
    };
    trim_chat(&mut chat);

    let (listener, port) = match &service {
        Some(s) => (tokio::net::TcpListener::bind(s.listen).await.map_err(|e| format!("无法监听 {}：{e}", s.listen))?, s.listen.port()),
        None => {
            let mut found = None;
            for port in DEFAULT_PORT..DEFAULT_PORT + PORT_TRIES {
                if let Ok(l) = tokio::net::TcpListener::bind(("0.0.0.0", port)).await {
                    found = Some((l, port));
                    break;
                }
            }
            found.ok_or("无法监听端口，47800–47809 都被占用了")?
        }
    };

    let (close, closed) = watch::channel(false);
    let room = Arc::new(Room {
        id: hex::encode(salt),
        name,
        host_name: clean_name(&host_name, NAME_LEN),
        key,
        host_id,
        members: Mutex::default(),
        chat: Mutex::new(chat),
        serial: AtomicU64::new(1),
        failures: Mutex::default(),
        closed: closed.clone(),
        assets,
        service,
    });

    let listener = DualListener::new(listener, tls).map_err(|e| e.to_string())?;
    let app = Router::new().route("/ws", get(upgrade)).route("/info", get(info)).fallback(page).with_state(room.clone());
    let mut stop = closed;
    tokio::spawn(async move {
        let server = axum::serve(listener, app.into_make_service_with_connect_info::<Peer>());
        tokio::select! {
            _ = server => {}
            _ = stop.wait_for(|c| *c) => {}
        }
    });
    Ok(Host { room, port, close })
}

async fn page(State(room): State<Arc<Room>>, ConnectInfo(peer): ConnectInfo<Peer>, uri: Uri, headers: HeaderMap) -> Response {
    web::page(&room.assets, peer, &uri, &headers, room.service.is_some())
}

/// 网页版进房前显示的信息，和局域网广播里的一样。
async fn info(State(room): State<Arc<Room>>) -> Json<Value> {
    if room.service.is_some() {
        // 公网上谁都能问，所以不说有几个人在
        return Json(json!({"name": room.name, "locked": true, "server": true}));
    }
    Json(json!({"name": room.name, "hostName": room.host_name, "avatar": room.avatar(), "locked": room.locked(), "count": room.count()}))
}

async fn upgrade(
    State(room): State<Arc<Room>>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if let Some(origin) = headers.get(ORIGIN) {
        if !origin.to_str().is_ok_and(|o| ALLOWED_ORIGINS.contains(&o) || web::same_page(peer, o, &headers, room.service.is_some())) {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    if room.service.is_some() && !peer.tls {
        // 公网上不能不加密。多半是把服务器地址填到了“附近的房间”里
        return ws.on_upgrade(|socket| deny(socket, "use-server"));
    }
    ws.max_message_size(MAX_MESSAGE).max_frame_size(MAX_MESSAGE).on_upgrade(move |socket| serve(room, socket, peer.addr.ip()))
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase", rename_all_fields = "camelCase")]
enum ClientMsg {
    Join(Join),
    Signal { to: u32, data: Value },
    State { state: Value },
    Chat { mid: String, text: String, image: Option<String> },
    Bye,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Join {
    v: u32,
    #[serde(default)]
    id: u32,
    #[serde(default)]
    secret: String,
    #[serde(default)]
    name: String,
    proof: Option<String>,
    /// 对方出的随机数，服务器要用它证明自己也知道密码
    #[serde(default)]
    check: String,
    #[serde(default)]
    addrs: Vec<String>,
    #[serde(default)]
    can_host: bool,
    /// 0.8 起进房时就带上状态，免得别人先看到一个空的
    #[serde(default)]
    state: Value,
}

async fn deny(mut socket: WebSocket, reason: &str) {
    log::info!("没让一个人进来：{reason}");
    let _ = socket.send(Message::Text(json!({"t": "denied", "reason": reason}).to_string().into())).await;
    let _ = socket.send(Message::Close(None)).await;
}

async fn serve(room: Arc<Room>, mut socket: WebSocket, ip: IpAddr) {
    if room.blocked(ip) {
        return deny(socket, "blocked").await;
    }
    let nonce: [u8; 32] = rand::random();
    let hello = json!({
        "t": "hello", "v": PROTOCOL, "room": room.name, "salt": room.id,
        "nonce": hex::encode(nonce), "rounds": PBKDF2_ROUNDS, "locked": room.locked(), "server": room.service.is_some(),
    });
    if socket.send(Message::Text(hello.to_string().into())).await.is_err() {
        return;
    }

    let first = tokio::time::timeout(JOIN_TIMEOUT, socket.recv()).await;
    let Ok(Some(Ok(Message::Text(text)))) = first else { return };
    let Ok(ClientMsg::Join(join)) = serde_json::from_str(&text) else { return };
    if join.v != PROTOCOL {
        return deny(socket, "version").await;
    }
    let mut answer = None;
    if let Some(key) = &room.key {
        // 刚连上时查过一次，但可以先开一批连接，再一起试
        if room.blocked(ip) {
            return deny(socket, "blocked").await;
        }
        let given = join.proof.and_then(|p| hex::decode(p).ok()).unwrap_or_default();
        let Some(binding) = room.verify(key, &nonce, &given) else {
            room.record_failure(ip);
            return deny(socket, "password").await;
        };
        if room.service.is_some() {
            let check = hex::decode(&join.check).unwrap_or_default();
            answer = Some(hex::encode(signer(key, &[b"server", &nonce, &check, &binding]).finalize().into_bytes()));
        }
    }
    let name = clean_name(&join.name, NAME_LEN);
    let mut name = if name.is_empty() { "未命名".to_string() } else { name };
    // 只接受真正的 IP，免得别人被引去连奇怪的地址
    let addrs: Vec<String> = join.addrs.into_iter().filter(|a| a.parse::<IpAddr>().is_ok()).take(8).collect();
    // 服务器上没有房主可以接任，也就不用把各人的地址告诉别人
    let (addrs, can_host) = if room.service.is_some() { (Vec::new(), false) } else { (addrs, join.can_host) };
    let id = join.id;
    if id == 0 || join.secret.len() < 16 || join.secret.len() > 128 {
        return;
    }

    let (tx, mut rx) = mpsc::channel::<String>(QUEUE);
    let conn = room.serial.fetch_add(1, Ordering::Relaxed);
    let admitted = {
        let mut members = room.members.lock().unwrap();
        let seat = members.get(&id).map(|old| (old.secret == join.secret, old.seq, old.state.clone()));
        match seat {
            Some((false, ..)) => Err("taken"),
            None if members.len() >= MAX_MEMBERS => Err("full"),
            seat => {
                let again = seat.is_some();
                // 断线的人不算：很可能就是他自己关掉软件又重新进来了
                let taken: Vec<String> = members.iter().filter(|(other, m)| **other != id && !m.away).map(|(_, m)| m.name.clone()).collect();
                name = unique_name(name, &taken);
                let (_, seq, old) = seat.unwrap_or((true, conn, json!({})));
                let state = if proper_state(&join.state) { join.state } else { old };
                let me = Member { name: name.clone(), state, addrs, can_host, seq, secret: join.secret, conn, away: false, tx };
                let mut joined = me.info(id);
                joined["t"] = "joined".into();
                joined["again"] = again.into();
                members.insert(id, me);
                let list: Vec<_> = members.iter().map(|(id, m)| m.info(*id)).collect();
                Ok((json!({"t": "welcome", "id": id, "host": room.host_id, "members": list}), joined, again, members.len()))
            }
        }
    };
    let (mut welcome, joined, again, count) = match admitted {
        Ok(v) => v,
        Err(reason) => return deny(socket, reason).await,
    };
    welcome["chat"] = json!(*room.chat.lock().unwrap());
    if let Some(s) = &room.service {
        welcome["relay"] = s.relay.access(id);
        welcome["proof"] = answer.into();
        if !again {
            s.relay.joined(&name, count);
        }
    }

    let (mut sink, mut stream) = socket.split();
    let mut closed = room.closed.clone();
    // 主动离开和意外断线要区别对待
    let mut left = false;
    if sink.send(Message::Text(welcome.to_string().into())).await.is_ok() {
        room.broadcast(Some(id), &joined);
        let mut ping = tokio::time::interval(PING_EVERY);
        let mut last_seen = Instant::now();
        loop {
            tokio::select! {
                _ = async { let _ = closed.wait_for(|c| *c).await; } => {
                    let _ = sink.send(Message::Text(json!({"t": "closed"}).to_string().into())).await;
                    left = true;
                    break;
                }
                _ = ping.tick() => {
                    if last_seen.elapsed() > DEAD_AFTER { break; }
                    // 文字心跳给页面判断房主是否还在，Ping 帧用来确认对方是否还在
                    if sink.send(Message::Text(r#"{"t":"ping"}"#.into())).await.is_err()
                        || sink.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
                }
                out = rx.recv() => {
                    // 发送端被丢弃：同一个人用新连接回来了
                    let Some(text) = out else { break };
                    if sink.send(Message::Text(text.into())).await.is_err() { break; }
                }
                msg = stream.next() => {
                    last_seen = Instant::now();
                    match msg {
                        Some(Ok(Message::Text(text))) => {
                            if !handle(&room, id, &text) {
                                left = true;
                                break;
                            }
                        }
                        Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                        Some(Ok(_)) => {}
                    }
                }
            }
        }
    }
    let _ = sink.close().await;
    if !left {
        if let Some(m) = room.members.lock().unwrap().get_mut(&id).filter(|m| m.conn == conn) {
            m.away = true;
            log::info!("成员 {id} 断线了，先留着位置");
        }
        tokio::time::sleep(HOLD_SEAT).await;
    }
    // 房间关闭时大家都还在，只是要换房主。这时广播“某人离开”会让他们互相断开语音
    if *room.closed.borrow() {
        return;
    }
    let mut members = room.members.lock().unwrap();
    if members.get(&id).is_some_and(|m| m.conn == conn) {
        members.remove(&id);
        let count = members.len();
        drop(members);
        room.broadcast(None, &json!({"t": "left", "id": id}));
        if let Some(s) = &room.service {
            s.relay.left(id, &name, count);
        }
    }
}

/// 返回 false 表示对方主动离开。
fn handle(room: &Room, from: u32, text: &str) -> bool {
    match serde_json::from_str::<ClientMsg>(text) {
        Ok(ClientMsg::Signal { to, data }) => {
            if !room.service.as_ref().is_some_and(|s| s.relay.signal(from, to, &data)) {
                room.tell(to, &json!({"t": "signal", "from": from, "data": data}));
            }
        }
        Ok(ClientMsg::State { state }) if proper_state(&state) => {
            if let Some(m) = room.members.lock().unwrap().get_mut(&from) {
                m.state = state.clone();
            }
            if let Some(s) = &room.service {
                s.relay.state(from, &state);
            }
            room.broadcast(Some(from), &json!({"t": "state", "id": from, "state": state}));
        }
        Ok(ClientMsg::Chat { mid, text, image }) => {
            let text: String = text.trim().chars().take(MAX_TEXT).collect();
            let image = image.filter(|i| is_image(i));
            if (text.is_empty() && image.is_none()) || mid.is_empty() || mid.len() > 64 {
                return true;
            }
            let Some(name) = room.members.lock().unwrap().get(&from).map(|m| m.name.clone()) else { return true };
            let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
            let entry = Chat { mid, from, name, at, text, image };
            let mut msg = json!(entry);
            msg["t"] = "chat".into();
            let mut chat = room.chat.lock().unwrap();
            if !chat.iter().any(|c| c.mid == entry.mid) {
                chat.push_back(entry);
                trim_chat(&mut chat);
                room.broadcast(None, &msg);
            }
        }
        Ok(ClientMsg::Bye) => return false,
        Ok(ClientMsg::Join(_) | ClientMsg::State { .. }) | Err(_) => {}
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_cleaned() {
        assert_eq!(clean_name("  小\n明\t ", 24), "小明");
        assert_eq!(clean_name("abcdef", 3), "abc");
    }

    #[test]
    fn same_names_get_numbers() {
        let name = |n: &str, taken: &[&str]| unique_name(n.into(), &taken.iter().map(|t| t.to_string()).collect::<Vec<_>>());
        assert_eq!(name("小林", &["Kevin"]), "小林");
        assert_eq!(name("小林", &["小林"]), "小林 2");
        assert_eq!(name("kevin", &["Kevin", "Kevin 2"]), "kevin 3");
        let long = "长".repeat(NAME_LEN);
        assert_eq!(name(&long, &[&long]), format!("{} 2", "长".repeat(NAME_LEN - 2)));
    }

    /// 与前端 WebCrypto 的结果对照：固定输入得到固定输出，两边算法不能悄悄走样。
    #[test]
    fn proof_vector() {
        let key = derive_key("hunter2", &[7u8; 16]);
        assert_eq!(hex::encode(signer(&key, &[&[9u8; 32]]).finalize().into_bytes()), PROOF);
    }
    const PROOF: &str = "b2ce9d0e1ad30c732d4d4202b90847451025f93a88b525bb81b3952f4578c2af";

    #[test]
    fn repeated_failures_block_an_address() {
        let (_tx, closed) = watch::channel(false);
        let room = Room {
            id: String::new(),
            name: "r".into(),
            host_name: String::new(),
            key: None,
            host_id: 1,
            members: Mutex::default(),
            chat: Mutex::default(),
            serial: AtomicU64::new(1),
            failures: Mutex::default(),
            closed,
            assets: Arc::new(|_| None),
            service: None,
        };
        let ip: IpAddr = "26.1.2.3".parse().unwrap();
        for _ in 0..MAX_FAILURES {
            assert!(!room.blocked(ip));
            room.record_failure(ip);
        }
        assert!(room.blocked(ip));
        assert!(!room.blocked("26.1.2.4".parse().unwrap()));
    }

    #[test]
    fn strange_states_are_refused() {
        assert!(proper_state(&json!({"muted": true, "avatar": "cat", "share": null})));
        assert!(proper_state(&json!({})));
        for bad in [Value::Null, json!([1]), json!("x"), json!({"avatar": "x".repeat(MAX_STATE)})] {
            assert!(!proper_state(&bad));
        }
    }

    #[test]
    fn old_images_are_dropped_first() {
        let entry = |n: usize, image: Option<String>| Chat { mid: n.to_string(), from: 1, name: "甲".into(), at: 0, text: String::new(), image };
        let mut chat: VecDeque<Chat> = (0..6).map(|n| entry(n, Some("x".repeat(MAX_IMAGE)))).collect();
        chat.push_back(entry(6, None));
        trim_chat(&mut chat);
        assert_eq!(chat.len(), 7);
        assert_eq!(chat.iter().filter(|c| c.image.is_some()).count(), CHAT_BYTES / MAX_IMAGE);
        assert!(chat[0].image.is_none() && chat[5].image.is_some());
        let mut many: VecDeque<Chat> = (0..CHAT_COUNT + 5).map(|n| entry(n, None)).collect();
        trim_chat(&mut many);
        assert_eq!((many.len(), many[0].mid.as_str()), (CHAT_COUNT, "5"));
    }

    #[test]
    fn only_real_images_pass() {
        assert!(is_image("data:image/png;base64,AAAA+/=="));
        assert!(!is_image("data:image/svg+xml;base64,AAAA"));
        assert!(!is_image("data:image/png;base64,AA\" onerror=\"x"));
        assert!(!is_image("https://example.com/a.png"));
    }
}
