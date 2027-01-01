//! 共享画面的分发：共享者只传一份过来，这里原样分给每位观众，不解码也不重新编码。
//!
//! 对共享者来说，服务器就是唯一的一位观众；对观众来说，服务器就是共享者。所以两边的软件都不用区分。
//! 有人看才向共享者要画面，最后一位观众走了就停。

use std::{
    collections::HashMap,
    net::SocketAddr,
    time::{Duration, Instant, SystemTime},
};

use pixeltalkie_core::rate::{self, Governor, KeyGate};
use serde_json::{json, Value};
use str0m::{
    bwe::{Bitrate, BweKind},
    change::{SdpAnswer, SdpOffer, SdpPendingOffer},
    format::Codec,
    media::{Direction, KeyframeRequestKind, MediaData, MediaKind, Mid},
    net::{Protocol, Receive},
    Candidate, Event, IceConnectionState, Input, Output, Rtc,
};
use tokio::{net::UdpSocket, sync::mpsc};

/// 服务器在云上往往不知道自己的公网地址，所以写一个占位地址，由各人换成自己连的那个。
const PLACEHOLDER: &str = "192.0.2.1";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// 最后一位观众走后稍等一下再断开，免得有人只是关掉重开
const LINGER: Duration = Duration::from_secs(5);
/// 和共享者断开后（例如他换了网络），每隔 RETRY 重新要一次，超过 GIVE_UP 才放弃
const RETRY: Duration = Duration::from_secs(4);
const GIVE_UP: Duration = Duration::from_secs(30);
const KEY_INTERVAL: Duration = Duration::from_millis(400);
const TICK: Duration = Duration::from_millis(100);
const DEFAULT_KBPS: u32 = 8000;
/// 服务器自己的编号
pub const SERVER: u32 = 0;

pub enum Command {
    /// 有人开始共享（码率，是不是固定不变），或者停止了共享。0.9.6 及以前的软件可以不固定，那时码率是上限
    Share { owner: u32, rate: Option<(u32, bool)> },
    Watch { owner: u32, viewer: u32, sid: u64, sdp: String },
    Unwatch { owner: u32, viewer: u32 },
    /// 共享者对服务器的应答
    Answer { owner: u32, sid: u64, sdp: Result<String, String> },
    Left { id: u32 },
}

/// 一条连接。
struct Leg {
    rtc: Rtc,
    video: Option<Mid>,
    audio: Option<Mid>,
    connected: bool,
    born: Instant,
    wake: Instant,
}

struct Viewer {
    id: u32,
    sid: u64,
    leg: Leg,
    /// 收到完整画面之后，后续的增量画面才有意义
    has_key: bool,
    /// 他要完整画面时，什么时候向共享者要
    gate: KeyGate,
    governor: Governor,
    /// 有过网速的估算了
    known: bool,
}

struct Stream {
    up: Leg,
    sid: u64,
    pending: Option<SdpPendingOffer>,
    viewers: Vec<Viewer>,
    clock: Clock,
    /// 和共享者断开的时间，接回来就清掉
    lost: Option<Instant>,
    want_key: bool,
    asked: Option<Instant>,
    idle: Option<Instant>,
    /// 上次告诉共享者的情况，见 audience
    told: (usize, u32, bool),
    told_at: Instant,
}

/// 把共享者那边画面和声音各自的时间，换算到本机的同一个时钟上，观众靠它对齐声画。
#[derive(Default)]
struct Clock {
    /// 刚开始只知道两者都从共享开始算起，就拿第一帧到达的时间来对
    first: Option<(Instant, Duration)>,
    /// 共享者会定期报告“媒体时间几点几分对应他的时钟几点几分”。声卡和系统的时钟快慢不一，
    /// 只按采样数算的话，几个小时后声音会差出零点几秒，所以有了报告就改用它
    wall: Option<(Instant, SystemTime)>,
}

fn shift(at: Instant, from: f64, to: f64) -> Instant {
    let d = Duration::from_secs_f64((to - from).abs());
    if to >= from { at + d } else { at.checked_sub(d).unwrap_or(at) }
}

impl Clock {
    /// arrived 是到达的时间，time 是媒体时间，report 是最近一次报告里的（共享者的时钟，媒体时间）。
    fn at(&mut self, arrived: Instant, time: Duration, report: Option<(SystemTime, Duration)>) -> Instant {
        let (at, zero) = *self.first.get_or_insert((arrived, time));
        let plain = shift(at, zero.as_secs_f64(), time.as_secs_f64());
        let Some((clock, media)) = report else { return plain };
        let secs = |t: SystemTime| t.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs_f64();
        let now = secs(clock) + (time.as_secs_f64() - media.as_secs_f64());
        let (at, zero) = *self.wall.get_or_insert((plain, SystemTime::UNIX_EPOCH + Duration::from_secs_f64(now.max(0.0))));
        shift(at, secs(zero), now)
    }
}

impl Leg {
    fn new(rtc: Rtc) -> Leg {
        let now = Instant::now();
        Leg { rtc, video: None, audio: None, connected: false, born: now, wake: now }
    }

    /// 每次改动之后都要把输出取完。返回 false 表示连接已经结束。
    fn drain(&mut self, socket: &UdpSocket, events: &mut Vec<Event>) -> bool {
        // 取完输出时会换成真正的时间。已经结束的等 tick 来收拾，不能让它一直到点
        self.wake = Instant::now() + TICK;
        loop {
            if !self.rtc.is_alive() {
                return false;
            }
            match self.rtc.poll_output() {
                Ok(Output::Timeout(t)) => {
                    self.wake = t;
                    return true;
                }
                // 发送缓冲满了就丢，丢包重传会补上
                Ok(Output::Transmit(t)) => drop(socket.try_send_to(&t.contents, t.destination)),
                Ok(Output::Event(Event::Connected)) => self.connected = true,
                // 它自己还会等着对方回来，但换了网络的人是回不来的，所以直接结束，由 tick 来收拾
                Ok(Output::Event(Event::IceConnectionStateChange(IceConnectionState::Disconnected))) => {
                    self.rtc.disconnect();
                    return false;
                }
                Ok(Output::Event(Event::MediaAdded(m))) => match m.kind {
                    MediaKind::Video => self.video = Some(m.mid),
                    MediaKind::Audio => self.audio = Some(m.mid),
                },
                Ok(Output::Event(e)) => events.push(e),
                Err(_) => return false,
            }
        }
    }
}

impl Viewer {
    fn write(&mut self, d: &MediaData, key: bool, at: Instant) {
        let video = d.params.spec().codec == Codec::H264;
        if !self.leg.connected || (video && !(self.has_key || key)) {
            return;
        }
        let Some(w) = (if video { self.leg.video } else { self.leg.audio }).and_then(|m| self.leg.rtc.writer(m)) else { return };
        let pt = w
            .payload_params()
            .filter(|p| p.spec().codec == d.params.spec().codec && (!video || p.spec().format.packetization_mode == Some(1)))
            // 画面是 High 规格，优先选声明支持它的
            .max_by_key(|p| p.spec().format.profile_level_id.is_some_and(|l| l >> 16 == 0x64))
            .map(|p| p.pt());
        if let Some(pt) = pt {
            let ok = w.write(pt, at, d.time, d.data.clone()).is_ok();
            self.has_key |= video && ok;
        }
    }

    /// 网速的估算不能全信，先交给 Governor 判断。返回 true 表示拨动了估算，要再取一次输出。
    fn judge(&mut self, e: Event) -> bool {
        let now = Instant::now();
        let to = match e {
            Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. }) => {
                self.known = true;
                self.governor.estimate(now, (estimate.as_u64() / 1000) as u32)
            }
            Event::PeerStats(p) => self.governor.network(now, p.egress_loss_fraction, p.rtt, p.peer_bytes_tx),
            _ => None,
        };
        let Some(kbps) = to else { return false };
        // 发送的快慢跟着估算走，不拨它的话画面会积压在发送队列里
        let mut bwe = self.leg.rtc.bwe();
        bwe.set_bitrate(Bitrate::ZERO, Bitrate::kbps(self.governor.wish() as u64));
        bwe.reset(Bitrate::kbps(kbps as u64));
        true
    }
}

/// 要告诉共享者的情况：连着的观众有几位，最慢的那位网速多少（0 是还不知道，或者码率固定、不用管），有没有人的线路正堵着。
/// 网速只有旧版软件用得上，它们会照着调码率。
fn audience(viewers: &[Viewer], fixed: bool) -> (usize, u32, bool) {
    let on = || viewers.iter().filter(|v| v.leg.connected);
    let slowest = on().filter(|v| v.known && !fixed).map(|v| v.governor.level()).min();
    (on().count(), slowest.unwrap_or(0), on().any(|v| v.governor.congested()))
}

impl Stream {
    /// 收到共享者的一帧，转给所有观众。
    fn forward(&mut self, d: &MediaData, socket: &UdpSocket) {
        let report = d.last_sender_info.as_ref().map(|i| (i.ntp_time, i.rtp_time.into()));
        let at = self.clock.at(d.network_time, d.time.into(), report);
        let key = d.is_keyframe();
        if Some(d.mid) == self.up.video {
            if key {
                self.want_key = false;
            } else if !d.contiguous {
                // 中间丢了一段，后面的画面都会花，等下一张完整的
                self.viewers.iter_mut().for_each(|v| v.has_key = false);
                self.want_key = true;
            }
        }
        for v in &mut self.viewers {
            v.write(d, key, at);
        }
        self.settle(socket);
    }

    /// 处理完所有观众那边积累的输出，去掉已经断开的。
    fn settle(&mut self, socket: &UdpSocket) {
        let mut events = Vec::new();
        let now = Instant::now();
        self.viewers.retain_mut(|v| {
            let was = v.leg.connected;
            let alive = loop {
                let alive = v.leg.drain(socket, &mut events);
                let mut again = false;
                for e in events.drain(..) {
                    match e {
                        Event::KeyframeRequest(_) => v.gate.want(),
                        e => again |= v.judge(e),
                    }
                }
                if !(alive && again) {
                    break alive;
                }
            };
            self.want_key |= v.leg.connected && (!was || v.gate.due(now, v.governor.congested()));
            alive
        });
    }

    fn drain_up(&mut self, socket: &UdpSocket) -> bool {
        let mut events = Vec::new();
        let alive = self.up.drain(socket, &mut events);
        for e in events {
            if let Event::MediaData(d) = e {
                self.forward(&d, socket);
            }
        }
        alive
    }

    fn legs(&mut self) -> impl Iterator<Item = &mut Leg> {
        std::iter::once(&mut self.up).chain(self.viewers.iter_mut().map(|v| &mut v.leg))
    }
}

/// 等到这个时间。已经到了就不能再睡：tokio 的定时器会凑成整毫秒，而 str0m 每发一个包就要求立刻再叫它一次，
/// 照着睡的话每位观众一秒最多收到一千个包，线路再宽也只有 8 Mbps 左右。
/// 只让一下，好先看看有没有新到的包和命令，免得忙着发的时候把它们晾在一边。
async fn until(t: Instant) {
    if t > Instant::now() {
        tokio::time::sleep_until(t.into()).await;
    } else {
        tokio::task::yield_now().await;
    }
}

/// 给某位成员发一条消息
type Tell = Box<dyn Fn(u32, &Value) + Send>;

pub struct Hub {
    tell: Tell,
    socket: UdpSocket,
    here: SocketAddr,
    /// 正在共享的人和他们定的码率，见 Command::Share
    sharing: HashMap<u32, (u32, bool)>,
    streams: HashMap<u32, Stream>,
    serial: u64,
}

impl Hub {
    pub fn new(tell: Tell, socket: UdpSocket, port: u16) -> Hub {
        let here = SocketAddr::new(PLACEHOLDER.parse().expect("valid address"), port);
        Hub { tell, socket, here, sharing: HashMap::new(), streams: HashMap::new(), serial: 0 }
    }

    pub async fn run(mut self, mut commands: mpsc::UnboundedReceiver<Command>) {
        let mut buf = vec![0u8; 2048];
        let mut tick = tokio::time::interval(TICK);
        loop {
            let wake = self.streams.values_mut().flat_map(Stream::legs).map(|l| l.wake).min();
            let wake = wake.unwrap_or_else(|| Instant::now() + TICK);
            tokio::select! {
                c = commands.recv() => match c {
                    Some(c) => self.command(c),
                    None => return,
                },
                r = self.socket.recv_from(&mut buf) => {
                    // Windows 会把“对方端口没开”当成接收错误，忽略即可
                    let mut next = r.ok();
                    for _ in 0..256 {
                        if let Some((n, from)) = next {
                            self.receive(from, &buf[..n]);
                        }
                        next = match self.socket.try_recv_from(&mut buf) {
                            Ok(v) => Some(v),
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                            Err(_) => None,
                        };
                    }
                }
                _ = until(wake) => {}
                _ = tick.tick() => self.tick(),
            }
            self.advance();
        }
    }

    fn receive(&mut self, from: SocketAddr, data: &[u8]) {
        let Ok(packet) = Receive::new(Protocol::Udp, from, self.here, data) else { return };
        let input = Input::Receive(Instant::now(), packet);
        for s in self.streams.values_mut() {
            if s.up.rtc.accepts(&input) {
                let _ = s.up.rtc.handle_input(input);
                s.drain_up(&self.socket);
                return;
            }
            if let Some(v) = s.viewers.iter_mut().find(|v| v.leg.rtc.accepts(&input)) {
                let _ = v.leg.rtc.handle_input(input);
                s.settle(&self.socket);
                return;
            }
        }
    }

    /// 让到时间的连接往前走。
    fn advance(&mut self) {
        let now = Instant::now();
        for s in self.streams.values_mut() {
            for leg in s.legs().filter(|l| l.wake <= now) {
                let _ = leg.rtc.handle_input(Input::Timeout(now));
                // 取完输出时会换成真正的时间
                leg.wake = now;
            }
            if s.up.wake <= now {
                s.drain_up(&self.socket);
            }
            if s.viewers.iter().any(|v| v.leg.wake <= now) {
                s.settle(&self.socket);
            }
        }
    }

    fn tick(&mut self) {
        let (mut over, mut again) = (Vec::new(), Vec::new());
        for (&owner, s) in &mut self.streams {
            let limit = if s.lost.is_some() { RETRY } else { CONNECT_TIMEOUT };
            if s.up.connected && s.up.rtc.is_alive() {
                s.lost = None;
            } else if !s.up.rtc.is_alive() || s.up.born.elapsed() > limit {
                // 从来没接通过的不再试，多半是网络本来就不通
                if s.lost.is_none() && s.up.connected {
                    log::warn!("和共享者 {owner} 的连接断开了，试着重新接上");
                    s.lost = Some(Instant::now());
                }
                if s.lost.is_none_or(|t| t.elapsed() > GIVE_UP) {
                    log::warn!("接不上共享者 {owner}，放弃了");
                    over.push((owner, "和共享者的连接断开了"));
                    continue;
                }
                // 连接已经结束也等满 RETRY，免得对方还没联网就一直催
                if s.up.born.elapsed() > RETRY && !s.viewers.is_empty() {
                    again.push(owner);
                }
            }
            s.viewers.retain(|v| v.leg.connected || v.leg.born.elapsed() < CONNECT_TIMEOUT);
            match (s.viewers.is_empty(), s.idle) {
                (true, None) => s.idle = Some(Instant::now()),
                (true, Some(t)) if t.elapsed() > LINGER => {
                    over.push((owner, ""));
                    continue;
                }
                (false, _) => s.idle = None,
                _ => {}
            }

            // 有人在等完整画面。请求也可能丢，所以没等到就隔一会儿再要
            s.want_key |= s.viewers.iter().any(|v| v.leg.connected && !v.has_key);
            if s.want_key && s.up.connected && s.asked.is_none_or(|t| t.elapsed() > KEY_INTERVAL) {
                if let Some(mut w) = s.up.video.and_then(|m| s.up.rtc.writer(m)) {
                    let _ = w.request_keyframe(None, KeyframeRequestKind::Pli);
                }
                (s.want_key, s.asked) = (false, Some(Instant::now()));
                s.drain_up(&self.socket);
            }

            let fixed = self.sharing.get(&owner).is_some_and(|r| r.1);
            let (count, kbps, slow) = audience(&s.viewers, fixed);
            let changed = slow != s.told.2 || kbps.abs_diff(s.told.1) * 20 > s.told.1;
            if count != s.told.0 || (changed && s.told_at.elapsed() > Duration::from_millis(500)) {
                (s.told, s.told_at) = ((count, kbps, slow), Instant::now());
                signal(&self.tell, owner, SERVER, json!({"k": "audience", "viewers": count, "kbps": kbps, "slow": slow}));
            }
        }
        for (owner, reason) in over {
            self.end(owner, reason);
        }
        for owner in again {
            if let Err(e) = self.open(owner) {
                log::warn!("没法向共享者 {owner} 重新要画面：{e}");
            }
        }
    }

    /// 不再向这位共享者要画面，并告诉还在看的人原因。
    fn end(&mut self, owner: u32, reason: &str) {
        let Some(s) = self.streams.remove(&owner) else { return };
        for v in &s.viewers {
            signal(&self.tell, v.id, owner, json!({"k": "watch-error", "sid": v.sid, "reason": reason}));
        }
        signal(&self.tell, owner, SERVER, json!({"k": "audience", "viewers": 0, "kbps": 0, "slow": false}));
        signal(&self.tell, owner, SERVER, json!({"k": "unwatch"}));
    }

    fn command(&mut self, c: Command) {
        match c {
            Command::Share { owner, rate: Some(rate) } => drop(self.sharing.insert(owner, rate)),
            Command::Share { owner, rate: None } => {
                if self.sharing.remove(&owner).is_some() {
                    self.end(owner, "共享已结束");
                }
            }
            Command::Watch { owner, viewer, sid, sdp } => {
                if let Err(reason) = self.watch(owner, viewer, sid, &sdp) {
                    log::warn!("成员 {viewer} 看不了 {owner} 的共享：{reason}");
                    signal(&self.tell, viewer, owner, json!({"k": "watch-error", "sid": sid, "reason": reason}));
                }
            }
            Command::Unwatch { owner, viewer } => {
                if let Some(s) = self.streams.get_mut(&owner) {
                    s.viewers.retain(|v| v.id != viewer);
                }
            }
            Command::Answer { owner, sid, sdp } => {
                let Some(s) = self.streams.get_mut(&owner).filter(|s| s.sid == sid) else { return };
                let done = sdp.and_then(|sdp| {
                    let answer = SdpAnswer::from_sdp_string(&without_candidates(&sdp)).map_err(|e| e.to_string())?;
                    let pending = s.pending.take().ok_or("重复的应答")?;
                    s.up.rtc.sdp_api().accept_answer(pending, answer).map_err(|e| e.to_string())
                });
                match done {
                    Ok(()) => drop(s.drain_up(&self.socket)),
                    Err(reason) => {
                        log::warn!("收不了 {owner} 的共享：{reason}");
                        self.end(owner, &reason)
                    }
                }
            }
            Command::Left { id } => {
                self.sharing.remove(&id);
                self.end(id, "对方离开了");
                self.streams.values_mut().for_each(|s| s.viewers.retain(|v| v.id != id));
            }
        }
    }

    fn watch(&mut self, owner: u32, viewer: u32, sid: u64, sdp: &str) -> Result<(), String> {
        let (kbps, fixed) = *self.sharing.get(&owner).ok_or("对方现在没有共享")?;
        let governor = Governor::new(kbps, fixed);
        let offer = SdpOffer::from_sdp_string(&without_candidates(sdp)).map_err(|e| format!("连接请求无效：{e}"))?;
        let mut rtc = self.connection(Some(Bitrate::kbps(governor.level() as u64)))?;
        let answer = rtc.sdp_api().accept_offer(offer).map_err(|e| format!("无法建立连接：{e}"))?;
        rtc.bwe().set_bitrate(Bitrate::ZERO, Bitrate::kbps(governor.wish() as u64));
        if !self.streams.contains_key(&owner) {
            self.open(owner)?;
        }
        let s = self.streams.get_mut(&owner).expect("just opened");
        s.viewers.retain(|v| v.id != viewer);
        s.viewers.push(Viewer { id: viewer, sid, leg: Leg::new(rtc), has_key: false, gate: KeyGate::default(), governor, known: false });
        s.settle(&self.socket);
        signal(&self.tell, viewer, owner, json!({"k": "watch-answer", "sid": sid, "sdp": answer.to_sdp_string()}));
        Ok(())
    }

    /// 向共享者要画面，和普通观众用的是同一套办法。已经有观众在等的，接着用。
    fn open(&mut self, owner: u32) -> Result<(), String> {
        let mut rtc = self.connection(None)?;
        let mut api = rtc.sdp_api();
        let video = api.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
        let audio = api.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
        let (offer, pending) = api.apply().ok_or("无法建立连接")?;
        self.serial += 1;
        let mut up = Leg::new(rtc);
        (up.video, up.audio) = (Some(video), Some(audio));
        let fresh = || Stream {
            up: Leg::new(Rtc::new(Instant::now())),
            sid: 0,
            pending: None,
            viewers: Vec::new(),
            clock: Clock::default(),
            lost: None,
            want_key: true,
            asked: None,
            idle: None,
            told: (0, 0, false),
            told_at: Instant::now(),
        };
        let s = self.streams.entry(owner).or_insert_with(fresh);
        (s.up, s.sid, s.pending, s.clock, s.want_key, s.asked) = (up, self.serial, Some(pending), Clock::default(), true, None);
        // 中间断过，要等下一张完整的画面
        s.viewers.iter_mut().for_each(|v| v.has_key = false);
        s.drain_up(&self.socket);
        signal(&self.tell, owner, SERVER, json!({"k": "watch", "sid": self.serial, "sdp": offer.to_sdp_string()}));
        Ok(())
    }

    fn connection(&self, estimate: Option<Bitrate>) -> Result<Rtc, String> {
        let mut rtc = Rtc::builder()
            // 服务器的地址大家都知道，由对方来连就行，不用反过来试
            .set_ice_lite(true)
            .clear_codecs()
            .enable_opus(true, false)
            .enable_h264(true)
            .enable_bwe(estimate)
            // 要最新的估算和定期的统计，平滑和判断由 Governor 来做
            .set_bwe_smoothing(false)
            .set_stats_interval(estimate.map(|_| rate::STATS_EVERY))
            .set_mtu(rate::MTU)
            .build(Instant::now());
        rtc.add_local_candidate(Candidate::host(self.here, "udp").map_err(|e| e.to_string())?);
        Ok(rtc)
    }
}

/// 以 from 的名义给 to 发一条信令。
fn signal(tell: &Tell, to: u32, from: u32, data: Value) {
    tell(to, &json!({"t": "signal", "from": from, "data": data}));
}

/// 各人的内网地址从服务器这边连不过去，不用看。
fn without_candidates(sdp: &str) -> String {
    sdp.split_inclusive('\n').filter(|l| !l.starts_with("a=candidate:")).collect()
}

/// 把成员的信令翻译成命令；返回 None 表示这不关共享的事。
pub fn command(from: u32, to: u32, data: &Value) -> Option<Command> {
    let sid = data["sid"].as_u64().unwrap_or(0);
    let text = |k: &str| data[k].as_str().unwrap_or_default().to_string();
    match (data["k"].as_str()?, to) {
        ("watch", 1..) => Some(Command::Watch { owner: to, viewer: from, sid, sdp: text("sdp") }),
        ("unwatch", 1..) => Some(Command::Unwatch { owner: to, viewer: from }),
        ("watch-answer", SERVER) => Some(Command::Answer { owner: from, sid, sdp: Ok(text("sdp")) }),
        ("watch-error", SERVER) => Some(Command::Answer { owner: from, sid, sdp: Err(text("reason")) }),
        _ => None,
    }
}

/// 从成员状态里看他有没有在共享。
pub fn share_state(owner: u32, state: &Value) -> Command {
    let share = &state["share"];
    let kbps = share["kbps"].as_u64().map_or(DEFAULT_KBPS, |k| k.clamp(500, 50_000) as u32);
    // 现在的软件总是写 false。0.9.5 和 0.9.6 可能写 true，更早的不写，都是码率跟着网速走
    let rate = share.is_object().then(|| (kbps, share["dynamic"] == false));
    Command::Share { owner, rate }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        net::Ipv4Addr,
        sync::{
            atomic::{AtomicU64, AtomicUsize, Ordering},
            Arc, Mutex,
        },
    };

    const FPS: u64 = 60;
    /// 共享者定的码率上限
    const KBPS: u64 = 8000;
    const START_KBPS: u64 = 5000;

    /// 每位观众收到的帧：编号和路上花的时间
    type Seen = Arc<Mutex<Vec<(u32, Duration)>>>;

    /// 服务器告诉共享者的网速（kbps），0 是还不知道
    type Slowest = Arc<AtomicU64>;

    /// 服务器发出的最大的包
    static LARGEST: AtomicUsize = AtomicUsize::new(0);

    /// 不解码也不编码，只看数据有没有按时送到。有 sharer 时发假的 H.264 画面，码率像旧版软件那样跟着网速走。
    async fn client(mut rtc: Rtc, socket: UdpSocket, mut video: Option<Mid>, sharer: Option<Slowest>, zero: Instant, seen: Seen) {
        let here = socket.local_addr().unwrap();
        let (mut connected, mut want_key, mut sent) = (false, true, 0u64);
        let mut own = START_KBPS;
        let mut buf = vec![0u8; 2048];
        let mut frames = tokio::time::interval(Duration::from_micros(1_000_000 / FPS));
        loop {
            let wake = loop {
                match rtc.poll_output().unwrap() {
                    Output::Timeout(t) => break t,
                    Output::Transmit(t) => drop(socket.try_send_to(&t.contents, t.destination)),
                    Output::Event(Event::Connected) => connected = true,
                    Output::Event(Event::MediaAdded(m)) if m.kind == MediaKind::Video => video = Some(m.mid),
                    Output::Event(Event::KeyframeRequest(_)) => want_key = true,
                    Output::Event(Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. })) => own = estimate.as_u64() / 1000,
                    Output::Event(Event::MediaData(d)) if Some(d.mid) == video => {
                        // 每个字节只放 7 位，避开起始码
                        let at = d.data.windows(4).rposition(|w| w == [0, 0, 0, 1]).unwrap() + 5;
                        let n = |r: std::ops::Range<usize>| d.data[r].iter().fold(0u64, |a, b| a << 7 | (b & 0x7F) as u64);
                        let sent = Duration::from_micros(n(at..at + 6));
                        seen.lock().unwrap().push((n(at + 6..at + 10) as u32, zero.elapsed().saturating_sub(sent)));
                    }
                    _ => {}
                }
            };
            tokio::select! {
                r = socket.recv_from(&mut buf) => {
                    let mut next = r.ok();
                    while let Some((n, from)) = next {
                        LARGEST.fetch_max(n, Ordering::Relaxed);
                        let _ = rtc.handle_input(Input::Receive(Instant::now(), Receive::new(Protocol::Udp, from, here, &buf[..n]).unwrap()));
                        next = socket.try_recv_from(&mut buf).ok();
                    }
                }
                _ = until(wake) => rtc.handle_input(Input::Timeout(Instant::now())).unwrap(),
                _ = frames.tick(), if sharer.is_some() && connected => {
                    let slowest = sharer.as_ref().unwrap().load(Ordering::Relaxed);
                    let line = if slowest > 0 { own.min(slowest) } else { own };
                    let size = ((line * 85 / 100).min(KBPS) * 1000 / 8 / FPS) as usize;
                    let key = std::mem::take(&mut want_key);
                    let mut data = Vec::new();
                    if key {
                        data.extend([0, 0, 0, 1, 0x67, 0x64, 0x80, 0x33, 0xAC, 0, 0, 0, 1, 0x68, 0xEE, 0x3C, 0xB0]);
                    }
                    data.extend([0, 0, 0, 1, if key { 0x65 } else { 0x41 }]);
                    let now = zero.elapsed().as_micros() as u64;
                    data.extend((0..6).rev().map(|i| (now >> (7 * i)) as u8 | 0x80));
                    data.extend((0..4).rev().map(|i| (sent >> (7 * i)) as u8 | 0x80));
                    data.resize(data.len() + if key { size * 6 } else { size }, 0xAB);
                    let w = rtc.writer(video.unwrap()).unwrap();
                    let pt = w.payload_params().find(|p| p.spec().codec == Codec::H264 && p.spec().format.packetization_mode == Some(1)).unwrap().pt();
                    w.write(pt, Instant::now(), str0m::media::MediaTime::from_90khz(sent * 90_000 / FPS), data).unwrap();
                    sent += 1;
                }
            }
        }
    }

    fn peer(bwe: bool) -> (Rtc, UdpSocket) {
        let socket = crate::bind((Ipv4Addr::LOCALHOST, 0).into(), crate::Language::Zh).unwrap();
        let bwe = bwe.then_some(Bitrate::kbps(START_KBPS));
        let mut rtc = Rtc::builder().clear_codecs().enable_opus(true, false).enable_h264(true).enable_bwe(bwe).build(Instant::now());
        rtc.add_local_candidate(Candidate::host(socket.local_addr().unwrap(), "udp").unwrap());
        (rtc, socket)
    }

    #[test]
    fn reads_the_share_state() {
        let rate = |state: Value| match share_state(9, &state) {
            Command::Share { owner: 9, rate } => rate,
            _ => panic!(),
        };
        assert_eq!(rate(json!({"share": null})), None);
        assert_eq!(rate(json!({"share": {"kbps": 6000}})), Some((6000, false)));
        assert_eq!(rate(json!({"share": {"kbps": 6000, "dynamic": true}})), Some((6000, false)));
        assert_eq!(rate(json!({"share": {"kbps": 6000, "dynamic": false}})), Some((6000, true)));
        assert_eq!(rate(json!({"share": {"dynamic": false}})), Some((DEFAULT_KBPS, true)));
    }

    /// 同一条堵着的线路：码率固定时不限制共享者，只提醒；不固定时要他降下来。
    #[test]
    fn a_fixed_share_is_never_limited() {
        for fixed in [true, false] {
            let mut leg = Leg::new(Rtc::new(Instant::now()));
            leg.connected = true;
            let mut v = Viewer { id: 1, sid: 1, leg, has_key: true, gate: KeyGate::default(), governor: Governor::new(8000, fixed), known: false };
            assert_eq!(audience(std::slice::from_ref(&v), fixed), (1, 0, false));
            let mut now = Instant::now();
            v.governor.estimate(now, 10_000);
            v.known = true;
            let full = if fixed { 0 } else { rate::need(8000) };
            assert_eq!(audience(std::slice::from_ref(&v), fixed), (1, full, false));
            for i in 1..=4 {
                now += rate::STATS_EVERY;
                v.governor.network(now, Some(0.5), None, i * 250_000);
            }
            let (count, kbps, slow) = audience(std::slice::from_ref(&v), fixed);
            assert!(count == 1 && slow && if fixed { kbps == 0 } else { (1..full).contains(&kbps) }, "{kbps}");
            v.leg.connected = false;
            assert_eq!(audience(&[v], fixed), (0, 0, false));
        }
    }

    /// 共享者的连接断了：观众留着，重新向他要一次；一直接不上才告诉观众。
    #[tokio::test]
    async fn a_lost_sharer_is_asked_again() {
        let socket = crate::bind((Ipv4Addr::LOCALHOST, 0).into(), crate::Language::Zh).unwrap();
        let said: Arc<Mutex<Vec<(u32, Value)>>> = Arc::default();
        let log = said.clone();
        let mut hub = Hub::new(Box::new(move |to, m| log.lock().unwrap().push((to, m["data"].clone()))), socket, 1);
        hub.command(share_state(9, &json!({"share": {"kbps": 8000, "dynamic": false}})));
        let (mut rtc, _) = peer(false);
        let mut api = rtc.sdp_api();
        api.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
        let sdp = api.apply().unwrap().0.to_sdp_string();
        hub.command(command(1, 9, &json!({"k": "watch", "sid": 5, "sdp": sdp})).unwrap());
        // 各种消息里，发给 to 的某一种有几条
        let heard = |to: u32, k: &str| said.lock().unwrap().iter().filter(|(t, d)| *t == to && d["k"] == k).count();
        assert_eq!((heard(9, "watch"), heard(1, "watch-answer")), (1, 1));

        let past = |ago: Duration| Instant::now().checked_sub(ago).unwrap();
        fn up(hub: &mut Hub) -> &mut Stream {
            hub.streams.get_mut(&9).unwrap()
        }
        // 刚断开，马上重新要
        let s = up(&mut hub);
        (s.up.connected, s.up.born, s.viewers[0].has_key) = (true, past(RETRY * 2), true);
        s.up.rtc.disconnect();
        hub.tick();
        assert_eq!(heard(9, "watch"), 2);
        let s = up(&mut hub);
        assert!(s.sid == 2 && s.up.rtc.is_alive() && s.viewers.len() == 1 && !s.viewers[0].has_key);
        // 他还没回应：过一会儿再要，不会每次都要
        hub.tick();
        assert_eq!(heard(9, "watch"), 2);
        up(&mut hub).up.born = past(RETRY * 2);
        hub.tick();
        assert_eq!((heard(9, "watch"), heard(1, "watch-error")), (3, 0));
        // 一直不来
        let s = up(&mut hub);
        (s.up.born, s.lost) = (past(RETRY * 2), Some(past(GIVE_UP * 2)));
        hub.tick();
        assert!(hub.streams.is_empty());
        assert_eq!((heard(9, "watch"), heard(1, "watch-error")), (3, 1));
    }

    /// 声卡比系统时钟快一点点，几个小时后声音和画面仍要对得上。
    #[test]
    fn sound_does_not_drift_away() {
        const HOURS: f64 = 4.0;
        let (start, wall) = (Instant::now(), SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000));
        let secs = Duration::from_secs_f64;
        let mut c = Clock::default();
        // 声音的媒体时间比真实时间快万分之一，第 1 秒起有报告
        let fast = |t: f64| secs(t * 1.0001);
        let (mut sound, mut picture) = (start, start);
        for t in [0.0, 0.5, 1.5, 60.0, HOURS * 3600.0] {
            let report = (t > 1.0).then(|| t - 0.7);
            sound = c.at(start + secs(t), fast(t), report.map(|r| (wall + secs(r), fast(r))));
            picture = c.at(start + secs(t), secs(t), report.map(|r| (wall + secs(r), secs(r))));
            let apart = sound.max(picture) - sound.min(picture);
            assert!(apart < Duration::from_millis(5), "第 {t} 秒差了 {apart:?}");
        }
        assert!((picture - start).as_secs_f64() - HOURS * 3600.0 < 0.01 && sound > start);
    }

    /// 已经结束的连接不能一直到点，否则在收拾掉它之前会空转。
    #[tokio::test]
    async fn a_dead_leg_does_not_keep_the_loop_busy() {
        let socket = crate::bind((Ipv4Addr::LOCALHOST, 0).into(), crate::Language::Zh).unwrap();
        let mut leg = Leg::new(Rtc::new(Instant::now()));
        leg.rtc.disconnect();
        assert!(!leg.drain(&socket, &mut Vec::new()));
        assert!(leg.wake > Instant::now());
    }

    /// 一人共享 60 帧、上限 8 Mbps，三人观看：码率要能升到顶，画面要一帧不少地按时送到。
    #[tokio::test(flavor = "multi_thread", worker_threads = 3)]
    async fn fans_out_a_busy_game() {
        crate::precise_timer();
        const SHARER: u32 = 9;
        let socket = crate::bind((Ipv4Addr::LOCALHOST, 0).into(), crate::Language::Zh).unwrap();
        let port = socket.local_addr().unwrap().port();
        let (tx, rx) = mpsc::unbounded_channel();
        let (said, mut heard) = mpsc::unbounded_channel();
        let tell: Tell = Box::new(move |to, m| said.send((to, m["data"].clone())).unwrap());
        tokio::spawn(Hub::new(tell, socket, port).run(rx));
        assert!(tx.send(share_state(SHARER, &json!({"share": {"kbps": KBPS}}))).is_ok());

        let zero = Instant::now();
        let mut waiting = HashMap::new();
        for id in 1..=3u32 {
            let (mut rtc, socket) = peer(false);
            let mut api = rtc.sdp_api();
            let video = api.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
            api.add_media(MediaKind::Audio, Direction::RecvOnly, None, None, None);
            let (offer, pending) = api.apply().unwrap();
            let data = json!({"k": "watch", "sid": id, "sdp": offer.to_sdp_string()});
            assert!(tx.send(command(id, SHARER, &data).unwrap()).is_ok());
            waiting.insert(id, (rtc, socket, video, pending));
        }
        let seen: HashMap<u32, Seen> = (1..=3).map(|id| (id, Seen::default())).collect();
        let slowest = Slowest::default();
        let (mine, told) = (seen.clone(), slowest.clone());
        tokio::spawn(async move {
            while let Some((to, data)) = heard.recv().await {
                let sdp = data["sdp"].as_str().unwrap_or_default().replace(PLACEHOLDER, "127.0.0.1");
                match data["k"].as_str().unwrap() {
                    "watch-answer" => {
                        let (mut rtc, socket, video, pending) = waiting.remove(&to).unwrap();
                        rtc.sdp_api().accept_answer(pending, SdpAnswer::from_sdp_string(&sdp).unwrap()).unwrap();
                        tokio::spawn(client(rtc, socket, Some(video), None, zero, mine[&to].clone()));
                    }
                    "watch" => {
                        assert_eq!(to, SHARER);
                        let (mut rtc, socket) = peer(true);
                        let answer = rtc.sdp_api().accept_offer(SdpOffer::from_sdp_string(&sdp).unwrap()).unwrap();
                        rtc.bwe().set_bitrate(Bitrate::ZERO, Bitrate::kbps(KBPS * 5 / 4));
                        tokio::spawn(client(rtc, socket, None, Some(told.clone()), zero, Seen::default()));
                        let data = json!({"k": "watch-answer", "sid": data["sid"], "sdp": answer.to_sdp_string()});
                        assert!(tx.send(command(SHARER, SERVER, &data).unwrap()).is_ok());
                    }
                    "audience" => told.store(data["kbps"].as_u64().unwrap(), Ordering::Relaxed),
                    other => panic!("{other}: {data}"),
                }
            }
        });
        for _ in 0..8 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            println!("slowest line {} kbps", slowest.load(Ordering::Relaxed));
        }
        // 前几秒在试探网速，从这里开始算
        seen.values().for_each(|s| s.lock().unwrap().clear());
        tokio::time::sleep(Duration::from_secs(6)).await;
        assert!(slowest.load(Ordering::Relaxed) * 85 / 100 > KBPS * 9 / 10);
        let largest = LARGEST.load(Ordering::Relaxed);
        println!("largest packet {largest}");
        assert!((rate::MAX_PACKET / 2..=rate::MAX_PACKET).contains(&largest));
        for (id, s) in &seen {
            let s = s.lock().unwrap();
            let mut late: Vec<_> = s.iter().map(|f| f.1).collect();
            late.sort();
            let missing = s.windows(2).filter(|w| w[1].0 != w[0].0 + 1).count();
            let (mid, worst) = (late[late.len() / 2], late[late.len() * 99 / 100]);
            println!("viewer {id}: {} frames in 6 s, {missing} gaps, half within {mid:?}, 99% within {worst:?}", s.len());
            assert!(s.len() as u64 > 5 * FPS && missing == 0 && worst < Duration::from_millis(150));
        }
    }
}
