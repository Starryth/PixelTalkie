//! 语音中转。浏览器自带标准的中转协议（TURN，RFC 8656），这里实现它用得到的那一小部分。
//! 语音在成员之间已经加密，这里只管搬运，听不到内容。
//!
//! 和一般的 TURN 不同：分到的中转地址是虚构的，只在本服务器的成员之间有效，所以没法拿它去连别的机器，
//! 也不需要额外开放端口。

use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    time::{Duration, Instant},
};

use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use sha1::Sha1;
use sha2::Sha256;

const COOKIE: u32 = 0x2112_A442;
const REALM: &str = "contact";
const LIFETIME: Duration = Duration::from_secs(600);
/// 每位成员最多同时占用这么多中转地址：和每个人的语音按网卡各占一个，重连时新旧并存。十六个人、网卡又多时会过百
const MAX_PER_USER: usize = 256;
/// 虚构地址的端口，随便一个正常的数字
const VIRTUAL_PORT: u16 = 40_000;

const ALLOCATE: u16 = 0x003;
const REFRESH: u16 = 0x004;
const SEND: u16 = 0x016;
const DATA: u16 = 0x017;
const PERMIT: u16 = 0x008;
const BIND: u16 = 0x009;
const SUCCESS: u16 = 0x100;
const FAILURE: u16 = 0x110;

const A_USERNAME: u16 = 0x0006;
const A_INTEGRITY: u16 = 0x0008;
const A_ERROR: u16 = 0x0009;
const A_CHANNEL: u16 = 0x000C;
const A_LIFETIME: u16 = 0x000D;
const A_PEER: u16 = 0x0012;
const A_DATA: u16 = 0x0013;
const A_REALM: u16 = 0x0014;
const A_NONCE: u16 = 0x0015;
const A_RELAYED: u16 = 0x0016;
const A_TRANSPORT: u16 = 0x0019;
const A_MAPPED: u16 = 0x0020;

struct Allocation {
    client: SocketAddr,
    user: u32,
    key: [u8; 16],
    /// 建立它的那次请求；同一个请求重发时要给同样的回答
    request: [u8; 12],
    expires: Instant,
    /// 允许谁发过来
    permitted: Vec<u16>,
    /// 频道号和对方中转地址的对应关系，一共没几个，顺序找就行
    channels: Vec<(u16, u16)>,
}

/// 收到一个包后要发出去的包，最多一个。
pub type Out = Option<(SocketAddr, Vec<u8>)>;

pub struct Turn {
    secret: [u8; 32],
    nonce: String,
    by_client: HashMap<SocketAddr, u16>,
    /// 编号就是虚构地址的后两段
    all: HashMap<u16, Allocation>,
    next: u16,
}

impl Turn {
    /// secret 重启后也不变，成员手里的账号仍然有效，语音能自己恢复。
    /// 它不能由密码算出来：账号的签名在网上是看得见的，那样就能拿去试密码。
    pub fn new(secret: [u8; 32]) -> Turn {
        Turn { secret, nonce: hex::encode(rand::random::<[u8; 12]>()), by_client: HashMap::new(), all: HashMap::new(), next: 0 }
    }

    pub fn password(&self, user: u32) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.secret).expect("HMAC accepts any key length");
        mac.update(b"turn");
        mac.update(&user.to_be_bytes());
        hex::encode(&mac.finalize().into_bytes()[..16])
    }

    pub fn forget(&mut self, user: u32) {
        self.all.retain(|_, a| a.user != user);
        self.by_client.retain(|_, id| self.all.contains_key(id));
    }

    pub fn sweep(&mut self, now: Instant) {
        self.all.retain(|_, a| a.expires > now);
        self.by_client.retain(|_, id| self.all.contains_key(id));
    }

    /// member：这个编号现在是不是房间里的人。
    pub fn handle(&mut self, now: Instant, from: SocketAddr, packet: &[u8], member: impl Fn(u32) -> bool) -> Out {
        match packet.first()? >> 6 {
            // 绝大多数是这种：语音数据，只有 4 字节的头
            1 => {
                let (channel, len) = (be16(packet, 0)?, be16(packet, 2)? as usize);
                let data = packet.get(4..4 + len)?;
                let id = *self.by_client.get(&from)?;
                let to = self.all.get(&id)?.channels.iter().find(|(c, _)| *c == channel)?.1;
                self.deliver(id, to, data)
            }
            0 => self.message(now, from, &Message::parse(packet)?, member),
            _ => None,
        }
    }

    fn deliver(&self, from: u16, to: u16, data: &[u8]) -> Out {
        let target = self.all.get(&to)?;
        if !target.permitted.contains(&from) {
            return None;
        }
        let packet = match target.channels.iter().find(|(_, peer)| *peer == from) {
            Some((channel, _)) => {
                let mut p = Vec::with_capacity(4 + data.len());
                p.extend(channel.to_be_bytes());
                p.extend((data.len() as u16).to_be_bytes());
                p.extend(data);
                p
            }
            None => Builder::new(DATA, &rand::random()).address(A_PEER, virtual_address(from)).attr(A_DATA, data).finish(None),
        };
        Some((target.client, packet))
    }

    fn message(&mut self, now: Instant, from: SocketAddr, m: &Message, member: impl Fn(u32) -> bool) -> Out {
        if m.kind == SEND {
            let id = *self.by_client.get(&from)?;
            return self.deliver(id, m.peers().next()?, m.get(A_DATA)?);
        }
        if ![ALLOCATE, REFRESH, PERMIT, BIND].contains(&m.kind) {
            return None;
        }
        let refuse = |code: u16| Builder::new(m.kind | FAILURE, m.id).error(code);
        let Some((user, key)) = self.check(m).filter(|(user, _)| member(*user)) else {
            let ask = refuse(401).attr(A_REALM, REALM.as_bytes()).attr(A_NONCE, self.nonce.as_bytes());
            return Some((from, ask.finish(None)));
        };
        let reply = |b: Builder| Some((from, b.finish(Some(&key))));
        let ok = Builder::new(m.kind | SUCCESS, m.id);

        if m.kind == ALLOCATE {
            let id = match self.by_client.get(&from).copied() {
                Some(id) if self.all.get(&id).is_some_and(|a| a.request == *m.id) => id,
                Some(_) => return reply(refuse(437)),
                None => {
                    // 17 是 UDP，只支持它
                    if m.get(A_TRANSPORT).and_then(|t| t.first()) != Some(&17) {
                        return reply(refuse(442));
                    }
                    if self.all.values().filter(|a| a.user == user).count() >= MAX_PER_USER {
                        return reply(refuse(486));
                    }
                    let id = self.free()?;
                    let expires = now + LIFETIME;
                    self.all.insert(id, Allocation { client: from, user, key, request: *m.id, expires, permitted: Vec::new(), channels: Vec::new() });
                    self.by_client.insert(from, id);
                    id
                }
            };
            return reply(ok.address(A_RELAYED, virtual_address(id)).address(A_MAPPED, from).lifetime(LIFETIME));
        }

        let Some(id) = self.by_client.get(&from).copied() else { return reply(refuse(437)) };
        let a = self.all.get_mut(&id)?;
        if a.user != user || a.key != key {
            return reply(refuse(441));
        }
        match m.kind {
            REFRESH => {
                let wanted = m.get(A_LIFETIME).and_then(|v| Some(u32::from_be_bytes(v.try_into().ok()?)));
                if wanted == Some(0) {
                    self.all.remove(&id);
                    self.by_client.remove(&from);
                    return reply(ok.lifetime(Duration::ZERO));
                }
                a.expires = now + LIFETIME;
                reply(ok.lifetime(LIFETIME))
            }
            PERMIT => {
                for peer in m.peers() {
                    a.permit(peer);
                }
                reply(ok)
            }
            _ => {
                let channel = m.get(A_CHANNEL).and_then(|v| be16(v, 0)).filter(|c| (0x4000..0x5000).contains(c));
                let (Some(channel), Some(peer)) = (channel, m.peers().next()) else { return reply(refuse(400)) };
                // 一个频道只能对应一个人，反过来也是
                if a.channels.iter().any(|&(c, p)| (c == channel) != (p == peer)) {
                    return reply(refuse(400));
                }
                if !a.channels.contains(&(channel, peer)) {
                    a.channels.push((channel, peer));
                }
                a.permit(peer);
                reply(ok)
            }
        }
    }

    fn check(&self, m: &Message) -> Option<(u32, [u8; 16])> {
        let user: u32 = std::str::from_utf8(m.get(A_USERNAME)?).ok()?.parse().ok()?;
        if m.get(A_NONCE)? != self.nonce.as_bytes() {
            return None;
        }
        let key: [u8; 16] = Md5::digest(format!("{user}:{REALM}:{}", self.password(user))).into();
        m.signed_with(&key).then_some((user, key))
    }

    fn free(&mut self) -> Option<u16> {
        (0..u16::MAX).find_map(|_| {
            self.next = self.next.checked_add(1).unwrap_or(1);
            (!self.all.contains_key(&self.next)).then_some(self.next)
        })
    }
}

impl Allocation {
    fn permit(&mut self, peer: u16) {
        if !self.permitted.contains(&peer) && self.permitted.len() < MAX_PER_USER * 8 {
            self.permitted.push(peer);
        }
    }
}

/// 198.18.0.0/16 是留给测试用的网段，不会和真实地址混淆。
fn virtual_address(id: u16) -> SocketAddr {
    let [a, b] = id.to_be_bytes();
    (Ipv4Addr::new(198, 18, a, b), VIRTUAL_PORT).into()
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

struct Message<'a> {
    kind: u16,
    id: &'a [u8; 12],
    raw: &'a [u8],
    /// 类型、内容、在包里的起始位置
    attrs: Vec<(u16, &'a [u8], usize)>,
}

impl<'a> Message<'a> {
    fn parse(raw: &'a [u8]) -> Option<Message<'a>> {
        let len = be16(raw, 2)? as usize;
        if raw.len() != 20 + len || raw.get(4..8)? != COOKIE.to_be_bytes() {
            return None;
        }
        let mut attrs = Vec::new();
        let mut at = 20;
        while at < raw.len() {
            let (kind, n) = (be16(raw, at)?, be16(raw, at + 2)? as usize);
            attrs.push((kind, raw.get(at + 4..at + 4 + n)?, at));
            at += 4 + n.next_multiple_of(4);
        }
        Some(Message { kind: be16(raw, 0)?, id: raw.get(8..20)?.try_into().ok()?, raw, attrs })
    }

    fn get(&self, kind: u16) -> Option<&'a [u8]> {
        self.attrs.iter().find(|a| a.0 == kind).map(|a| a.1)
    }

    /// 对方的虚构地址，换算回编号；不是我们发出去的地址就忽略。
    fn peers(&self) -> impl Iterator<Item = u16> + '_ {
        self.attrs.iter().filter(|a| a.0 == A_PEER && a.1.len() == 8 && a.1[1] == 1).filter_map(|a| {
            let ip = u32::from_be_bytes(a.1[4..8].try_into().ok()?) ^ COOKIE;
            (ip >> 16 == 198 << 8 | 18).then_some(ip as u16)
        })
    }

    fn signed_with(&self, key: &[u8]) -> bool {
        let Some(&(_, given, at)) = self.attrs.iter().find(|a| a.0 == A_INTEGRITY) else { return false };
        // 签名按“消息到签名为止”计算，所以长度字段也要改成到那里为止
        let mut head = [self.raw[0], self.raw[1], 0, 0];
        head[2..].copy_from_slice(&((at + 24 - 20) as u16).to_be_bytes());
        let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("HMAC accepts any key length");
        mac.update(&head);
        mac.update(&self.raw[4..at]);
        mac.verify_slice(given).is_ok()
    }
}

struct Builder(Vec<u8>);

impl Builder {
    fn new(kind: u16, id: &[u8; 12]) -> Builder {
        let mut b = Vec::with_capacity(128);
        b.extend(kind.to_be_bytes());
        b.extend([0, 0]);
        b.extend(COOKIE.to_be_bytes());
        b.extend(id);
        Builder(b)
    }

    fn attr(mut self, kind: u16, value: &[u8]) -> Builder {
        self.0.extend(kind.to_be_bytes());
        self.0.extend((value.len() as u16).to_be_bytes());
        self.0.extend(value);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
        self
    }

    fn address(self, kind: u16, at: SocketAddr) -> Builder {
        let SocketAddr::V4(at) = at else { return self };
        let mut v = vec![0, 1];
        v.extend((at.port() ^ (COOKIE >> 16) as u16).to_be_bytes());
        v.extend((u32::from(*at.ip()) ^ COOKIE).to_be_bytes());
        self.attr(kind, &v)
    }

    fn lifetime(self, t: Duration) -> Builder {
        self.attr(A_LIFETIME, &(t.as_secs() as u32).to_be_bytes())
    }

    fn error(self, code: u16) -> Builder {
        self.attr(A_ERROR, &[0, 0, (code / 100) as u8, (code % 100) as u8])
    }

    fn finish(mut self, key: Option<&[u8; 16]>) -> Vec<u8> {
        let signature = if key.is_some() { 24 } else { 0 };
        let len = (self.0.len() - 20 + signature) as u16;
        self.0[2..4].copy_from_slice(&len.to_be_bytes());
        if let Some(key) = key {
            let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("HMAC accepts any key length");
            mac.update(&self.0);
            let sum = mac.finalize().into_bytes();
            return self.attr(A_INTEGRITY, &sum).0;
        }
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Client {
        at: SocketAddr,
        user: u32,
        key: [u8; 16],
        nonce: String,
    }

    impl Client {
        fn new(t: &Turn, user: u32, port: u16) -> Client {
            let key = Md5::digest(format!("{user}:{REALM}:{}", t.password(user))).into();
            Client { at: ([10, 0, 0, 1], port).into(), user, key, nonce: t.nonce.clone() }
        }
        fn ask(&self, kind: u16, f: impl Fn(Builder) -> Builder) -> Vec<u8> {
            let b = Builder::new(kind, &rand::random()).attr(A_USERNAME, self.user.to_string().as_bytes());
            f(b.attr(A_REALM, REALM.as_bytes()).attr(A_NONCE, self.nonce.as_bytes())).finish(Some(&self.key))
        }
        fn send(&self, t: &mut Turn, packet: &[u8]) -> Out {
            t.handle(Instant::now(), self.at, packet, |u| u < 100)
        }
        fn allocate(&self, t: &mut Turn) -> u16 {
            let (to, p) = self.send(t, &self.ask(ALLOCATE, |b| b.attr(A_TRANSPORT, &[17, 0, 0, 0]))).unwrap();
            let m = Message::parse(&p).unwrap();
            assert_eq!((to, m.kind), (self.at, ALLOCATE | SUCCESS));
            assert!(m.signed_with(&self.key));
            let v = m.get(A_RELAYED).unwrap();
            (u32::from_be_bytes(v[4..8].try_into().unwrap()) ^ COOKIE) as u16
        }
    }

    #[test]
    fn two_members_talk_through_the_relay() {
        let mut t = Turn::new([1; 32]);
        let (a, b) = (Client::new(&t, 1, 1111), Client::new(&t, 2, 2222));
        let (ra, rb) = (a.allocate(&mut t), b.allocate(&mut t));
        assert_ne!(ra, rb);

        let hello = Builder::new(SEND, &[0; 12]).address(A_PEER, virtual_address(rb)).attr(A_DATA, b"hello").finish(None);
        assert!(a.send(&mut t, &hello).is_none(), "对方还没允许");
        b.send(&mut t, &b.ask(PERMIT, |m| m.address(A_PEER, virtual_address(ra)))).unwrap();
        let (to, p) = a.send(&mut t, &hello).unwrap();
        let m = Message::parse(&p).unwrap();
        assert_eq!((to, m.kind, m.get(A_DATA).unwrap(), m.peers().next()), (b.at, DATA, &b"hello"[..], Some(ra)));

        // 改用频道后两边都只剩 4 字节的头
        for (c, peer) in [(&a, rb), (&b, ra)] {
            let (_, p) = c.send(&mut t, &c.ask(BIND, |m| m.attr(A_CHANNEL, &[0x40, 0, 0, 0]).address(A_PEER, virtual_address(peer)))).unwrap();
            assert_eq!(Message::parse(&p).unwrap().kind, BIND | SUCCESS);
        }
        let voice = [0x40, 0, 0, 3, 7, 8, 9];
        assert_eq!(a.send(&mut t, &voice), Some((b.at, voice.to_vec())));
        assert_eq!(b.send(&mut t, &voice), Some((a.at, voice.to_vec())));

        // 离开后马上失效
        t.forget(2);
        assert!(a.send(&mut t, &voice).is_none() && b.send(&mut t, &voice).is_none());
    }

    #[test]
    fn strangers_and_broken_packets_get_nothing() {
        let mut t = Turn::new([1; 32]);
        let code = |out: Out| {
            let p = out.unwrap().1;
            let m = Message::parse(&p).unwrap();
            let e = m.get(A_ERROR).unwrap();
            e[2] as u16 * 100 + e[3] as u16
        };
        let udp = |b: Builder| b.attr(A_TRANSPORT, &[17, 0, 0, 0]);
        let mut wrong = Client::new(&t, 1, 1);
        wrong.key = [0; 16];
        assert_eq!(code(wrong.send(&mut t, &wrong.ask(ALLOCATE, udp))), 401);
        let outsider = Client::new(&t, 500, 2);
        assert_eq!(code(outsider.send(&mut t, &outsider.ask(ALLOCATE, udp))), 401);
        // 没有账号的第一次请求会得到 401 和随机数
        assert_eq!(code(t.handle(Instant::now(), outsider.at, &udp(Builder::new(ALLOCATE, &[0; 12])).finish(None), |_| true)), 401);

        let a = Client::new(&t, 1, 3);
        a.allocate(&mut t);
        assert_eq!(code(a.send(&mut t, &a.ask(ALLOCATE, udp))), 437);
        // 截断或乱改的包不能让程序出错
        let good = a.ask(BIND, |m| m.attr(A_CHANNEL, &[0x40, 0, 0, 0]).address(A_PEER, virtual_address(9)));
        for n in 0..good.len() {
            a.send(&mut t, &good[..n]);
            let mut bad = good.clone();
            bad[n] ^= 0xFF;
            a.send(&mut t, &bad);
        }
        for p in [&[0x40][..], &[0x40, 0, 0xFF, 0xFF, 1], &[0xFF; 30], &[]] {
            assert!(a.send(&mut t, p).is_none());
        }
        // 到期清理
        t.sweep(Instant::now() + LIFETIME * 2);
        assert!(t.all.is_empty() && t.by_client.is_empty());
    }
}
