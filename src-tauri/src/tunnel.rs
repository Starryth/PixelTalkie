//! 连接自建服务器时用的加密通道。服务器用自己签发的证书，网页组件不肯直接连，所以由这里去连，
//! 页面再通过本机端口进来。证书对不对不在这里判断，而是把指纹交给页面，写进密码签名里让服务器核对。

use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use crate::discovery::local_addresses;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::{
    io::copy_bidirectional,
    net::{lookup_host, TcpListener, TcpStream},
    time::timeout,
};
use tokio_rustls::{
    rustls::{
        client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        crypto::{ring, verify_tls12_signature, verify_tls13_signature, CryptoProvider},
        pki_types::{CertificateDer, ServerName, UnixTime},
        ClientConfig, DigitallySignedStruct, Error, SignatureScheme,
    },
    TlsConnector,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(6);
/// 通道建好后，页面应该马上就来
const CLAIM_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Serialize)]
pub struct Tunnel {
    /// 页面要连的本机端口
    port: u16,
    fingerprint: String,
    /// 服务器的 IP，语音和画面要直接发到这里
    ip: String,
}

/// 任何证书都先放行，但对方必须真的持有它的私钥，否则指纹就没有意义。
#[derive(Debug)]
struct AnyCertificate(Arc<CryptoProvider>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

pub async fn open(host: &str, port: u16) -> Result<Tunnel, String> {
    timeout(CONNECT_TIMEOUT, connect(host, port)).await.map_err(|_| "连接服务器超时".to_string())?
}

async fn connect(host: &str, port: u16) -> Result<Tunnel, String> {
    let at = lookup_host((host, port)).await.ok().and_then(|mut all| all.find(SocketAddr::is_ipv4)).ok_or("找不到这个服务器地址")?;
    let stream = TcpStream::connect(at).await.map_err(|e| format!("连不上服务器：{e}"))?;
    let _ = stream.set_nodelay(true);
    #[allow(deprecated)]
    let provider = Arc::new(ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate(provider)))
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_string()).map_err(|_| "服务器地址无效")?;
    let mut tls = TlsConnector::from(Arc::new(config)).connect(name, stream).await.map_err(|e| format!("无法和服务器建立加密连接：{e}"))?;
    let fingerprint = tls.get_ref().1.peer_certificates().and_then(|c| c.first()).map(|c| hex::encode(Sha256::digest(c))).ok_or("服务器没有证书")?;

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.map_err(|e| e.to_string())?;
    let local = listener.local_addr().map_err(|e| e.to_string())?.port();
    tokio::spawn(async move {
        // 一条通道只接待一次，用完就没了
        let Ok(Ok((mut page, _))) = timeout(CLAIM_TIMEOUT, listener.accept()).await else { return };
        drop(listener);
        let _ = page.set_nodelay(true);
        let _ = copy_bidirectional(&mut page, &mut tls).await;
    });
    // 服务端就在这台电脑上时，语音和画面不能走 127.0.0.1（浏览器核心不允许），改用本机在局域网里的地址
    let ip = match at.ip() {
        ip if ip.is_loopback() => local_addresses().into_iter().next().map_or(ip.to_string(), |a| a.ip),
        ip => ip.to_string(),
    };
    Ok(Tunnel { port: local, fingerprint, ip })
}
