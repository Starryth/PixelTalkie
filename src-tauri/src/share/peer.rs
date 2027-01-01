//! 一位观众对应一条标准 WebRTC 连接。画面已经编好了，这里只负责打包、加密、发送，
//! 所以多一位观众几乎不增加显卡负担。

use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::{atomic::Ordering, Arc, OnceLock},
    time::{Duration, Instant},
};

use pixeltalkie_core::rate::{self, Governor, KeyGate};
use str0m::{
    bwe::{Bitrate, BweKind},
    change::SdpOffer,
    format::Codec,
    media::{Frequency, MediaKind, MediaTime, Mid},
    net::{Protocol, Receive},
    Candidate, Event, IceConnectionState, Input, Output, Rtc,
};
use tokio::{
    net::UdpSocket,
    runtime::{Builder, Handle, Runtime},
    sync::{broadcast, mpsc, oneshot},
};

use super::{
    priority::{self, Raised},
    AudioFrame, Control, VideoFrame,
};

/// 连不上就放弃的时间
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub struct Peer {
    rtc: Rtc,
    /// 不让 WebRTC 的网速误判拖慢发送，并看出线路是不是堵了
    governor: Governor,
    sockets: Vec<Arc<UdpSocket>>,
    video: Option<Mid>,
    audio: Option<Mid>,
    connected: bool,
    /// 还没收到完整画面之前，后续的增量画面没法解码，不发
    has_key: bool,
    /// 他要完整画面时，什么时候给
    gate: KeyGate,
}

pub struct Feeds {
    pub video: broadcast::Receiver<VideoFrame>,
    pub audio: broadcast::Receiver<AudioFrame>,
    pub start: Instant,
}

/// 收发网络数据专用的线程，优先级和抓屏一样高，不跟软件里的其他事情挤在一起。
/// 第一次有人看时才建，之后和软件同寿：在异步代码里销毁它会崩溃，而闲着不占处理器。
pub fn threads() -> Handle {
    static THREADS: OnceLock<Option<Runtime>> = OnceLock::new();
    let own = THREADS.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("share-net")
            // 线程不会结束，也就不用还原
            .on_thread_start(|| std::mem::forget(Raised::new(priority::VIDEO)))
            .enable_all()
            .build()
            .inspect_err(|e| log::warn!("发送专用的线程启动失败，改用普通线程：{e}"))
            .ok()
    });
    own.as_ref().map_or_else(Handle::current, |r| r.handle().clone())
}

/// 时间已经到了就不能再睡：tokio 的定时器会凑成整毫秒，而 str0m 每发一个包就要求立刻再叫它一次，
/// 照着睡的话一秒最多发一千个包，线路再宽也只有 8 Mbps 左右。
async fn until(t: Instant) {
    if t > Instant::now() {
        tokio::time::sleep_until(t.into()).await;
    }
}

impl Peer {
    /// 处理观众发来的连接请求，返回应答。kbps 是画面的码率，不管线路怎样都按它发。
    pub async fn accept(offer: &str, addresses: &[Ipv4Addr], kbps: u32) -> Result<(Peer, String), String> {
        let offer = SdpOffer::from_sdp_string(offer).map_err(|e| format!("连接请求无效：{e}"))?;
        let governor = Governor::new(kbps, true);
        let mut rtc = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_h264(true)
            .enable_bwe(Some(Bitrate::kbps(governor.level() as u64)))
            // 要最新的估算，平滑交给 governor
            .set_bwe_smoothing(false)
            .set_stats_interval(Some(rate::STATS_EVERY))
            .set_mtu(rate::MTU)
            .build(Instant::now());
        // 每个本机地址单独绑一个端口，这样才知道数据是从哪张网卡进来的
        let mut sockets = Vec::new();
        for ip in addresses {
            let Ok(s) = UdpSocket::bind((*ip, 0)).await else { continue };
            let Ok(addr) = s.local_addr() else { continue };
            if let Ok(c) = Candidate::host(addr, "udp") {
                rtc.add_local_candidate(c);
                sockets.push(Arc::new(s));
            }
        }
        if sockets.is_empty() {
            return Err("没有可用的网络".into());
        }
        let answer = rtc.sdp_api().accept_offer(offer).map_err(|e| format!("无法建立连接：{e}"))?;
        rtc.bwe().set_bitrate(Bitrate::ZERO, Bitrate::kbps(governor.wish() as u64));
        Ok((Peer { rtc, governor, sockets, video: None, audio: None, connected: false, has_key: false, gate: KeyGate::default() }, answer.to_sdp_string()))
    }

    /// 一直运行到观众离开、共享结束或连接断开。
    pub async fn run(mut self, id: u32, control: Arc<Control>, mut feeds: Feeds, mut stop: oneshot::Receiver<()>) {
        let (net_tx, mut net) = mpsc::channel::<(Vec<u8>, SocketAddr, SocketAddr)>(512);
        let readers: Vec<_> = self
            .sockets
            .iter()
            .map(|s| {
                let (s, tx) = (s.clone(), net_tx.clone());
                tokio::spawn(async move {
                    let Ok(local) = s.local_addr() else { return };
                    let mut buf = vec![0u8; 2048];
                    loop {
                        match s.recv_from(&mut buf).await {
                            Ok((n, from)) => {
                                if tx.send((buf[..n].to_vec(), from, local)).await.is_err() {
                                    return;
                                }
                            }
                            // Windows 会把“对方端口没开”当成接收错误，忽略即可
                            Err(_) => tokio::time::sleep(Duration::from_millis(5)).await,
                        }
                    }
                })
            })
            .collect();

        let born = Instant::now();
        loop {
            let Some(wake) = self.drain(id, &control) else { break };
            if !self.connected && born.elapsed() > CONNECT_TIMEOUT {
                break;
            }
            if self.gate.due(Instant::now(), self.governor.congested()) {
                control.want_key.store(true, Ordering::Relaxed);
            }
            let wake = wake.min(Instant::now() + Duration::from_millis(200));
            let ok = tokio::select! {
                _ = &mut stop => break,
                Some((data, from, to)) = net.recv() => match Receive::new(Protocol::Udp, from, to, &data) {
                    Ok(r) => self.rtc.handle_input(Input::Receive(Instant::now(), r)).is_ok(),
                    Err(_) => true,
                },
                frame = feeds.video.recv() => match frame {
                    Ok(f) => { self.send_video(&f, feeds.start); true }
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        // 跟不上时中间的画面已经丢了，要一张完整的重新开始
                        self.has_key = false;
                        self.gate.want();
                        true
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                Ok(f) = feeds.audio.recv() => { self.send_audio(&f); true }
                _ = until(wake) => self.rtc.handle_input(Input::Timeout(Instant::now())).is_ok(),
            };
            if !ok {
                break;
            }
        }
        self.rtc.disconnect();
        for r in readers {
            r.abort();
        }
    }

    /// 把积累的输出都发出去，返回下次需要处理的时间；连接断开时返回 None。
    fn drain(&mut self, id: u32, control: &Control) -> Option<Instant> {
        loop {
            if !self.rtc.is_alive() {
                return None;
            }
            match self.rtc.poll_output() {
                Ok(Output::Timeout(t)) => return Some(t),
                Ok(Output::Transmit(t)) => {
                    if let Some(s) = self.sockets.iter().find(|s| s.local_addr().is_ok_and(|a| a == t.source)) {
                        // 发送缓冲满了就丢，丢包重传会补上
                        let _ = s.try_send_to(&t.contents, t.destination);
                    }
                }
                Ok(Output::Event(e)) => match e {
                    Event::Connected => {
                        self.connected = true;
                        control.viewer_connected(id);
                    }
                    Event::IceConnectionStateChange(IceConnectionState::Disconnected) => return None,
                    Event::MediaAdded(m) => match m.kind {
                        MediaKind::Video => self.video = Some(m.mid),
                        MediaKind::Audio => self.audio = Some(m.mid),
                    },
                    Event::KeyframeRequest(_) => self.gate.want(),
                    Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. }) => {
                        let reset = self.governor.estimate(Instant::now(), (estimate.as_u64() / 1000) as u32);
                        self.steer(id, control, reset);
                    }
                    Event::PeerStats(p) => {
                        let reset = self.governor.network(Instant::now(), p.egress_loss_fraction, p.rtt, p.peer_bytes_tx);
                        self.steer(id, control, reset);
                    }
                    _ => {}
                },
                Err(e) => {
                    log::warn!("观众 {id} 的连接出错：{e}");
                    return None;
                }
            }
        }
    }

    /// 发送的快慢由 WebRTC 自己的估算决定，所以 governor 不认同它时要把它也拨过来。
    fn steer(&mut self, id: u32, control: &Control, reset: Option<u32>) {
        if let Some(kbps) = reset {
            let mut bwe = self.rtc.bwe();
            bwe.set_bitrate(Bitrate::ZERO, Bitrate::kbps(self.governor.wish() as u64));
            bwe.reset(Bitrate::kbps(kbps as u64));
        }
        control.set_line(id, self.governor.congested());
    }

    fn send_video(&mut self, f: &VideoFrame, start: Instant) {
        if !self.connected || !(self.has_key || f.key) {
            return;
        }
        let Some(w) = self.video.and_then(|m| self.rtc.writer(m)) else { return };
        let Some(pt) = w
            .payload_params()
            .filter(|p| p.spec().codec == Codec::H264 && p.spec().format.packetization_mode == Some(1))
            // 我们编的是 High 规格，优先选声明支持它的
            .max_by_key(|p| p.spec().format.profile_level_id.is_some_and(|l| l >> 16 == 0x64))
            .map(|p| p.pt())
        else {
            return;
        };
        let us = f.at.saturating_duration_since(start).as_micros() as u64;
        if w.write(pt, f.at, MediaTime::from_90khz(us * 9 / 100), f.data.clone()).is_ok() {
            self.has_key = true;
        }
    }

    fn send_audio(&mut self, f: &AudioFrame) {
        if !self.connected {
            return;
        }
        let Some(w) = self.audio.and_then(|m| self.rtc.writer(m)) else { return };
        let Some(pt) = w.payload_params().find(|p| p.spec().codec == Codec::Opus).map(|p| p.pt()) else { return };
        let _ = w.write(pt, f.at, MediaTime::new(f.samples, Frequency::FORTY_EIGHT_KHZ), f.data.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use str0m::{change::SdpAnswer, media::Direction};

    /// 真的连上、发几张大画面，每个包都要装得进组网软件底下的隧道。
    #[tokio::test]
    async fn packets_fit_through_a_tunnel() {
        const FRAMES: usize = 30;
        let control = Arc::new(Control::new(10_000));
        let ((video, _), (audio, _)) = (broadcast::channel(90), broadcast::channel(1));
        let start = Instant::now();
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let here = socket.local_addr().unwrap();
        let mut rtc = Rtc::builder().clear_codecs().enable_opus(true, false).enable_h264(true).build(start);
        rtc.add_local_candidate(Candidate::host(here, "udp").unwrap());
        let mut api = rtc.sdp_api();
        api.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
        let (offer, pending) = api.apply().unwrap();
        let (peer, answer) = Peer::accept(&offer.to_sdp_string(), &[Ipv4Addr::LOCALHOST], 10_000).await.unwrap();
        rtc.sdp_api().accept_answer(pending, SdpAnswer::from_sdp_string(&answer).unwrap()).unwrap();
        let feeds = Feeds { video: video.subscribe(), audio: audio.subscribe(), start };
        let (_stop, stopped) = oneshot::channel();
        tokio::spawn(peer.run(1, control.clone(), feeds, stopped));

        let (mut packets, mut largest, mut seen, mut connected) = (0, 0, 0, false);
        let mut buf = vec![0u8; 2048];
        let mut frames = tokio::time::interval(Duration::from_millis(16));
        while seen < FRAMES {
            assert!(start.elapsed() < Duration::from_secs(10), "只收到 {seen} 张");
            let wake = loop {
                match rtc.poll_output().unwrap() {
                    Output::Timeout(t) => break t,
                    Output::Transmit(t) => drop(socket.try_send_to(&t.contents, t.destination)),
                    Output::Event(Event::Connected) => connected = true,
                    Output::Event(Event::MediaData(_)) => seen += 1,
                    _ => {}
                }
            };
            tokio::select! {
                r = socket.recv_from(&mut buf) => {
                    let Ok((n, from)) = r else { continue };
                    (packets, largest) = (packets + 1, largest.max(n));
                    // 时不时丢一个，重传的包会大一点，也要量到
                    if !connected || packets % 40 != 0 {
                        let r = Receive::new(Protocol::Udp, from, here, &buf[..n]).unwrap();
                        rtc.handle_input(Input::Receive(Instant::now(), r)).unwrap();
                    }
                }
                _ = until(wake) => rtc.handle_input(Input::Timeout(Instant::now())).unwrap(),
                _ = frames.tick(), if connected => {
                    let mut data = vec![0, 0, 0, 1, 0x67, 0x64, 0x80, 0x33, 0xAC, 0, 0, 0, 1, 0x68, 0xEE, 0x3C, 0xB0, 0, 0, 0, 1, 0x65];
                    data.resize(20_000, 0xAB);
                    let _ = video.send(VideoFrame { data: data.into(), key: true, at: Instant::now() });
                }
            }
        }
        println!("{packets} packets, largest {largest}");
        assert!(packets > FRAMES * 20 && largest <= rate::MAX_PACKET, "{packets} 个包，最大 {largest}");
    }
}
