//! 让浏览器也能加入：同一个端口上既接受本软件的连接，也提供加密网页。
//! 浏览器只允许加密网页使用麦克风，所以用自己签发的证书；第一次打开时浏览器会警告，需要手动放行。

use std::{
    io,
    net::SocketAddr,
    path::Path,
    pin::Pin,
    sync::Arc,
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
const RENEW_AFTER: Duration = Duration::from_secs(365 * 86400);
const CSP: &str = "default-src 'self'; connect-src 'self' wss:; img-src 'self' data: blob:; media-src 'self' blob: mediastream:; \
    style-src 'self' 'unsafe-inline'; script-src 'self' 'wasm-unsafe-eval'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// 按路径取界面文件，返回内容和类型。
pub type Assets = Arc<dyn Fn(&str) -> Option<(Vec<u8>, String)> + Send + Sync>;

#[derive(Clone, Copy, Debug)]
pub struct Peer {
    pub addr: SocketAddr,
    pub tls: bool,
}

pub enum Conn {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

macro_rules! forward {
    ($self:ident, $s:ident => $e:expr) => {
        match $self.get_mut() {
            Conn::Plain($s) => {
                let $s = Pin::new($s);
                $e
            }
            Conn::Tls($s) => {
                let $s = Pin::new($s.as_mut());
                $e
            }
        }
    };
}

impl AsyncRead for Conn {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        forward!(self, s => s.poll_read(cx, buf))
    }
}

impl AsyncWrite for Conn {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        forward!(self, s => s.poll_write(cx, buf))
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        forward!(self, s => s.poll_flush(cx))
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        forward!(self, s => s.poll_shutdown(cx))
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
            loop {
                let (stream, addr) = tokio::select! {
                    _ = tx.closed() => return,
                    r = listener.accept() => match r {
                        Ok(v) => v,
                        Err(_) => {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            continue;
                        }
                    },
                };
                // 各自握手，慢的那个不会挡住别人
                let (tx, tls) = (tx.clone(), tls.clone());
                tokio::spawn(async move {
                    if let Ok(Some(conn)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, open(stream, tls)).await {
                        let peer = Peer { addr, tls: matches!(conn, Conn::Tls(_)) };
                        let _ = tx.send((conn, peer)).await;
                    }
                });
            }
        });
        Ok(DualListener { rx, local })
    }
}

async fn open(stream: TcpStream, tls: Option<TlsAcceptor>) -> Option<Conn> {
    let _ = stream.set_nodelay(true);
    let mut first = [0u8; 1];
    if stream.peek(&mut first).await.ok()? == 0 {
        return None;
    }
    if first[0] == TLS_HANDSHAKE {
        return tls?.accept(stream).await.ok().map(|s| Conn::Tls(Box::new(s)));
    }
    Some(Conn::Plain(stream))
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
    // 另一个加密库要额外的编译工具，ring 足够
    #[allow(deprecated)]
    let mut config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| text(&e))?
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(cert)], PrivatePkcs8KeyDer::from(key).into())
        .map_err(|e| text(&e))?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Certificate { acceptor: TlsAcceptor::from(Arc::new(config)), fingerprint })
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
    fn certificate_is_created_once() {
        let dir = std::env::temp_dir().join(format!("pixeltalkie-cert-{}", std::process::id()));
        certificate(&dir, vec!["26.1.1.1".into()]).map(|_| ()).unwrap();
        let first = std::fs::read(dir.join("web-cert.der")).unwrap();
        certificate(&dir, vec!["26.1.1.2".into()]).map(|_| ()).unwrap();
        assert_eq!(first, std::fs::read(dir.join("web-cert.der")).unwrap());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
