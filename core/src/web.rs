//! 让浏览器也能加入：同一个端口上既接受本软件的连接，也提供加密网页。
//! 浏览器只允许加密网页使用麦克风，所以用自己签发的证书；第一次打开时浏览器会警告，需要手动放行。

use std::{
    borrow::Cow,
    collections::HashMap,
    future::Future,
    io,
    net::{IpAddr, Ipv6Addr, SocketAddr},
    path::Path,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    extract::connect_info::Connected,
    http::{header, HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    serve::{IncomingStream, Listener},
};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::{Instant, Sleep},
};
use tokio_rustls::{
    rustls::{
        crypto::ring,
        pki_types::{CertificateDer, PrivatePkcs8KeyDer},
        ServerConfig,
    },
    server::TlsStream,
    TlsAcceptor,
};

/// 第一个字节是它，说明对方在发起加密连接
const TLS_HANDSHAKE: u8 = 0x16;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// 一条连接这么久一个字节都没动，就断开。进了房间的人每 2 秒有一次心跳，不会碰到
const IDLE_LIMIT: Duration = Duration::from_secs(25);
/// 总共和每个地址最多同时开这么多连接，免得陌生人不用密码就能占满。
/// 一个浏览器打开网页版时会同时开六条，几个人可能共用一个公网地址
const MAX_CONNECTIONS: usize = 256;
const MAX_PER_ADDRESS: usize = 64;
const RENEW_AFTER: Duration = Duration::from_secs(365 * 86400);
const CSP: &str = "default-src 'self'; connect-src 'self' wss:; img-src 'self' data: blob:; media-src 'self' blob: mediastream:; \
    style-src 'self' 'unsafe-inline'; script-src 'self' 'wasm-unsafe-eval'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// 按路径取界面文件，返回内容和类型。
pub type Assets = Arc<dyn Fn(&str) -> Option<(Cow<'static, [u8]>, String)> + Send + Sync>;

#[derive(Clone, Copy, Debug)]
pub struct Peer {
    pub addr: SocketAddr,
    pub tls: bool,
}

/// 每个来源占着几条连接。
#[derive(Default)]
struct Seats(Mutex<HashMap<IpAddr, usize>>);

/// 占着一个名额，丢弃时还回去。
struct Seat {
    seats: Arc<Seats>,
    of: IpAddr,
}

impl Seats {
    fn take(self: &Arc<Self>, ip: IpAddr) -> Option<Seat> {
        let (of, mut all) = (source(ip), self.0.lock().unwrap());
        if all.values().sum::<usize>() >= MAX_CONNECTIONS || all.get(&of).is_some_and(|n| *n >= MAX_PER_ADDRESS) {
            return None;
        }
        *all.entry(of).or_default() += 1;
        Some(Seat { seats: self.clone(), of })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut all = self.seats.0.lock().unwrap();
        if let Some(n) = all.get_mut(&self.of) {
            *n -= 1;
            if *n == 0 {
                all.remove(&self.of);
            }
        }
    }
}

/// 限制次数时按什么算同一个人。一户人家的 IPv6 有数不清的地址，只看前一半。
pub fn source(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => Ipv6Addr::from_bits(v6.to_bits() >> 64 << 64).into(),
        v4 => v4,
    }
}

enum Stream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

pub struct Conn {
    stream: Stream,
    idle: Pin<Box<Sleep>>,
    _seat: Seat,
}

impl Conn {
    /// 有动静就重新计时；一直没动静，到时间就当作断了。
    fn watch<T>(&mut self, cx: &mut Context<'_>, done: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        if done.is_ready() {
            self.idle.as_mut().reset(Instant::now() + IDLE_LIMIT);
            return done;
        }
        self.idle.as_mut().poll(cx).map(|()| Err(io::ErrorKind::TimedOut.into()))
    }
}

macro_rules! forward {
    ($self:ident, $cx:ident, $s:ident => $e:expr) => {{
        let conn = $self.get_mut();
        let done = match &mut conn.stream {
            Stream::Plain(s) => {
                let $s = Pin::new(s);
                $e
            }
            Stream::Tls(s) => {
                let $s = Pin::new(s.as_mut());
                $e
            }
        };
        conn.watch($cx, done)
    }};
}

impl AsyncRead for Conn {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        forward!(self, cx, s => s.poll_read(cx, buf))
    }
}

impl AsyncWrite for Conn {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        forward!(self, cx, s => s.poll_write(cx, buf))
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        forward!(self, cx, s => s.poll_flush(cx))
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        forward!(self, cx, s => s.poll_shutdown(cx))
    }
}

/// 自动区分普通连接和加密连接的监听器。
pub struct DualListener {
    rx: mpsc::Receiver<(Conn, Peer)>,
    local: SocketAddr,
}

impl DualListener {
    pub fn new(listener: TcpListener, tls: Option<TlsAcceptor>) -> io::Result<DualListener> {
        let local = listener.local_addr()?;
        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(async move {
            let seats = Arc::new(Seats::default());
            // 有人捣乱时会一直出错，一分钟记一次就够了
            let mut warned: Option<Instant> = None;
            let mut warn = |what: String| {
                if warned.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
                    warned = Some(Instant::now());
                    log::warn!("{what}");
                }
            };
            loop {
                let (stream, addr) = tokio::select! {
                    _ = tx.closed() => return,
                    r = listener.accept() => match r {
                        Ok(v) => v,
                        Err(e) => {
                            warn(format!("接不了新的连接：{e}"));
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue;
                        }
                    },
                };
                let Some(seat) = seats.take(addr.ip()) else {
                    warn("同时开着的连接太多，先不接新的".into());
                    continue;
                };
                // 各自握手，慢的那个不会挡住别人
                let (tx, tls) = (tx.clone(), tls.clone());
                tokio::spawn(async move {
                    if let Ok(Some(stream)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, open(stream, tls)).await {
                        let peer = Peer { addr, tls: matches!(stream, Stream::Tls(_)) };
                        let conn = Conn { stream, idle: Box::pin(tokio::time::sleep(IDLE_LIMIT)), _seat: seat };
                        let _ = tx.send((conn, peer)).await;
                    }
                });
            }
        });
        Ok(DualListener { rx, local })
    }
}

async fn open(stream: TcpStream, tls: Option<TlsAcceptor>) -> Option<Stream> {
    let _ = stream.set_nodelay(true);
    let mut first = [0u8; 1];
    if stream.peek(&mut first).await.ok()? == 0 {
        return None;
    }
    if first[0] == TLS_HANDSHAKE {
        return tls?.accept(stream).await.ok().map(|s| Stream::Tls(Box::new(s)));
    }
    Some(Stream::Plain(stream))
}

impl Listener for DualListener {
    type Io = Conn;
    type Addr = Peer;
    async fn accept(&mut self) -> (Conn, Peer) {
        match self.rx.recv().await {
            Some(v) => v,
            None => std::future::pending().await,
        }
    }
    fn local_addr(&self) -> io::Result<Peer> {
        Ok(Peer { addr: self.local, tls: false })
    }
}

impl Connected<IncomingStream<'_, DualListener>> for Peer {
    fn connect_info(s: IncomingStream<'_, DualListener>) -> Self {
        *s.remote_addr()
    }
}

pub struct Certificate {
    pub acceptor: TlsAcceptor,
    /// 证书的 SHA-256，用来确认中间没有人冒充
    pub fingerprint: [u8; 32],
    /// 由证书的私钥算出来，别人猜不到，重启后也不变。给语音中转的账号用
    pub secret: [u8; 32],
}

/// 读取或新建证书。证书要长期不变，浏览器才能记住“已放行”。
pub fn certificate(dir: &Path, addresses: Vec<String>) -> Result<Certificate, String> {
    let text = |e: &dyn std::fmt::Display| e.to_string();
    let (cert_file, key_file) = (dir.join("web-cert.der"), dir.join("web-key.der"));
    let fresh = std::fs::metadata(&cert_file)
        .and_then(|m| m.modified())
        .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < RENEW_AFTER));
    let saved = fresh.then(|| Some((std::fs::read(&cert_file).ok()?, std::fs::read(&key_file).ok()?))).flatten();
    let (cert, key) = match saved {
        Some(v) => v,
        None => {
            let days = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86400);
            let year = 1970 + (days as f64 / 365.2425) as i32;
            let mut params = rcgen::CertificateParams::new([vec!["pixeltalkie.local".to_string()], addresses].concat()).map_err(|e| text(&e))?;
            params.distinguished_name.push(rcgen::DnType::CommonName, "PixelTalkie");
            // 苹果设备不接受有效期超过 825 天的证书
            params.not_before = rcgen::date_time_ymd(year, 1, 1);
            params.not_after = rcgen::date_time_ymd(year + 2, 3, 1);
            let pair = rcgen::KeyPair::generate().map_err(|e| text(&e))?;
            let cert = params.self_signed(&pair).map_err(|e| text(&e))?.der().to_vec();
            let key = pair.serialize_der();
            std::fs::create_dir_all(dir).map_err(|e| text(&e))?;
            std::fs::write(&key_file, &key).map_err(|e| text(&e))?;
            std::fs::write(&cert_file, &cert).map_err(|e| text(&e))?;
            (cert, key)
        }
    };
    let fingerprint = Sha256::digest(&cert).into();
    let secret = Sha256::new().chain_update(b"turn").chain_update(&key).finalize().into();
    // 另一个加密库要额外的编译工具，ring 足够
    #[allow(deprecated)]
    let mut config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| text(&e))?
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(cert)], PrivatePkcs8KeyDer::from(key).into())
        .map_err(|e| text(&e))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Certificate { acceptor: TlsAcceptor::from(Arc::new(config)), fingerprint, secret })
}

/// 浏览器打开房主或服务器地址时看到的页面。named：允许用域名访问，只有服务器才会有域名。
pub fn page(assets: &Assets, peer: Peer, uri: &Uri, headers: &HeaderMap, named: bool) -> Response {
    if !peer.tls {
        // 漏打 https 也能进来。平时只跳转到 IP 地址，不给别的域名当跳板
        let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).filter(|h| host_ok(h, named));
        return match host {
            Some(h) => (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, format!("https://{h}/"))]).into_response(),
            None => StatusCode::BAD_REQUEST.into_response(),
        };
    }
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let Some((bytes, mime)) = assets(path) else { return StatusCode::NOT_FOUND.into_response() };
    // 带哈希的文件名可以长期缓存，其余每次都要最新的
    let cache = if path.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    (
        [
            (header::CONTENT_TYPE, mime.as_str()),
            (header::CACHE_CONTROL, cache),
            (header::CONTENT_SECURITY_POLICY, CSP),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        bytes,
    )
        .into_response()
}

fn host_ok(host: &str, named: bool) -> bool {
    host.parse::<SocketAddr>().is_ok()
        || (named && !host.is_empty() && host.bytes().all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c)))
}

/// 页面必须来自本机提供的加密网页，防止别的网站冒充。
/// 朋友开的房间可以没有密码，所以不认域名，免得恶意域名解析到本机地址；服务器一定有密码，不怕这个。
pub fn same_page(peer: Peer, origin: &str, headers: &HeaderMap, named: bool) -> bool {
    let host = headers.get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    peer.tls && host_ok(host, named) && origin.strip_prefix("https://") == Some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(host: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, host.parse().unwrap());
        h
    }

    #[test]
    fn only_own_page_may_connect() {
        let addr = "26.1.2.3:5".parse().unwrap();
        let (tls, plain) = (Peer { addr, tls: true }, Peer { addr, tls: false });
        assert!(same_page(tls, "https://26.1.1.1:47800", &headers("26.1.1.1:47800"), false));
        assert!(!same_page(plain, "https://26.1.1.1:47800", &headers("26.1.1.1:47800"), false));
        assert!(!same_page(tls, "https://evil.example", &headers("26.1.1.1:47800"), true));
        // 恶意域名解析到本机地址
        assert!(!same_page(tls, "https://evil.example:47800", &headers("evil.example:47800"), false));
        assert!(same_page(tls, "https://voice.example:47800", &headers("voice.example:47800"), true));
    }

    #[test]
    fn one_address_cannot_take_every_seat() {
        let seats = Arc::new(Seats::default());
        let ip = |n: usize| IpAddr::from([26, 1, (n / 256) as u8, (n % 256) as u8]);
        let mut held: Vec<_> = (0..MAX_PER_ADDRESS).map(|_| seats.take(ip(1)).unwrap()).collect();
        assert!(seats.take(ip(1)).is_none());
        held.pop();
        held.push(seats.take(ip(1)).unwrap());
        held.extend((MAX_PER_ADDRESS..MAX_CONNECTIONS).map(|n| seats.take(ip(n)).unwrap()));
        assert!(seats.take(ip(999)).is_none());
        held.clear();
        assert!(seats.0.lock().unwrap().is_empty());
    }

    #[test]
    fn one_household_counts_as_one() {
        let same = |a: &str, b: &str| source(a.parse().unwrap()) == source(b.parse().unwrap());
        assert!(same("2001:db8:1:2::1", "2001:db8:1:2:ffff::9"));
        assert!(!same("2001:db8:1:2::1", "2001:db8:1:3::1"));
        assert!(same("::ffff:26.1.2.3", "26.1.2.3"));
        assert!(!same("26.1.2.3", "26.1.2.4"));
    }

    /// 连上来却不说话的，不能一直占着。
    #[tokio::test]
    async fn silent_connections_are_dropped() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let mut dual = DualListener::new(listener, None).unwrap();
        let mut client = TcpStream::connect(at).await.unwrap();
        client.write_all(b"GET").await.unwrap();
        let (mut conn, peer) = dual.accept().await;
        assert!(!peer.tls);
        // 从这里起时间是假的，没事可做时直接跳到下一个定时器
        tokio::time::pause();
        let mut buf = [0u8; 8];
        assert_eq!(conn.read(&mut buf).await.unwrap(), 3);
        let since = Instant::now();
        assert_eq!(conn.read(&mut buf).await.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(since.elapsed() >= IDLE_LIMIT);
    }

    #[test]
    fn certificate_is_created_once() {
        let dir = std::env::temp_dir().join(format!("pixeltalkie-cert-{}", std::process::id()));
        let secret = certificate(&dir, vec!["26.1.1.1".into()]).map(|c| c.secret).unwrap();
        let first = std::fs::read(dir.join("web-cert.der")).unwrap();
        assert_eq!(secret, certificate(&dir, vec!["26.1.1.2".into()]).map(|c| c.secret).unwrap());
        assert_eq!(first, std::fs::read(dir.join("web-cert.der")).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
