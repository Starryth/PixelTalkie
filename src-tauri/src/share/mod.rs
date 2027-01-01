//! 屏幕共享：抓屏 → 显卡编码一次 → 同一份数据发给每位观众。

mod audio;
mod capture;
mod encoder;
mod gpu;
mod peer;
mod priority;
pub mod sources;

use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
        mpsc::sync_channel,
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use pixeltalkie_core::rate;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, oneshot};

use capture::Capture;
use encoder::Encoder;
use gpu::{Converter, Gpu};
use priority::Raised;
use sources::Target;

const MIN_KBPS: u32 = 500;
/// 录音这么久还没开始，就当作录不到
const SOUND_LIMIT: Duration = Duration::from_secs(3);
/// 完整画面很大，这段时间内最多发一张
const KEY_INTERVAL: Duration = Duration::from_millis(400);
/// 没有新画面时重复上一张，让帧数保持稳定。静止超过 STILL_AFTER 后重复的画面应该很小；
/// 如果平均仍超过 STILL_KBPS，说明这张显卡静止时不省流量，就改成每隔 IDLE_INTERVAL 才重复一张
const STILL_AFTER: Duration = Duration::from_secs(1);
const STILL_KBPS: u32 = 1000;
const IDLE_INTERVAL: Duration = Duration::from_millis(100);
/// 拖动窗口大小时，等它停下来再重新开始；一直在变的话，最多等 RESIZE_LIMIT
const RESIZE_SETTLE: Duration = Duration::from_millis(250);
const RESIZE_LIMIT: Duration = Duration::from_secs(3);
/// 出错后每隔 REOPEN_EVERY 重来一次，连着 REOPEN_TRIES 次都不行才放弃；这么久没再出错就重新数
const REOPEN_EVERY: Duration = Duration::from_millis(500);
const REOPEN_TRIES: u32 = 8;
const REOPEN_CALM: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct VideoFrame {
    data: Arc<[u8]>,
    key: bool,
    at: Instant,
}

#[derive(Clone)]
pub struct AudioFrame {
    data: Arc<[u8]>,
    /// 从共享开始算起的采样数
    samples: u64,
    at: Instant,
}

#[derive(Deserialize, Clone, Copy)]
pub struct Options {
    /// 画面高度上限
    height: u32,
    fps: u32,
    kbps: u32,
    audio: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    width: u32,
    height: u32,
    fps: u32,
    audio: bool,
    encoder: String,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    viewers: usize,
    fps: f32,
    kbps: u32,
    audio_peak: f32,
    width: u32,
    height: u32,
    /// 有观众的线路正堵着
    slow: bool,
}

/// 画面由服务器分发时，服务器在观众里用的编号
const SERVER: u32 = 0;

/// 各线程共用的开关和数据。
pub struct Control {
    stop: AtomicBool,
    want_key: AtomicBool,
    viewers: AtomicUsize,
    /// 选好的码率
    kbps: u32,
    /// 实际要用的码率，见 update
    target_kbps: AtomicU32,
    slow: AtomicBool,
    /// 每位已连接观众的线路是不是正堵着
    lines: Mutex<HashMap<u32, bool>>,
    /// 服务器那边的观众人数、其中最慢的网速（0 表示还不知道或不限制）、有没有人的线路正堵着
    audience: Mutex<(usize, u32, bool)>,
    frames: AtomicU32,
    bytes: AtomicU64,
    peak: AtomicU32,
    size: Mutex<(u32, u32)>,
}

impl Control {
    fn new(kbps: u32) -> Control {
        Control {
            stop: AtomicBool::new(false),
            want_key: AtomicBool::new(false),
            viewers: AtomicUsize::new(0),
            kbps,
            target_kbps: AtomicU32::new(kbps),
            slow: AtomicBool::new(false),
            lines: Mutex::default(),
            audience: Mutex::default(),
            frames: AtomicU32::new(0),
            bytes: AtomicU64::new(0),
            peak: AtomicU32::new(0),
            size: Mutex::default(),
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn audio_peak(&self, v: f32) {
        self.peak.fetch_max((v * 1e6) as u32, Ordering::Relaxed);
    }

    /// 不看网速，一直用选好的码率，有人的线路堵了只提醒。
    fn update(&self, lines: &HashMap<u32, bool>) {
        let (mut viewers, mut kbps) = (lines.len(), self.kbps);
        let mut slow = lines.values().any(|slow| *slow);
        if lines.contains_key(&SERVER) {
            let (count, line, behind) = *self.audience.lock().unwrap();
            viewers = count;
            slow |= behind;
            // 0.9.4 及以前的服务器总是按网速限制转发，超出的它发不动，所以得听它的
            if line > 0 {
                kbps = rate::budget(line).clamp(MIN_KBPS, self.kbps);
            }
        }
        self.target_kbps.store(kbps, Ordering::Relaxed);
        self.viewers.store(viewers, Ordering::Relaxed);
        self.slow.store(slow, Ordering::Relaxed);
    }

    fn viewer_connected(&self, id: u32) {
        let mut l = self.lines.lock().unwrap();
        l.entry(id).or_insert(false);
        self.update(&l);
        self.want_key.store(true, Ordering::Relaxed);
    }

    fn set_line(&self, id: u32, slow: bool) {
        let mut l = self.lines.lock().unwrap();
        if let Some(v) = l.get_mut(&id) {
            *v = slow;
            self.update(&l);
        }
    }

    fn viewer_gone(&self, id: u32) {
        let mut l = self.lines.lock().unwrap();
        l.remove(&id);
        self.update(&l);
    }
}

pub struct Share {
    control: Arc<Control>,
    start: Instant,
    video: broadcast::Sender<VideoFrame>,
    audio: broadcast::Sender<AudioFrame>,
    /// 编号用来区分同一位观众先后两次连接
    peers: Arc<Mutex<HashMap<u32, (u64, oneshot::Sender<()>)>>>,
    serial: AtomicU64,
    pub info: Info,
}

impl Share {
    /// 开始抓屏和编码。`own_sound` 是本软件里负责出声的进程，共享整个屏幕时不录它。
    /// `ended` 在共享意外结束时调用（例如窗口被关掉）。
    pub fn start(target: Target, options: Options, own_sound: u32, ended: impl Fn(String) + Send + 'static) -> Result<Share, String> {
        let options = Options {
            height: options.height.clamp(360, 2160),
            fps: options.fps.clamp(10, 120),
            kbps: options.kbps.clamp(MIN_KBPS, 50_000),
            ..options
        };
        let control = Arc::new(Control::new(options.kbps));
        let (video, _) = broadcast::channel(90);
        let (audio, _) = broadcast::channel(100);
        let start = Instant::now();

        let (ready_tx, ready) = sync_channel(1);
        let (c, tx) = (control.clone(), video.clone());
        std::thread::Builder::new()
            .name("share-video".into())
            .spawn(move || {
                init_thread();
                let _raised = Raised::new(priority::VIDEO);
                let _precise = Precise::new();
                let stage = match Stage::open(target, options) {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok((stage.converter.target, stage.encoder.name.clone())));
                let result = keep_running(stage, target, &c, start, &tx);
                if !c.stopped() {
                    c.stop.store(true, Ordering::Relaxed);
                    let reason = result.err().unwrap_or_else(|| "共享的窗口已关闭".into());
                    log::warn!("共享停了：{reason}");
                    ended(reason);
                }
            })
            .map_err(|e| e.to_string())?;
        let ((width, height), encoder) = ready.recv().map_err(|_| "屏幕共享启动失败".to_string())??;
        *control.size.lock().unwrap() = (width, height);

        let mut sound = false;
        if options.audio {
            let (c, tx) = (control.clone(), audio.clone());
            let scope = target.process().map_or(audio::Scope::Except(own_sound), audio::Scope::Only);
            let (ready_tx, ready) = sync_channel(1);
            std::thread::Builder::new()
                .name("share-audio".into())
                .spawn(move || {
                    let _raised = Raised::new(priority::SOUND);
                    audio::keep_running(&c, scope, start, &tx, ready_tx);
                })
                .map_err(|e| e.to_string())?;
            // 录不到声音也照样共享画面，但要如实告诉大家
            sound = ready.recv_timeout(SOUND_LIMIT).unwrap_or(false);
        }

        let Options { fps, kbps, .. } = options;
        log::info!("开始共享：{width}×{height} {fps} 帧，{kbps} kbps，声音 {sound}，{encoder}");
        let info = Info { width, height, fps, audio: sound, encoder };
        Ok(Share { control, start, video, audio, peers: Arc::default(), serial: AtomicU64::new(0), info })
    }

    pub async fn accept(&self, viewer: u32, offer: &str) -> Result<String, String> {
        self.accept_on(viewer, offer, crate::discovery::interfaces().into_iter().map(|(ip, _)| ip).collect()).await
    }

    async fn accept_on(&self, viewer: u32, offer: &str, addresses: Vec<Ipv4Addr>) -> Result<String, String> {
        if self.control.stopped() {
            return Err("共享已结束".into());
        }
        // 网络端口由建它的那组线程叫醒，所以从建端口起就要在发送专用的线程上
        let net = peer::threads();
        let (offer, kbps) = (offer.to_string(), self.control.kbps);
        let accepting = net.spawn(async move { peer::Peer::accept(&offer, &addresses, kbps).await });
        let (peer, answer) = accepting.await.map_err(|e| e.to_string())??;
        let feeds = peer::Feeds { video: self.video.subscribe(), audio: self.audio.subscribe(), start: self.start };
        let (stop, stopped) = oneshot::channel();
        let serial = self.serial.fetch_add(1, Ordering::Relaxed);
        // 同一个人重新连接时，旧连接的发送端被丢弃，它会自己退出
        self.peers.lock().unwrap().insert(viewer, (serial, stop));
        let (control, peers) = (self.control.clone(), self.peers.clone());
        net.spawn(async move {
            peer.run(viewer, control.clone(), feeds, stopped).await;
            let mut p = peers.lock().unwrap();
            if p.get(&viewer).is_some_and(|(s, _)| *s == serial) {
                p.remove(&viewer);
                control.viewer_gone(viewer);
            }
        });
        Ok(answer)
    }

    pub fn drop_viewer(&self, viewer: u32) {
        if self.peers.lock().unwrap().remove(&viewer).is_some() {
            self.control.viewer_gone(viewer);
        }
    }

    pub fn audience(&self, viewers: usize, kbps: u32, slow: bool) {
        *self.control.audience.lock().unwrap() = (viewers, kbps, slow);
        self.control.update(&self.control.lines.lock().unwrap());
    }

    pub fn running(&self) -> bool {
        !self.control.stopped()
    }

    /// 从上次调用到现在的统计。
    pub fn stats(&self, elapsed: Duration) -> Stats {
        let c = &self.control;
        let secs = elapsed.as_secs_f32().max(0.001);
        let (width, height) = *c.size.lock().unwrap();
        Stats {
            viewers: c.viewers.load(Ordering::Relaxed),
            fps: c.frames.swap(0, Ordering::Relaxed) as f32 / secs,
            kbps: (c.bytes.swap(0, Ordering::Relaxed) as f32 * 8.0 / 1000.0 / secs) as u32,
            audio_peak: c.peak.swap(0, Ordering::Relaxed) as f32 / 1e6,
            width,
            height,
            slow: c.slow.load(Ordering::Relaxed),
        }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Relaxed);
        self.peers.lock().unwrap().clear();
    }
}

/// 共享期间提高系统计时精度，画面才能按时送出。这会让整台电脑更费电，所以停止共享就还原。
struct Precise;

impl Precise {
    fn new() -> Precise {
        unsafe { windows::Win32::Media::timeBeginPeriod(1) };
        Precise
    }
}

impl Drop for Precise {
    fn drop(&mut self) {
        unsafe { windows::Win32::Media::timeEndPeriod(1) };
    }
}

fn init_thread() {
    use windows::Win32::{
        Media::MediaFoundation::{MFStartup, MFSTARTUP_LITE, MF_VERSION},
        System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED},
    };
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
        let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
    }
}

/// 按比例缩小到高度上限以内；不放大。编码器要求偶数，且有最小尺寸。
fn fit((w, h): (u32, u32), max_height: u32) -> (u32, u32) {
    // 竖屏按短边算，否则会被压得太小
    let short = w.min(h).max(1);
    let scale = (max_height as f64 / short as f64).min(1.0).min(4096.0 / w.max(h) as f64);
    let even = |v: u32| ((v as f64 * scale / 2.0).round() as u32 * 2).max(160);
    (even(w), even(h))
}

/// 一直共享到停止或窗口关闭。窗口变了大小，或者中途出错（切换分辨率、休眠唤醒、显卡驱动重置），都从头再开一遍：
/// 出错时显卡设备常常也一起失效了，只换编码器没有用；而画面不动时，只有重新开始抓，系统才会再给一张。
fn keep_running(mut stage: Stage, target: Target, control: &Control, start: Instant, tx: &broadcast::Sender<VideoFrame>) -> Result<(), String> {
    let options = stage.options;
    let (mut failures, mut failed) = (0, Instant::now());
    loop {
        let mut error = match stage.run(control, start, tx) {
            Ok(End::Over) => return Ok(()),
            Ok(End::Resized) => None,
            Err(e) => Some(e),
        };
        // 先放掉旧的：有的显卡能同时开的编码器很少
        drop(stage);
        stage = loop {
            if let Some(e) = error.take() {
                if failed.elapsed() > REOPEN_CALM {
                    failures = 0;
                }
                (failures, failed) = (failures + 1, Instant::now());
                if control.stopped() || target.gone() {
                    return Ok(());
                }
                if failures > REOPEN_TRIES {
                    return Err(e);
                }
                log::warn!("共享出错，第 {failures} 次重新开始：{e}");
                std::thread::sleep(REOPEN_EVERY);
            }
            match Stage::open(target, options) {
                Ok(s) => break s,
                Err(e) => error = Some(e),
            }
        };
        *control.size.lock().unwrap() = stage.converter.target;
        control.want_key.store(true, Ordering::Relaxed);
    }
}

/// 抓屏流水线为什么停下来。
enum End {
    /// 不共享了，或者窗口关了
    Over,
    /// 画面的大小变了
    Resized,
}

/// 抓屏、转换、编码这一整条流水线。
struct Stage {
    capture: Capture,
    converter: Converter,
    encoder: Encoder,
    options: Options,
}

impl Stage {
    fn open(target: Target, options: Options) -> Result<Stage, String> {
        let mut last = "没有找到显卡".to_string();
        for luid in gpu::adapter_order(target.monitor()) {
            match Stage::open_on(luid, target, options) {
                Ok(s) => return Ok(s),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn open_on(luid: gpu::Luid, target: Target, options: Options) -> Result<Stage, String> {
        let gpu = Gpu::new(luid)?;
        let capture = Capture::new(&gpu, target)?;
        let source = capture.size();
        let size = fit(source, options.height);
        let encoder = Encoder::new(&gpu, size, options.fps, options.kbps)?;
        let converter = Converter::new(&gpu, source, size, options.fps)?;
        Ok(Stage { capture, converter, encoder, options })
    }

    fn run(&mut self, control: &Control, start: Instant, tx: &broadcast::Sender<VideoFrame>) -> Result<End, String> {
        // 新画面一到就取，不按固定的节拍去取：屏幕是 165 Hz 时，60 帧的内容到得忽早忽晚，
        // 节拍一旦错开，就会有时一拍来两张、有时一张没有，一直只有 45 帧。
        // next 是按设定帧率算的下一帧时刻，允许提前半帧，平均下来仍不超过设定的帧率
        let interval = Duration::from_secs(1) / self.options.fps;
        let early = interval / 2;
        let mut next = Instant::now();
        let mut have_picture = false;
        let mut changed = false;
        let mut last_push = start;
        let mut last_change = start;
        // 静止时每张重复画面平均多少字节
        let mut still_size = 0f32;
        let still_limit = (STILL_KBPS * 125 / self.options.fps) as f32;
        let mut last_key: Option<Instant> = None;
        // 大小从什么时候开始变的、上次变是什么时候、变成了多少
        let mut resized: Option<(Instant, Instant, (u32, u32))> = None;
        let mut in_flight = 0i32;

        while !control.stopped() {
            if self.capture.closed() {
                return Ok(End::Over);
            }
            #[cfg(test)]
            if tests::BREAK.swap(false, Ordering::Relaxed) {
                return Err("测试用的错误".into());
            }
            let now = Instant::now();

            let due = now + early >= next;
            let steady = still_size < still_limit;
            if due {
                if let Some(frame) = self.capture.latest() {
                    if frame.size == self.converter.source {
                        self.converter.store(&frame.texture);
                        have_picture = true;
                        changed = true;
                        (last_change, still_size) = (now, 0.0);
                        resized = None;
                    }
                }
                let size = self.capture.size();
                if size != self.converter.source {
                    let (since, last, seen) = resized.get_or_insert((now, now, size));
                    if *seen != size {
                        (*last, *seen) = (now, size);
                    }
                    if now - *last > RESIZE_SETTLE || now - *since > RESIZE_LIMIT {
                        return Ok(End::Resized);
                    }
                }
                // 没人看也照常编码
                if have_picture {
                    self.encoder.set_bitrate(control.target_kbps.load(Ordering::Relaxed));
                    let key = control.want_key.load(Ordering::Relaxed) && last_key.is_none_or(|t| now - t > KEY_INTERVAL);
                    // 晚半帧才重复，新画面随后到了也能马上发，不会被挡住
                    let repeat = if steady { now >= next + early } else { now - last_push > IDLE_INTERVAL };
                    if (changed || key || repeat) && self.encoder.wants_input() {
                        let picture = self.converter.convert()?;
                        let time = (now - start).as_micros() as u64;
                        self.encoder.push(&picture, time, key)?;
                        (changed, last_push) = (false, now);
                        next = next.max(now - interval) + interval;
                        in_flight += 1;
                        if key {
                            control.want_key.store(false, Ordering::Relaxed);
                            last_key = Some(now);
                            (last_change, still_size) = (now, 0.0);
                        }
                    }
                }
            }

            for f in self.encoder.pull()? {
                in_flight -= 1;
                control.frames.fetch_add(1, Ordering::Relaxed);
                control.bytes.fetch_add(f.data.len() as u64, Ordering::Relaxed);
                let at = start + Duration::from_micros(f.time_us);
                if at > last_change + STILL_AFTER {
                    still_size += (f.data.len() as f32 - still_size) * 0.05;
                }
                let _ = tx.send(VideoFrame { data: f.data.into(), key: f.key, at });
            }

            // 编码器在忙时勤快点查看，编好立刻发出去；否则睡到该做下一件事的时候，有新画面会提前把我们叫醒
            let soon = Duration::from_millis(1);
            std::thread::park_timeout(if in_flight > 0 || changed {
                soon
            } else if !due {
                (next - early).saturating_duration_since(Instant::now())
            } else if have_picture && steady {
                (next + early).saturating_duration_since(Instant::now()).max(soon)
            } else {
                interval
            });
        }
        Ok(End::Over)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 让抓屏流水线假装出一次错
    pub static BREAK: AtomicBool = AtomicBool::new(false);

    /// 真的抓一个窗口、用显卡编码。窗口开在屏幕外面，看不见也不抢焦点。
    /// 要有显卡编码器，所以平时不跑：cargo test -- --ignored a_still_window
    #[test]
    #[ignore = "要用显卡"]
    fn a_still_window_survives_resizing_and_errors() {
        use windows::{
            core::w,
            Win32::{
                Foundation::HWND,
                UI::{HiDpi::*, WindowsAndMessaging::*},
            },
        };
        fn pump(ms: u64) {
            let until = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < until {
                let mut m = MSG::default();
                unsafe {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let size = |h: HWND, w: i32, t: i32| unsafe { SetWindowPos(h, None, -20_000, -20_000, w, t, SWP_NOACTIVATE | SWP_NOZORDER).unwrap() };
        // 软件本身声明了支持缩放，测试程序没有，不设的话大小会被系统乘上缩放比例
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let h = unsafe {
            CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("STATIC"), w!("静止的窗口"), WS_POPUP, -20_000, -20_000, 800, 600, None, None, None, None).unwrap()
        };
        let _ = unsafe { ShowWindow(h, SW_SHOWNOACTIVATE) };
        pump(300);

        let (said, ended) = std::sync::mpsc::channel();
        let options = Options { height: 1080, fps: 30, kbps: 4000, audio: true };
        let share = Share::start(Target::Window(h.0 as isize), options, 0, move |why| said.send(why).unwrap()).unwrap();
        println!("{}，带声音 {}", share.info.encoder, share.info.audio);
        let mut video = share.video.subscribe();
        // 最近一段时间收到几张、其中几张完整的
        let mut count = |ms| {
            while video.try_recv().is_ok() {}
            pump(ms);
            let (mut all, mut keys) = (0, 0);
            while let Ok(f) = video.try_recv() {
                all += 1;
                keys += f.key as u32;
            }
            (all, keys)
        };
        let now = || *share.control.size.lock().unwrap();
        assert_eq!(now(), (800, 600));
        pump(500);
        let (all, _) = count(1000);
        assert!(all >= 5, "静止时也要一直有画面，只有 {all} 张");

        // 画面不动，只改一次大小
        for (w, t) in [(1000, 700), (640, 480)] {
            size(h, w, t);
            let (all, keys) = count(2000);
            println!("改成 {w}×{t}：{all} 张，完整的 {keys} 张，现在 {:?}", now());
            assert!(now() == (w as u32, t as u32) && all >= 5 && keys >= 1);
        }

        // 一直拖着边框：不能每 250 毫秒就重新开始一次
        let (mut seen, mut last) = (0, now());
        for i in 0..40 {
            size(h, 640 + i * 8, 480 + i * 4);
            pump(60);
            if now() != last {
                (seen, last) = (seen + 1, now());
            }
        }
        let (all, _) = count(2000);
        println!("拖动时重新开始了 {seen} 次，停下后 {all} 张，{:?}", now());
        assert!(seen <= 1 && now() == (640 + 39 * 8, 480 + 39 * 4) && all >= 5);

        // 中途出错
        BREAK.store(true, Ordering::Relaxed);
        let (all, keys) = count(3000);
        println!("出错之后：{all} 张，完整的 {keys} 张");
        assert!(!BREAK.load(Ordering::Relaxed) && share.running() && all >= 5 && keys >= 1);

        unsafe { DestroyWindow(h).unwrap() };
        pump(1000);
        assert_eq!(ended.try_recv().unwrap(), "共享的窗口已关闭");
        assert!(!share.running());
    }

    #[test]
    fn fits_without_upscaling() {
        assert_eq!(fit((1920, 1080), 1080), (1920, 1080));
        assert_eq!(fit((2560, 1440), 1080), (1920, 1080));
        assert_eq!(fit((2560, 1600), 1080), (1728, 1080));
        assert_eq!(fit((801, 601), 1080), (802, 602));
        assert_eq!(fit((1080, 1920), 720), (720, 1280));
        assert_eq!(fit((130, 90), 1080), (160, 160));
    }

    fn target(c: &Control) -> u32 {
        c.target_kbps.load(Ordering::Relaxed)
    }

    #[test]
    fn viewers_do_not_change_the_bitrate() {
        let c = Control::new(8000);
        c.viewer_connected(1);
        c.viewer_connected(2);
        c.set_line(2, true);
        assert_eq!((c.viewers.load(Ordering::Relaxed), target(&c)), (2, 8000));
        c.viewer_gone(2);
        // 已离开的观众迟到的消息不能把他算回来
        c.set_line(2, true);
        assert_eq!((c.viewers.load(Ordering::Relaxed), c.slow.load(Ordering::Relaxed)), (1, false));
        assert_eq!(target(&c), 8000);
    }

    #[test]
    fn a_server_reports_its_own_viewers() {
        let c = Control::new(8000);
        *c.audience.lock().unwrap() = (3, 0, true);
        c.viewer_connected(SERVER);
        assert_eq!((c.viewers.load(Ordering::Relaxed), target(&c)), (3, 8000));
        assert!(c.slow.load(Ordering::Relaxed));
        c.viewer_gone(SERVER);
        assert_eq!((c.viewers.load(Ordering::Relaxed), target(&c)), (0, 8000));
        assert!(!c.slow.load(Ordering::Relaxed));
    }

    #[test]
    fn only_an_old_server_limits_the_bitrate() {
        let c = Control::new(8000);
        // 还没连上服务器时，它说的不算
        *c.audience.lock().unwrap() = (1, 4000, false);
        c.viewer_connected(1);
        assert_eq!(target(&c), 8000);
        c.viewer_connected(SERVER);
        assert_eq!(target(&c), rate::budget(4000));
        for (line, kbps) in [(100, MIN_KBPS), (50_000, 8000), (0, 8000)] {
            *c.audience.lock().unwrap() = (1, line, false);
            c.set_line(SERVER, false);
            assert_eq!(target(&c), kbps);
        }
    }

    #[test]
    fn tells_when_a_line_is_slow() {
        let c = Control::new(8000);
        let slow = || c.slow.load(Ordering::Relaxed);
        c.viewer_connected(1);
        c.viewer_connected(2);
        assert!(!slow());
        c.set_line(2, true);
        c.set_line(1, false);
        assert!(slow());
        c.set_line(2, false);
        assert!(!slow());
        c.set_line(2, true);
        c.viewer_gone(2);
        assert!(!slow());
    }

    #[tokio::test]
    async fn viewers_leave_when_told() {
        use str0m::{
            media::{Direction, MediaKind},
            Rtc,
        };
        let ((video, _), (audio, _)) = (broadcast::channel(1), broadcast::channel(1));
        let info = Info { width: 0, height: 0, fps: 60, audio: false, encoder: String::new() };
        let control = Arc::new(Control::new(8000));
        let share = Share { control, start: Instant::now(), video: video.clone(), audio, peers: Arc::default(), serial: AtomicU64::new(0), info };
        let accept = |viewer| {
            let mut rtc = Rtc::new(Instant::now());
            let mut api = rtc.sdp_api();
            api.add_media(MediaKind::Video, Direction::RecvOnly, None, None, None);
            let offer = api.apply().unwrap().0.to_sdp_string();
            let share = &share;
            async move { share.accept_on(viewer, &offer, vec![Ipv4Addr::LOCALHOST]).await.unwrap() }
        };
        // 每条连接订阅一份画面。等的时候故意堵住当前线程：连接在自己的线程上，照样能退出
        let wait = |n| {
            let since = Instant::now();
            while video.receiver_count() != n {
                assert!(since.elapsed() < Duration::from_secs(5), "还有 {} 条连接", video.receiver_count());
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        accept(1).await;
        accept(2).await;
        assert_eq!(video.receiver_count(), 2);
        // 重新连接时顶掉旧的
        accept(1).await;
        wait(2);
        share.drop_viewer(1);
        wait(1);
        drop(share);
        wait(0);
    }

    /// 旧版界面还会多传一项 dynamic
    #[test]
    fn options_ignore_what_they_do_not_know() {
        let o: Options = serde_json::from_str(r#"{"height":1080,"fps":60,"kbps":8000,"dynamic":true,"audio":true}"#).unwrap();
        assert_eq!((o.height, o.fps, o.kbps, o.audio), (1080, 60, 8000, true));
    }
}
