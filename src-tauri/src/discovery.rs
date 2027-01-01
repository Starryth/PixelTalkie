//! 房间发现：房主定时向每张网卡的广播地址喊一声，其他人听到后就能在首页看到房间。
//! 不限组网软件，只要它转发广播就行（例如 Radmin VPN）；不转发的（例如 Tailscale）要手动输入房主地址。

use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tokio::{net::UdpSocket, sync::watch};

use pixeltalkie_core::room::{Room, PROTOCOL};

const PORT: u16 = 47799;
const EVERY: Duration = Duration::from_millis(1500);
const EXPIRE: Duration = Duration::from_secs(6);
/// 列表里最多放这么多房间，其中来自同一个地址的最多这么多
const MAX_ROOMS: usize = 64;
const MAX_FROM_ONE: usize = 8;
/// 以前叫 Contact 时定的，换了就和旧版互相找不到
const MAGIC: &str = "contact-room";

#[derive(Serialize, Deserialize)]
struct Beacon {
    m: String,
    v: u32,
    id: String,
    name: String,
    host: String,
    port: u16,
    locked: bool,
    count: usize,
    /// 房主选的头像
    #[serde(default)]
    avatar: String,
    /// 房间关闭时最后发一次，让别人的列表立刻去掉它
    #[serde(default)]
    closed: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundRoom {
    pub id: String,
    pub name: String,
    pub host_name: String,
    pub address: String,
    pub port: u16,
    pub locked: bool,
    pub count: usize,
    pub avatar: String,
    pub network: &'static str,
    #[serde(skip)]
    rank: u8,
    #[serde(skip)]
    seen: Option<Instant>,
}

#[derive(Clone, Serialize)]
pub struct LocalAddress {
    pub ip: String,
    pub network: &'static str,
}

/// 按地址段判断属于哪种网络；排名越小越优先展示。
fn classify(ip: Ipv4Addr) -> (&'static str, u8) {
    let o = ip.octets();
    match o {
        [26, ..] => ("Radmin VPN", 0),
        [100, b, ..] if (64..128).contains(&b) => ("Tailscale", 1),
        _ if ip.is_private() => ("局域网", 2),
        _ => ("其他网络", 3),
    }
}

/// 本机可用的 IPv4 地址和各自的广播地址。
pub fn interfaces() -> Vec<(Ipv4Addr, Option<Ipv4Addr>)> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) if !v4.ip.is_loopback() && !v4.ip.is_link_local() => Some((v4.ip, v4.broadcast)),
            _ => None,
        })
        .collect()
}

pub fn local_addresses() -> Vec<LocalAddress> {
    let mut list: Vec<_> = interfaces().into_iter().map(|(ip, _)| (classify(ip), ip)).collect();
    list.sort_by_key(|((_, rank), ip)| (*rank, *ip));
    list.into_iter().map(|((network, _), ip)| LocalAddress { ip: ip.to_string(), network }).collect()
}

/// 房主：持续广播房间信息，直到房间关闭。
pub async fn announce(room: Arc<Room>, port: u16, mut closed: watch::Receiver<bool>) {
    let mut tick = tokio::time::interval(EVERY);
    loop {
        let open = tokio::select! {
            _ = tick.tick() => true,
            _ = async { let _ = closed.wait_for(|c| *c).await; } => false,
        };
        let beacon = Beacon {
            m: MAGIC.into(),
            v: PROTOCOL,
            id: room.id.clone(),
            name: room.name.clone(),
            host: room.host_name.clone(),
            port,
            locked: room.locked(),
            count: room.count(),
            avatar: room.avatar(),
            closed: !open,
        };
        send(&beacon).await;
        if !open {
            return;
        }
    }
}

async fn send(beacon: &Beacon) {
    let Ok(bytes) = serde_json::to_vec(beacon) else { return };
    for (ip, broadcast) in interfaces() {
        let Some(target) = broadcast else { continue };
        // 绑定到具体网卡，保证从这张网卡发出去
        if let Ok(s) = UdpSocket::bind((ip, 0)).await {
            if s.set_broadcast(true).is_ok() {
                let _ = s.send_to(&bytes, (target, PORT)).await;
            }
        }
    }
}

#[derive(Default)]
pub struct Finder {
    rooms: Mutex<HashMap<String, FoundRoom>>,
}

impl Finder {
    pub fn list(&self) -> Vec<FoundRoom> {
        let mut rooms = self.rooms.lock().unwrap();
        rooms.retain(|_, r| r.seen.is_some_and(|t| t.elapsed() < EXPIRE));
        let mut list: Vec<_> = rooms.values().cloned().collect();
        list.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        list
    }

    fn heard(&self, bytes: &[u8], from: SocketAddr) {
        let IpAddr::V4(ip) = from.ip() else { return };
        let Ok(b) = serde_json::from_slice::<Beacon>(bytes) else { return };
        if b.m != MAGIC || b.v != PROTOCOL || b.name.chars().count() > 32 || b.host.chars().count() > 24 {
            return;
        }
        let (network, rank) = classify(ip);
        let mut rooms = self.rooms.lock().unwrap();
        if b.closed {
            if rooms.get(&b.id).is_some_and(|old| old.address == ip.to_string()) {
                rooms.remove(&b.id);
            }
            return;
        }
        rooms.retain(|_, r| r.seen.is_some_and(|t| t.elapsed() < EXPIRE));
        let address = ip.to_string();
        match rooms.get(&b.id) {
            // 同一个房间可能从多张网卡听到：只有更该用的地址（虚拟局域网）才能换掉现在这个。
            // 别的情况一律不换，否则谁都能冒充这个房间，把人引到自己那里去。真换了房主的话，原来的过几秒就会消失
            Some(old) if old.address != address && old.rank <= rank => return,
            Some(_) => {}
            None if rooms.len() >= MAX_ROOMS || rooms.values().filter(|r| r.address == address).count() >= MAX_FROM_ONE => return,
            None => {}
        }
        rooms.insert(
            b.id.clone(),
            FoundRoom {
                id: b.id,
                name: b.name,
                host_name: b.host,
                address,
                port: b.port,
                locked: b.locked,
                count: b.count,
                avatar: b.avatar,
                network,
                rank,
                seen: Some(Instant::now()),
            },
        );
    }

    pub async fn listen(self: Arc<Self>) {
        let Ok(socket) = listener() else {
            log::warn!("房间发现端口 {PORT} 无法监听，只能手动输入地址");
            return;
        };
        let mut buf = [0u8; 2048];
        loop {
            match socket.recv_from(&mut buf).await {
                Ok((n, from)) => self.heard(&buf[..n], from),
                Err(_) => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
    }
}

fn listener() -> std::io::Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    // 同一台电脑上可以开多个窗口
    s.set_reuse_address(true)?;
    s.set_nonblocking(true)?;
    s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, PORT)).into())?;
    UdpSocket::from_std(s.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beacon(id: &str) -> Vec<u8> {
        serde_json::to_vec(&Beacon {
            m: MAGIC.into(),
            v: PROTOCOL,
            id: id.into(),
            name: "房间".into(),
            host: "甲".into(),
            port: 47800,
            locked: true,
            count: 2,
            avatar: "cat".into(),
            closed: false,
        })
        .unwrap()
    }

    #[test]
    fn prefers_virtual_lan_address() {
        let f = Finder::default();
        f.heard(&beacon("a"), "192.168.1.5:1".parse().unwrap());
        assert_eq!(f.list()[0].address, "192.168.1.5");
        f.heard(&beacon("a"), "26.3.4.5:1".parse().unwrap());
        f.heard(&beacon("a"), "192.168.1.5:1".parse().unwrap());
        let list = f.list();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].address.as_str(), list[0].network), ("26.3.4.5", "Radmin VPN"));
    }

    #[test]
    fn a_stranger_cannot_take_over_a_room() {
        let f = Finder::default();
        f.heard(&beacon("a"), "26.3.4.5:1".parse().unwrap());
        f.heard(&beacon("a"), "26.9.9.9:1".parse().unwrap());
        assert_eq!(f.list()[0].address, "26.3.4.5");
        // 也不能拿一堆假房间占满列表
        for i in 0..MAX_ROOMS {
            f.heard(&beacon(&format!("fake {i}")), "26.9.9.9:1".parse().unwrap());
        }
        f.heard(&beacon("b"), "26.3.4.6:1".parse().unwrap());
        assert_eq!(f.list().len(), MAX_FROM_ONE + 2);
    }

    #[test]
    fn closed_rooms_disappear() {
        let f = Finder::default();
        f.heard(&beacon("a"), "26.3.4.5:1".parse().unwrap());
        let gone = String::from_utf8(beacon("a")).unwrap().replace("\"closed\":false", "\"closed\":true");
        f.heard(gone.as_bytes(), "26.9.9.9:1".parse().unwrap());
        assert_eq!(f.list().len(), 1, "别的地址不能替房主关房间");
        f.heard(gone.as_bytes(), "26.3.4.5:1".parse().unwrap());
        assert!(f.list().is_empty());
    }

    #[test]
    fn ignores_foreign_packets() {
        let f = Finder::default();
        f.heard(b"garbage", "26.3.4.5:1".parse().unwrap());
        f.heard(br#"{"m":"other"}"#, "26.3.4.5:1".parse().unwrap());
        assert!(f.list().is_empty());
    }

    #[test]
    fn networks_are_recognised() {
        assert_eq!(classify("26.12.3.4".parse().unwrap()).0, "Radmin VPN");
        assert_eq!(classify("100.101.2.3".parse().unwrap()).0, "Tailscale");
        assert_eq!(classify("100.10.2.3".parse().unwrap()).0, "其他网络");
        assert_eq!(classify("192.168.0.2".parse().unwrap()).0, "局域网");
    }
}
