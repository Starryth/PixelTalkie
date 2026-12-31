//! 共享画面的码率该用多少。
//!
//! WebRTC 自带的网速估算把“延迟忽高忽低”也当成拥堵，在虚拟局域网和无线网上常常误判，
//! 明明够宽的线路会被压到一两兆，线路堵过一下也要二十多秒才升得回来。
//! 所以它说变慢时要有旁证（丢包，或者延迟持续变长）才信；没有旁证就把它拨回去。

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// 估算变低的同时丢包超过前一个数，或者单凭丢包超过后一个数，就算堵
const LOSS: f32 = 0.04;
const HEAVY_LOSS: f32 = 0.12;
/// 往返延迟比平时长这么多（毫秒），说明数据在路上排队，也算堵
const QUEUE: f64 = 70.0;
/// “平时的延迟”取最近这段时间里最短的
const RTT_WINDOW: Duration = Duration::from_secs(20);
/// 堵的时候，降到实际送达速率的这么多
const BACK_OFF: f64 = 0.85;
/// 降了之后等这么久再判断。统计的是最近一秒，太早看到的还是降之前的情况
const SETTLE: Duration = Duration::from_millis(1300);
/// 刚连上时由 WebRTC 自己探测，它的探测很快
const START: Duration = Duration::from_secs(2);
/// 堵过之后等多久再试着往上升。升了又堵就加倍，免得在本来就窄的线路上反复卡顿
const WAIT: Duration = Duration::from_secs(3);
const MAX_WAIT: Duration = Duration::from_secs(48);
/// 排的队散了以后，先回到上次量到的宽度的这么多
const SAFE: f64 = 0.93;
/// 超出量到的宽度时小步试探；超出这么多还没事，说明线路变宽了，改成大步
const PROBE: f64 = 1.12;
const WIDER: f64 = 1.2;
const STRIDE: f64 = 1.6;
const STEP_EVERY: Duration = Duration::from_secs(1);
/// 两次拨回之间至少隔这么久
const PATIENCE: Duration = Duration::from_millis(250);
/// 再窄也按这么宽来发
const FLOOR: u32 = 700;

/// 起步时假定的宽度
const START_KBPS: u32 = 5000;
/// 随画面一起发的电脑声音
pub const AUDIO_KBPS: u32 = 128;
/// 隔这么久统计一次，要交给 WebRTC
pub const STATS_EVERY: Duration = Duration::from_millis(250);

/// 画面的码率 → 线路要有多宽才够用。留出声音和重传的余量，和 budget 互逆。
pub fn need(kbps: u32) -> u32 {
    ((kbps + AUDIO_KBPS) as u64 * 100 / 85) as u32 + 1
}

/// 线路的宽度 → 画面能用的码率。
pub fn budget(line: u32) -> u32 {
    (line as u64 * 85 / 100).saturating_sub(AUDIO_KBPS as u64) as u32
}

fn part(kbps: u32, of: f64) -> u32 {
    (kbps as f64 * of) as u32
}

/// 管一条连接。单位都是 kbps。
pub struct Governor {
    /// 有这么宽就足够了
    need: u32,
    /// 固定码率：不管线路怎样都按 need 发
    fixed: bool,
    level: u32,
    estimate: u32,
    /// 第一次有估算的时间
    born: Option<Instant>,
    /// 估算上次低于 level 的时间
    dipped: Option<Instant>,
    /// 平滑后的延迟；前后两段时间里最短的延迟。毫秒
    rtt: Option<f64>,
    shortest: [f64; 2],
    since: Option<Instant>,
    /// 上次降、升、拨回的时间
    cut: Option<Instant>,
    raised: Option<Instant>,
    corrected: Option<Instant>,
    /// 上次堵的时候量到的宽度
    width: Option<u32>,
    wait: Duration,
    congested: bool,
    /// 最近一秒里各个时刻的累计发送字节数
    sent: VecDeque<(Instant, u64)>,
}

impl Governor {
    /// kbps 是画面的码率：固定码率时就是它，动态码率时是上限。
    pub fn new(kbps: u32, fixed: bool) -> Governor {
        let need = need(kbps);
        let start = if fixed { need } else { START_KBPS.min(need) };
        Governor {
            need,
            fixed,
            level: start,
            estimate: start,
            born: None,
            dipped: None,
            rtt: None,
            shortest: [f64::MAX; 2],
            since: None,
            cut: None,
            raised: None,
            corrected: None,
            width: None,
            wait: WAIT,
            congested: false,
            sent: VecDeque::new(),
        }
    }

    /// 现在可以按多宽的线路来发。
    pub fn level(&self) -> u32 {
        self.level
    }

    /// 希望 WebRTC 自己去探测的宽度。拨过一次之后改由这里决定什么时候升，就不要它探测了。
    pub fn wish(&self) -> u32 {
        if self.fixed || self.corrected.is_some() || self.cut.is_some() {
            1
        } else {
            self.need + self.need / 20
        }
    }

    /// 线路正堵着。固定码率时不会因此降低，但可以提醒一下。
    pub fn congested(&self) -> bool {
        self.congested
    }

    /// WebRTC 给出了新的估算。返回 Some 时，要按 wish 重设它想探测的宽度，再把它的估算拨到这个值。
    pub fn estimate(&mut self, now: Instant, kbps: u32) -> Option<u32> {
        let born = *self.born.get_or_insert(now);
        self.estimate = kbps;
        if !self.fixed && self.cut.is_none() && now - born < START {
            self.level = self.level.max(kbps.min(self.need));
        }
        if kbps < self.level {
            self.dipped = Some(now);
        }
        self.correct(now)
    }

    /// 定期告诉它：最近一秒的丢包率、往返延迟、累计发送的字节数。返回值同上。
    pub fn network(&mut self, now: Instant, loss: Option<f32>, rtt: Option<Duration>, bytes: u64) -> Option<u32> {
        let sent = self.speed(now, bytes);
        let since = |t: Option<Instant>| t.map_or(Duration::MAX, |t| now - t);
        let loss = loss.unwrap_or(0.0);
        let mut queued = false;
        if let Some(ms) = rtt.map(|r| r.as_secs_f64() * 1000.0) {
            if since(self.since) > RTT_WINDOW {
                self.shortest = [ms, self.shortest[0]];
                self.since = Some(now);
            }
            self.shortest[0] = self.shortest[0].min(ms);
            let smooth = self.rtt.map_or(ms, |r| r + (ms - r) * 0.3);
            self.rtt = Some(smooth);
            queued = smooth > self.shortest[0].min(self.shortest[1]) + QUEUE;
        }
        let dipped = since(self.dipped) < Duration::from_secs(1);
        self.congested = queued || loss > HEAVY_LOSS || (dipped && loss > LOSS);
        if self.fixed || self.born.is_none() || since(self.cut) < SETTLE || sent == 0 {
            return self.correct(now);
        }
        if self.congested {
            // 刚试着超出就又堵了，说明线路就这么宽，下次多等一会儿
            if self.raised.take().is_some() {
                self.wait = (self.wait * 2).min(MAX_WAIT);
            }
            let arrived = part(sent, 1.0 - loss as f64);
            self.width = Some(arrived);
            self.level = self.level.min(part(arrived, BACK_OFF)).max(FLOOR);
            self.cut = Some(now);
            self.rtt = None;
            self.estimate = self.level;
            return Some(self.level);
        }
        if self.level < self.need {
            self.climb(now);
        } else if since(self.raised) > MAX_WAIT {
            // 在最高处一直没事，之前的教训就不算数了
            self.wait = WAIT;
        }
        self.correct(now)
    }

    fn speed(&mut self, now: Instant, bytes: u64) -> u32 {
        while self.sent.front().is_some_and(|(t, _)| now - *t > Duration::from_millis(1100)) {
            self.sent.pop_front();
        }
        self.sent.push_back((now, bytes));
        let (t, first) = self.sent[0];
        let ms = (now - t).as_millis().max(1) as u64;
        (bytes.saturating_sub(first) * 8 / ms) as u32
    }

    fn climb(&mut self, now: Instant) {
        let passed = |t: Option<Instant>, d: Duration| t.is_none_or(|t| now - t > d);
        if !passed(self.born, START) || !passed(self.raised, STEP_EVERY) {
            return;
        }
        let next = match self.width {
            Some(w) if self.level < part(w, SAFE) => {
                self.level = part(w, SAFE).min(self.need);
                return;
            }
            Some(w) if self.level < part(w, WIDER) => {
                if !passed(self.cut, self.wait) {
                    return;
                }
                part(self.level, PROBE)
            }
            _ => {
                (self.width, self.wait) = (None, WAIT);
                part(self.level, STRIDE)
            }
        };
        self.level = next.min(self.need);
        self.raised = Some(now);
    }

    fn correct(&mut self, now: Instant) -> Option<u32> {
        if self.estimate >= self.level || self.corrected.is_some_and(|t| now - t < PATIENCE) {
            return None;
        }
        self.corrected = Some(now);
        self.estimate = self.level;
        Some(self.level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一条假线路：发得比它宽就先排队再丢包。返回第 seconds 秒时的 level。
    fn drive(g: &mut Governor, t: &mut Instant, bytes: &mut u64, width: u32, seconds: u32, jitter: bool) -> u32 {
        for i in 0..seconds * 4 {
            *t += STATS_EVERY;
            let send = g.level();
            *bytes += send as u64 * 250 / 8;
            let over = send > width;
            // 抖动时 WebRTC 会误报变慢
            if over || jitter {
                g.estimate(*t, send * 7 / 10);
            }
            let loss = if over { 1.0 - width as f32 / send as f32 } else { 0.0 };
            let rtt = if over { 250 } else { 40 + if jitter { (i as u64 * 37) % 60 } else { 0 } };
            g.network(*t, Some(loss), Some(Duration::from_millis(rtt)), *bytes);
        }
        g.level()
    }

    fn connected(kbps: u32, fixed: bool) -> (Governor, Instant, u64) {
        let (mut g, t) = (Governor::new(kbps, fixed), Instant::now());
        g.estimate(t, 5000);
        g.estimate(t + Duration::from_millis(500), 40_000);
        (g, t + Duration::from_millis(500), 0)
    }

    #[test]
    fn need_and_budget_agree() {
        for kbps in [500, 5000, 10_000, 50_000] {
            assert!((kbps..kbps + 3).contains(&budget(need(kbps))));
        }
    }

    #[test]
    fn jitter_alone_changes_nothing() {
        let (mut g, mut t, mut b) = connected(10_000, false);
        assert_eq!(drive(&mut g, &mut t, &mut b, 30_000, 30, true), need(10_000));
        assert!(!g.congested());
    }

    #[test]
    fn follows_a_narrow_line_and_comes_back() {
        let (mut g, mut t, mut b) = connected(10_000, false);
        drive(&mut g, &mut t, &mut b, 30_000, 5, false);
        let narrow = drive(&mut g, &mut t, &mut b, 4000, 20, false);
        assert!((3000..4600).contains(&narrow), "{narrow}");
        assert_eq!(drive(&mut g, &mut t, &mut b, 30_000, 60, false), need(10_000));
    }

    #[test]
    fn a_fixed_rate_stays_but_reports_trouble() {
        let (mut g, mut t, mut b) = connected(10_000, true);
        assert_eq!(drive(&mut g, &mut t, &mut b, 4000, 10, false), need(10_000));
        assert!(g.congested());
        assert_eq!(g.wish(), 1);
    }
}
