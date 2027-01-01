//! PixelTalkie 服务端：一个一直开着的房间，负责聊天、转发语音、分发共享画面，也提供网页版。
//! 第一次运行会在旁边生成 pixeltalkie-server.json，里面有房间名、密码和端口。

mod media;
mod turn;

use std::{
    borrow::Cow,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
    time::{Duration, Instant},
};

use pixeltalkie_core::{
    journal,
    room::{self, Relay, Room, Service, Setup, DEFAULT_PORT},
    web,
};
use include_dir::{include_dir, Dir};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::{net::UdpSocket, sync::mpsc};
use turn::Turn;

static PAGES: Dir = include_dir!("$CARGO_MANIFEST_DIR/../dist");
const CONFIG: &str = "pixeltalkie-server.json";
const LOG: &str = "pixeltalkie-server.log";
/// 0.9.5 及以前叫 Contact，配置是这个名字
const OLD_CONFIG: &str = "contact-server.json";
/// 语音和画面来得很密，系统默认的缓冲装不下
const SOCKET_BUFFER: usize = 4 << 20;

/// 窗口里显示哪种文字。大家看到的提示由各人的软件自己翻译，和这里无关
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Language {
    Zh,
    En,
}

impl Language {
    /// 看系统设的是什么。Linux 上常常没设，那就用中文
    fn of_system() -> Self {
        #[cfg(windows)]
        let chinese = {
            #[link(name = "kernel32")]
            extern "system" {
                fn GetUserDefaultUILanguage() -> u16;
            }
            // 低 10 位是语种，4 是中文
            unsafe { GetUserDefaultUILanguage() & 0x3ff == 4 }
        };
        #[cfg(not(windows))]
        let chinese = {
            let set = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()));
            set.is_none_or(|v| ["zh", "C", "POSIX"].iter().any(|k| v.starts_with(k)))
        };
        if chinese { Language::Zh } else { Language::En }
    }
}

/// 同一句话的中文和英文，按 language 选一句
macro_rules! say {
    ($language:expr, $zh:literal, $en:literal $(, $value:expr)*) => {
        if $language == Language::Zh { format!($zh $(, $value)*) } else { format!($en $(, $value)*) }
    };
}

/// 0.9.5 之前的配置里没有这一项，那时只有中文
fn chinese() -> Language {
    Language::Zh
}

#[derive(Serialize, Deserialize)]
struct Config {
    name: String,
    password: String,
    port: u16,
    listen: IpAddr,
    /// zh 或 en
    #[serde(default = "chinese")]
    language: Language,
    /// 房间编号。不要改，大家靠它在断线后认回这个房间
    id: String,
}

fn parse(text: &str) -> serde_json::Result<Config> {
    // 记事本存的文件开头可能有 BOM
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
}

/// 从旧版更新过来的，接着用原来的配置，这样密码和房间都不变。
fn adopt(dir: &Path) {
    let (old, new) = (dir.join(OLD_CONFIG), dir.join(CONFIG));
    if !new.exists() && old.exists() && std::fs::rename(&old, &new).is_ok() {
        log::info!("沿用旧版的配置 {OLD_CONFIG}，改名为 {CONFIG}");
    }
}

/// 配置里写的语言。还没有配置或者写坏了，就看系统的
fn language(dir: &Path) -> Language {
    std::fs::read_to_string(dir.join(CONFIG)).ok().and_then(|t| parse(&t).ok()).map_or_else(Language::of_system, |c| c.language)
}

fn load(dir: &Path, l: Language) -> Result<Config, String> {
    let file = dir.join(CONFIG);
    match std::fs::read_to_string(&file) {
        Ok(text) => {
            // 不能照搬它报的错：里面会带上写错的内容，而那可能就是密码，这句话要写进日志
            let c = parse(&text).map_err(|e| {
                say!(
                    l,
                    "{} 第 {} 行附近写得不对。每一项都要有，文字和密码要放在英文双引号里",
                    "{} is not valid near line {}. Every item must be there, and text and passwords need double quotes",
                    file.display(),
                    e.line()
                )
            })?;
            if c.password.chars().count() < 6 {
                return Err(say!(
                    l,
                    "服务器谁都能连到，密码至少要 6 个字。请修改 {}",
                    "Anyone can reach this server, so the password needs at least 6 characters. Please edit {}",
                    file.display()
                ));
            }
            Ok(c)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // 去掉容易看错的 0 O 1 l I
            const LETTERS: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
            let mut rng = rand::rng();
            let c = Config {
                name: say!(l, "开黑房间", "Game room"),
                password: (0..12).map(|_| LETTERS[rng.random_range(0..LETTERS.len())] as char).collect(),
                port: DEFAULT_PORT,
                listen: IpAddr::from([0, 0, 0, 0]),
                language: l,
                id: hex::encode(rand::random::<[u8; 16]>()),
            };
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            let text = serde_json::to_string_pretty(&c).map_err(|e| e.to_string())?;
            std::fs::write(&file, text).map_err(|e| say!(l, "无法写入 {}：{e}", "Cannot write {}: {e}", file.display()))?;
            Ok(c)
        }
        Err(e) => Err(say!(l, "无法读取 {}：{e}", "Cannot read {}: {e}", file.display())),
    }
}

/// 房间和两个转发部分之间的连接。
struct Switch {
    turn: Mutex<Turn>,
    media: mpsc::UnboundedSender<media::Command>,
    port: u16,
    language: Language,
    room: OnceLock<Weak<Room>>,
}

impl Relay for Switch {
    fn access(&self, id: u32) -> Value {
        json!({"port": self.port, "user": id.to_string(), "pass": self.turn.lock().unwrap().password(id)})
    }
    fn signal(&self, from: u32, to: u32, data: &Value) -> bool {
        if let Some(c) = media::command(from, to, data) {
            let _ = self.media.send(c);
            return true;
        }
        to == media::SERVER
    }
    fn state(&self, from: u32, state: &Value) {
        let _ = self.media.send(media::share_state(from, state));
    }
    fn joined(&self, name: &str, count: usize) {
        println!("{}", say!(self.language, "+ {name} 进来了，现在 {count} 人", "+ {name} joined, {count} online"));
        log::info!("有人进来了，现在 {count} 人");
    }
    fn left(&self, id: u32, name: &str, count: usize) {
        self.turn.lock().unwrap().forget(id);
        let _ = self.media.send(media::Command::Left { id });
        println!("{}", say!(self.language, "- {name} 离开了，现在 {count} 人", "- {name} left, {count} online"));
        log::info!("有人离开了，现在 {count} 人");
    }
}

fn bind(at: SocketAddr, l: Language) -> Result<UdpSocket, String> {
    use socket2::{Domain, Protocol, Socket, Type};
    let make = || -> std::io::Result<UdpSocket> {
        let s = Socket::new(Domain::for_address(at), Type::DGRAM, Some(Protocol::UDP))?;
        // 系统可能不给这么大，那就用它肯给的
        let _ = s.set_recv_buffer_size(SOCKET_BUFFER);
        let _ = s.set_send_buffer_size(SOCKET_BUFFER);
        s.set_nonblocking(true)?;
        s.bind(&at.into())?;
        UdpSocket::from_std(s.into())
    };
    make().map_err(|e| say!(l, "无法使用 UDP 端口 {}：{e}", "Cannot use UDP port {}: {e}", at.port()))
}

async fn relay_voice(switch: Arc<Switch>, socket: UdpSocket) {
    let mut buf = vec![0u8; 2048];
    let mut swept = Instant::now();
    let member = |id| switch.room.get().and_then(Weak::upgrade).is_some_and(|r| r.has(id));
    loop {
        // Windows 会把“对方端口没开”当成接收错误，忽略即可
        let Ok((n, from)) = socket.recv_from(&mut buf).await else { continue };
        let now = Instant::now();
        let out = {
            let mut turn = switch.turn.lock().unwrap();
            if now - swept > Duration::from_secs(30) {
                turn.sweep(now);
                swept = now;
            }
            turn.handle(now, from, &buf[..n], member)
        };
        if let Some((to, packet)) = out {
            let _ = socket.try_send_to(&packet, to);
        }
    }
}

/// Windows 默认每 15.6 毫秒才醒一次，画面会一阵一阵地发出去，被误判成网络拥堵。改成 1 毫秒。
#[cfg(windows)]
fn precise_timer() {
    #[link(name = "winmm")]
    extern "system" {
        fn timeBeginPeriod(ms: u32) -> u32;
    }
    unsafe { timeBeginPeriod(1) };
}
#[cfg(not(windows))]
fn precise_timer() {}

/// 配置里有密码，旁边还有私钥。Linux 上新建的文件默认谁都能读，改成只有自己能读
#[cfg(unix)]
fn keep_private() {
    extern "C" {
        fn umask(mask: u32) -> u32;
    }
    unsafe { umask(0o077) };
}
#[cfg(not(unix))]
fn keep_private() {}

fn page(path: &str) -> Option<(Cow<'static, [u8]>, String)> {
    let mime = match path.rsplit('.').next()? {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript",
        "css" => "text/css",
        "svg" => "image/svg+xml",
        "wasm" => "application/wasm",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    };
    PAGES.get_file(path).map(|f| (f.contents().into(), mime.to_string()))
}

async fn run(dir: &Path, l: Language) -> Result<(), String> {
    let config = load(dir, l)?;
    let addresses: Vec<String> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .map(|i| i.ip())
        .filter(|ip| ip.is_ipv4() && !ip.is_loopback())
        .map(|ip| ip.to_string())
        .collect();
    let certificate = web::certificate(dir, addresses.clone())?;
    let video_port = config.port.checked_add(1).ok_or_else(|| say!(l, "端口太大了", "The port number is too large"))?;
    let (voice, video) = (bind((config.listen, config.port).into(), l)?, bind((config.listen, video_port).into(), l)?);

    let (tx, rx) = mpsc::unbounded_channel();
    let switch = Arc::new(Switch { turn: Mutex::new(Turn::new(certificate.secret)), media: tx, port: config.port, language: l, room: OnceLock::new() });
    let setup = Setup {
        name: config.name.clone(),
        password: config.password.clone(),
        host_name: String::new(),
        host_id: media::SERVER,
        id: Some(config.id.clone()),
        chat: Default::default(),
    };
    let service = Service { listen: (config.listen, config.port).into(), fingerprint: certificate.fingerprint, relay: switch.clone() };
    let host = room::start(setup, Arc::new(page), Some(certificate.acceptor), Some(service)).await.map_err(|e| if l == Language::Zh { e } else { english(&e) })?;
    let _ = switch.room.set(Arc::downgrade(&host.room));
    tokio::spawn(relay_voice(switch, voice));

    let version = env!("CARGO_PKG_VERSION");
    log::info!("启动 PixelTalkie 服务端 {version}（{} {}），端口 {}", std::env::consts::OS, std::env::consts::ARCH, config.port);
    println!("{}", say!(l, "PixelTalkie 服务端 {version} 已启动", "PixelTalkie server {version} is running"));
    println!();
    println!("{}", say!(l, "  房间名  {}", "  Room      {}", config.name));
    println!("{}", say!(l, "  密码    {}", "  Password  {}", config.password));
    println!("{}", say!(l, "  端口    {}", "  Port      {}", config.port));
    println!("{}", say!(l, "  本机地址  {}", "  Addresses {}", addresses.join("  ")));
    println!();
    println!(
        "{}",
        say!(
            l,
            "朋友在软件大厅里选“服务器”，填这台电脑的地址和上面的密码。",
            "Friends open the Server tab in PixelTalkie and enter this computer's address and the password above."
        )
    );
    println!(
        "{}",
        say!(
            l,
            "从外网连的话，要填公网 IP 或域名，并在防火墙（云服务器是安全组，家里是路由器）放行：",
            "From the internet, use the public IP or domain name, and open these ports in the firewall (security group on a cloud server, router at home):"
        )
    );
    println!("{}", say!(l, "  TCP {}，UDP {} 和 {}", "  TCP {}, UDP {} and {}", config.port, config.port, video_port));
    println!(
        "{}",
        say!(
            l,
            "房间名、密码和语言可以在 {} 里改，改完重新运行。",
            "To change the room name, password or language, edit {} and start again.",
            dir.join(CONFIG).display()
        )
    );
    println!();

    let room = host.room.clone();
    media::Hub::new(Box::new(move |to, msg| room.tell(to, msg)), video, video_port).run(rx).await;
    Ok(())
}

/// 房间服务和软件共用，它报的错只有中文
fn english(error: &str) -> String {
    [("无法监听 ", "Cannot listen on "), ("房间名不能为空", "The room name is empty"), ("房间编号无效", "The room id in the config is not valid"), ("：", ": ")]
        .iter()
        .fold(error.to_string(), |text, (zh, en)| text.replace(zh, en))
}

fn main() {
    precise_timer();
    keep_private();
    // 默认把配置放在程序旁边，也可以在命令后面写一个别的文件夹
    let dir = std::env::args_os().nth(1).map(PathBuf::from).or_else(|| Some(std::env::current_exe().ok()?.parent()?.to_path_buf())).unwrap_or_default();
    journal::start(dir.join(LOG));
    adopt(&dir);
    let l = language(&dir);
    let done = tokio::runtime::Runtime::new().map_err(|e| e.to_string()).and_then(|r| r.block_on(run(&dir, l)));
    if let Err(e) = done {
        log::error!("启动失败：{e}");
        eprintln!("{}", say!(l, "启动失败：{e}", "Could not start: {e}"));
        eprintln!("{}", say!(l, "按回车键关闭", "Press Enter to close"));
        // 双击运行时，留住窗口让人看清原因
        let _ = std::io::stdin().read_line(&mut String::new());
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_writes_a_config_that_loads_again() {
        let dir = std::env::temp_dir().join(format!("pixeltalkie-server-{}", std::process::id()));
        let first = load(&dir, Language::En).unwrap();
        assert_eq!((first.name.as_str(), first.password.len(), first.port), ("Game room", 12, DEFAULT_PORT));
        assert!(language(&dir) == Language::En);
        // 以后语言以配置为准，密码和编号不变
        let again = load(&dir, language(&dir)).unwrap();
        assert_eq!((again.password, again.id), (first.password, first.id));
        // 0.9.5 之前的配置没有这一项
        let old = r#"{"name":"房间","password":"abcdef","port":47800,"listen":"0.0.0.0","id":"00"}"#;
        assert!(parse(old).unwrap().language == Language::Zh);
        // 密码忘了加引号：要说清楚，但不能把它写出来
        std::fs::write(dir.join(CONFIG), old.replace("\"abcdef\"", "20261231")).unwrap();
        for l in [Language::Zh, Language::En] {
            let error = load(&dir, l).err().unwrap();
            assert!(error.contains(CONFIG) && !error.contains("20261231"), "{error}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_old_config_is_kept_once() {
        let dir = std::env::temp_dir().join(format!("pixeltalkie-adopt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
        std::fs::write(dir.join(OLD_CONFIG), "old").unwrap();
        adopt(&dir);
        assert_eq!((read(CONFIG).as_deref(), read(OLD_CONFIG)), (Some("old"), None));
        // 已经有新的了，就不能被旧的盖掉
        std::fs::write(dir.join(OLD_CONFIG), "older").unwrap();
        adopt(&dir);
        assert_eq!(read(CONFIG).as_deref(), Some("old"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
