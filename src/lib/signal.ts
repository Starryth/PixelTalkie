// 和房主或自建服务器之间的连接：校验密码、收发成员状态、聊天和连接信令
import { DEFAULT_PORT, errorText, isNative, native, type ChatEntry } from "./native";

const PROTOCOL = 2;
const CONNECT_TIMEOUT = 8000;
/** 服务器写在共享连接里的占位地址：它往往不知道自己的公网地址，由我们换成实际连的那个 */
const PLACEHOLDER = /\b192\.0\.2\.1\b/g;
/** 房主每 2 秒发一次心跳，超过这个时间没动静就当作断线 */
const SILENCE_LIMIT = 8000;

export type ShareState = { width: number; height: number; fps: number; audio: boolean; /** 最高码率 */ kbps?: number; /** false 是固定码率 */ dynamic?: boolean };
export type PeerState = { muted?: boolean; deaf?: boolean; share?: ShareState | null; /** 0.8 起才有：选的头像编号 */ avatar?: string };
export type MemberInfo = {
  id: number;
  name: string;
  state: PeerState;
  addrs: string[];
  canHost: boolean;
  /** 进房先后，决定房主离开后由谁接任 */
  seq: number;
};
/** server：自建服务器。它走公网，必须加密，也必须证明自己知道密码 */
export type Address = { host: string; port: number; server?: boolean };
/** 服务器提供的语音中转 */
export type Relay = { host: string; port: number; user: string; pass: string };
/** 每次进房生成一个，断线重连和更换房主时凭它认回原来的位置 */
export type Identity = { id: number; secret: string; name: string; password: string; addrs: string[]; canHost: boolean; /** 当前状态，进房时一起带上，别人一开始看到的就是对的 */ state: PeerState };

export function newIdentity(name: string, password: string, addrs: string[], canHost: boolean, state: PeerState): Identity {
  const id = (crypto.getRandomValues(new Uint32Array(1))[0] >>> 1) + 1;
  const secret = [...crypto.getRandomValues(new Uint8Array(16))].map((x) => x.toString(16).padStart(2, "0")).join("");
  return { id, secret, name, password, addrs, canHost, state };
}

export type SignalData =
  | { k: "offer" | "answer"; sdp: string }
  | { k: "ice"; candidate: RTCIceCandidateInit }
  | { k: "watch"; sid: number; sdp: string }
  | { k: "watch-answer"; sid: number; sdp: string }
  | { k: "watch-error"; sid: number; reason: string }
  | { k: "unwatch" }
  /** 服务器告诉共享者：有几个人在看，其中最慢的网速是多少，有没有人跟不上。旧版服务器没有 slow */
  | { k: "audience"; viewers: number; kbps: number; slow?: boolean };

export type SignalEvents = {
  joined(m: MemberInfo): void;
  chat(c: ChatEntry): void;
  left(id: number): void;
  state(id: number, state: PeerState): void;
  signal(from: number, data: SignalData): void;
  /** graceful：房主主动离开；否则是意外断线 */
  closed(graceful: boolean): void;
};

export class JoinError extends Error {
  constructor(
    public code: string,
    message: string,
  ) {
    super(message);
  }
}

const DENIED: Record<string, string> = {
  password: "密码不对",
  blocked: "密码错误次数太多，请一分钟后再试",
  full: "房间已满",
  version: "版本和房主不一致，请都更新到最新版",
  "use-server": "这个地址是自建服务器，请切换到“服务器”再连接",
};
const SERVER_DENIED: Record<string, string> = { ...DENIED, full: "服务器上的人满了", version: "版本和服务器不一致，请都更新到最新版" };

const hex = (b: ArrayBuffer) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");
const toHex = (s: string | Uint8Array<ArrayBuffer>) => hex((typeof s === "string" ? new TextEncoder().encode(s) : s).slice().buffer);
const unhex = (s: string) => new Uint8Array((s.match(/../g) ?? []).map((x) => parseInt(x, 16)));

let cached: { of: string; key: CryptoKey } | null = null;

/** 密码本身不会发出去：用它算出密钥，再对一次性随机数签名。message 是十六进制。 */
export async function passwordProof(password: string, salt: string, message: string, rounds: number): Promise<string> {
  const of = `${salt}/${rounds}/${password}`;
  if (cached?.of !== of) {
    const base = await crypto.subtle.importKey("raw", new TextEncoder().encode(password), "PBKDF2", false, ["deriveBits"]);
    const bits = await crypto.subtle.deriveBits(
      { name: "PBKDF2", hash: "SHA-256", salt: unhex(salt), iterations: Math.min(rounds, 1_000_000) },
      base,
      256,
    );
    cached = { of, key: await crypto.subtle.importKey("raw", bits, { name: "HMAC", hash: "SHA-256" }, false, ["sign"]) };
  }
  return hex(await crypto.subtle.sign("HMAC", cached.key, unhex(message)));
}

/** 接受 “26.1.2.3”“26.1.2.3:47801” 这样的输入。 */
export function parseAddress(input: string): { host: string; port: number } | null {
  const m = input
    .trim()
    .replace(/^\w+:\/\//, "")
    .replace(/：/g, ":")
    .match(/^([\w.-]+)(?::(\d{1,5}))?\/?$/);
  if (!m) return null;
  const port = m[2] ? Number(m[2]) : DEFAULT_PORT;
  return port > 0 && port < 65536 ? { host: m[1], port } : null;
}

export class Signal {
  events: SignalEvents | null = null;
  private lastHeard = Date.now();
  private timer = 0;
  private queue: (() => void)[] = [];

  private constructor(
    private ws: WebSocket,
    readonly address: Address,
    readonly room: string,
    readonly roomId: string,
    readonly hostId: number,
    /** 包含自己 */
    readonly members: MemberInfo[],
    readonly chat: ChatEntry[],
    /** 在自建服务器上时才有 */
    readonly relay: Relay | null,
  ) {
    ws.onmessage = (e) => this.receive(JSON.parse(e.data));
    ws.onclose = () => this.end(false);
    this.timer = window.setInterval(() => {
      if (Date.now() - this.lastHeard > SILENCE_LIMIT) this.end(false);
    }, 1000);
  }

  /**
   * roomId：重连时必须是原来那个房间，避免误入同一地址上的别的房间。
   * claim：同时试几个地址时，确认找对房间后先抢占，抢不到的就退出。否则几条连接会用同一身份互相顶替。
   */
  static async connect(address: Address, me: Identity, roomId?: string, timeout = CONNECT_TIMEOUT, claim = () => true): Promise<Signal> {
    let url = `${isNative ? "ws" : "wss"}://${address.host}:${address.port}/ws`;
    // 服务器的 IP，以及签名里要附带的内容：软件附上证书指纹，网页看不到证书，只能声明自己是网页
    let ip = address.host;
    let binding = toHex("web");
    if (isNative && address.server) {
      const t = await native.openTunnel(address.host, address.port).catch((e) => {
        throw new JoinError("unreachable", `${errorText(e)}。请检查地址，以及服务器的防火墙有没有放行端口`);
      });
      url = `ws://127.0.0.1:${t.port}/ws`;
      ip = t.ip;
      binding = t.fingerprint;
    }
    return new Promise((resolve, reject) => {
      const ws = new WebSocket(url);
      let settled = false;
      const fail = (e: JoinError) => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        ws.close();
        reject(e);
      };
      const unreachable = new JoinError(
        "unreachable",
        address.server ? "服务器没有回应，稍后再试" : "连不上房主。请确认双方在同一个虚拟局域网里，并且房主的防火墙允许了本软件",
      );
      const timer = setTimeout(() => fail(unreachable), timeout);
      let room = "";
      let id = "";
      let server = false;
      let denied = DENIED;
      /** 服务器应该给出的签名。冒充的服务器不知道密码，算不出来 */
      let expected = "";
      ws.onerror = ws.onclose = () => fail(unreachable);
      ws.onmessage = async (e) => {
        const m = JSON.parse(e.data);
        if (m.t === "hello") {
          room = m.room;
          id = m.salt;
          server = !!m.server;
          if (server) denied = SERVER_DENIED;
          if (isNative && server !== !!address.server)
            return fail(new JoinError("wrong-kind", server ? DENIED["use-server"] : "这个地址是朋友开的房间，请切换到“附近的房间”再加入"));
          if (roomId && id !== roomId) return fail(new JoinError("other-room", "这个地址上现在是另一个房间"));
          if (m.v !== PROTOCOL) return fail(new JoinError("version", denied.version));
          if (m.locked && !me.password) return fail(new JoinError("need-password", "这个房间需要密码"));
          if (settled || !claim()) return fail(unreachable);
          const sign = (message: string) => passwordProof(me.password, m.salt, message, m.rounds);
          const check = toHex(crypto.getRandomValues(new Uint8Array(32)));
          const proof = m.locked ? await sign(m.nonce + (server ? binding : "")) : null;
          if (server) expected = await sign(toHex("server") + m.nonce + check + binding);
          const { password: _, ...rest } = me;
          if (ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ t: "join", v: PROTOCOL, proof, check, ...rest }));
        } else if (m.t === "denied") {
          fail(new JoinError(m.reason, denied[m.reason] ?? "对方拒绝了连接"));
        } else if (m.t === "welcome" && server && m.proof !== expected) {
          fail(new JoinError("impostor", "对方不是真正的服务器，已断开。可能有人在中间冒充"));
        } else if (m.t === "welcome" && !settled) {
          settled = true;
          clearTimeout(timer);
          ws.onerror = null;
          const relay = server ? { host: ip, ...m.relay } : null;
          resolve(new Signal(ws, address, room, id, m.host, m.members, m.chat, relay));
        }
      };
    });
  }

  /** 接上处理函数，并补发连接建立后已经到达的消息。 */
  start(events: SignalEvents) {
    this.events = events;
    this.queue.splice(0).forEach((f) => f());
  }

  send(to: number, data: SignalData) {
    this.raw({ t: "signal", to, data });
  }

  setState(state: PeerState) {
    this.raw({ t: "state", state });
  }

  sendChat(mid: string, text: string, image?: string) {
    this.raw({ t: "chat", mid, text, image });
  }

  /** 主动离开，让其他人立刻知道。 */
  bye() {
    this.raw({ t: "bye" });
    this.close();
  }

  close() {
    clearInterval(this.timer);
    this.events = null;
    this.ws.onclose = null;
    this.ws.close();
  }

  private raw(m: unknown) {
    if (this.ws.readyState === WebSocket.OPEN) this.ws.send(JSON.stringify(m));
  }

  private end(graceful: boolean) {
    const run = () => {
      const e = this.events;
      this.close();
      e?.closed(graceful);
    };
    if (this.events) run();
    else this.queue.push(run);
  }

  private receive(m: any) {
    this.lastHeard = Date.now();
    if (!this.events) return void this.queue.push(() => this.receive(m));
    switch (m.t) {
      case "joined":
        return this.events.joined(m);
      case "chat":
        return this.events.chat(m);
      case "left":
        return this.events.left(m.id);
      case "state":
        return this.events.state(m.id, m.state);
      case "signal":
        if (this.relay && typeof m.data?.sdp === "string") m.data.sdp = m.data.sdp.replace(PLACEHOLDER, this.relay.host);
        return this.events.signal(m.from, m.data);
      case "closed":
        return this.end(true);
    }
  }
}
