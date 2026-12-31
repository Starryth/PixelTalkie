//! 日志文件：出了问题时，靠它看清当时发生了什么。软件和服务端都用它。
//! 会被发给别人看，所以不写昵称、密码和聊天内容；IP 和用户文件夹在写入前遮掉，这样报错里带着的也不会漏出去。

use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

use log::{Level, LevelFilter, Log, Metadata, Record};
use time::{OffsetDateTime, UtcOffset};

/// 一个文件最多这么大，写满就改名留作上一份，再开一个新的
const MAX_FILE: u64 = 1 << 20;
/// 一条最多这么长
const MAX_LINE: usize = 2000;

struct Journal {
    path: PathBuf,
    offset: UtcOffset,
    home: Option<String>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    file: Option<File>,
    size: u64,
    last: String,
    repeats: u32,
}

static JOURNAL: OnceLock<Journal> = OnceLock::new();

/// 开始记日志。要在开别的线程之前调用，否则有的系统问不出时区，只能用标准时间。
pub fn start(path: PathBuf) {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    let file = OpenOptions::new().create(true).append(true).open(&path).ok();
    let size = file.as_ref().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
    let home = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).ok().filter(|h| h.len() > 3);
    let journal = Journal {
        path,
        offset: UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC),
        home,
        state: Mutex::new(State { file, size, ..State::default() }),
    };
    if JOURNAL.set(journal).is_err() {
        return;
    }
    if log::set_logger(JOURNAL.get().expect("just set")).is_ok() {
        log::set_max_level(LevelFilter::Info);
    }
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("程序内部出错（线程 {}）：{info}", std::thread::current().name().unwrap_or("未命名"));
        usual(info);
    }));
}

/// 上一份和现在这份的全部内容。
pub fn read() -> String {
    let Some(j) = JOURNAL.get() else { return String::new() };
    let _state = j.state.lock().unwrap_or_else(|e| e.into_inner());
    [previous(&j.path), j.path.clone()].iter().filter_map(|p| fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).collect()
}

/// 现在的时间，形如 20261231-001233，用在文件名里。
pub fn stamp() -> String {
    let t = now(JOURNAL.get().map_or(UtcOffset::UTC, |j| j.offset));
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.year(), t.month() as u8, t.day(), t.hour(), t.minute(), t.second())
}

fn now(offset: UtcOffset) -> OffsetDateTime {
    OffsetDateTime::now_utc().to_offset(offset)
}

fn previous(path: &Path) -> PathBuf {
    path.with_extension("old.log")
}

impl Log for Journal {
    fn enabled(&self, m: &Metadata) -> bool {
        // 别人的库平时话很多，只要它们的警告
        m.level() <= if m.target().starts_with("pixeltalkie") { Level::Info } else { Level::Warn }
    }

    fn log(&self, r: &Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let level = match r.level() {
            Level::Error => "错误",
            Level::Warn => "警告",
            _ => "信息",
        };
        // 自己的只写模块名，别人的写全
        let from = match r.target() {
            "pixeltalkie" | "pixeltalkie_server" => "main",
            t if t.starts_with("pixeltalkie") => t.rsplit("::").next().unwrap_or(t),
            t => t,
        };
        let mut said = clean(&r.args().to_string(), self.home.as_deref());
        if let Some((end, _)) = said.char_indices().nth(MAX_LINE) {
            said.truncate(end);
            said.push('…');
        }
        let line = format!("{level} [{from}] {}", said.replace('\n', "\n    "));
        // 写日志的时候出错的话，锁会带着“中毒”标记，照样能用
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.last == line {
            state.repeats += 1;
            return;
        }
        if state.repeats > 0 {
            let again = format!("信息 [日志] 上一条又出现了 {} 次", state.repeats);
            self.write(&mut state, &again);
        }
        self.write(&mut state, &line);
        state.last = line;
        state.repeats = 0;
    }

    fn flush(&self) {}
}

impl Journal {
    fn write(&self, state: &mut State, line: &str) {
        let t = now(self.offset);
        let text = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {line}\n",
            t.year(),
            t.month() as u8,
            t.day(),
            t.hour(),
            t.minute(),
            t.second(),
            t.millisecond()
        );
        if state.size + text.len() as u64 > MAX_FILE {
            // 先关掉，Windows 上开着的文件不能改名
            state.file = None;
            let _ = fs::rename(&self.path, previous(&self.path));
            state.file = File::create(&self.path).ok();
            state.size = 0;
        }
        if let Some(f) = &mut state.file {
            if f.write_all(text.as_bytes()).is_ok() {
                state.size += text.len() as u64;
            }
        }
    }
}

/// 遮掉 IP 的后半段和用户文件夹。IPv4 的前两段留着，看得出是哪种网络。
fn clean(text: &str, home: Option<&str>) -> String {
    let text = match home {
        Some(h) => text.replace(h, "~").replace(&h.replace('\\', "/"), "~"),
        None => text.to_string(),
    };
    let part = |c: char| c.is_ascii_hexdigit() || c == '.' || c == ':';
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(from) = rest.find(part) {
        let end = rest[from..].find(|c| !part(c)).map_or(rest.len(), |n| from + n);
        out.push_str(&rest[..from]);
        out.push_str(&hide(&rest[from..end]));
        rest = &rest[end..];
    }
    out + rest
}

/// word 只含十六进制数字、点和冒号。是地址就遮掉一部分，不是就原样返回。
fn hide(word: &str) -> String {
    // 句末的点和冒号不算地址的一部分
    let core = word.trim_end_matches(['.', ':']);
    let tail = &word[core.len()..];
    let v4 = |ip: Ipv4Addr| {
        let [a, b, ..] = ip.octets();
        if ip.is_loopback() || ip.is_unspecified() { ip.to_string() } else { format!("{a}.{b}.x.x") }
    };
    if let Ok(SocketAddr::V4(at)) = core.parse() {
        return format!("{}:{}{tail}", v4(*at.ip()), at.port());
    }
    match core.parse() {
        Ok(IpAddr::V4(ip)) => format!("{}{tail}", v4(ip)),
        // “::”和“::1”不是谁的地址，代码里的“a::b”也会被拆出这样的片段
        Ok(IpAddr::V6(ip)) if !ip.is_loopback() && !ip.is_unspecified() && core.matches(':').count() > 2 => format!("[IPv6]{tail}"),
        _ => word.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_addresses_and_home() {
        let c = |s: &str| clean(s, Some(r"C:\Users\someone"));
        assert_eq!(c("连不上 26.12.34.56:47800：超时"), "连不上 26.12.x.x:47800：超时");
        assert_eq!(c("a=candidate:1 1 udp 2113937151 192.168.1.23 50000 typ host"), "a=candidate:1 1 udp 2113937151 192.168.x.x 50000 typ host");
        assert_eq!(c("听 0.0.0.0:47800，127.0.0.1:5000。"), "听 0.0.0.0:47800，127.0.0.1:5000。");
        assert_eq!(c("from [2001:db8::17]:443."), "from [[IPv6]]:443.");
        assert_eq!(c("fe80::1c2b:3a4d:5e6f:7a8b 断开"), "[IPv6] 断开");
        assert_eq!(c("at 203.0.113.5."), "at 203.0.x.x.");
        assert_eq!(c(r"C:\Users\someone\Downloads\a.txt 和 C:/Users/someone/b"), r"~\Downloads\a.txt 和 ~/b");
        // 版本号、时间、错误代码和模块名不能误伤
        for s in ["PixelTalkie 0.9.5，Windows 10.0.26300", "网页组件 143.0.3650.139", "12:34:56", "0x80070005", "pixeltalkie_core::room::tests", "bad::Face"] {
            assert_eq!(c(s), s);
        }
    }

    #[test]
    fn keeps_two_files_and_merges_repeats() {
        let dir = std::env::temp_dir().join(format!("pixeltalkie-journal-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("test.log");
        let file = File::create(&path).ok();
        let j = Journal { path: path.clone(), offset: UtcOffset::UTC, home: None, state: Mutex::new(State { file, ..State::default() }) };
        let say = |target: &str, level, text: &str| {
            j.log(&Record::builder().target(target).level(level).args(format_args!("{text}")).build());
        };
        for _ in 0..5 {
            say("pixeltalkie::share", Level::Warn, "同一个错误");
        }
        say("pixeltalkie_core::room", Level::Info, "下一件事");
        say("pixeltalkie_server", Level::Info, "主程序");
        say("somelib", Level::Info, "别人的闲话");
        say("somelib", Level::Warn, "别人的警告");
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<_> = text.lines().map(|l| &l[24..]).collect();
        assert_eq!(lines, ["警告 [share] 同一个错误", "信息 [日志] 上一条又出现了 4 次", "信息 [room] 下一件事", "信息 [main] 主程序", "警告 [somelib] 别人的警告"]);

        for n in 0..3000 {
            say("pixeltalkie", Level::Info, &format!("{n} {}", "长".repeat(300)));
        }
        let sizes: Vec<_> = [previous(&path), path.clone()].iter().map(|p| fs::metadata(p).unwrap().len()).collect();
        assert!(sizes.iter().all(|s| *s <= MAX_FILE) && sizes[0] > MAX_FILE / 2, "{sizes:?}");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        assert!(fs::read_to_string(&path).unwrap().contains("2999 长"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
