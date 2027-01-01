// 一次房间会话：把信令、语音、屏幕共享、聊天串在一起，界面只跟这里打交道
import { say, t } from "./lang";
import { log } from "./log";
import { Loudness } from "./loudness";
import { errorText, isNative, native, type ChatEntry, type HotKeyName, type LocalAddress, type ShareInfo, type ShareOptions, type ShareStats } from "./native";
import { settings } from "./settings";
import { JoinError, newIdentity, Signal, type Address, type Identity, type MemberInfo, type PeerState, type SignalData } from "./signal";
import { Store } from "./store";
import { present, Voice, type Control, type LinkState, type Quality } from "./voice";
import { Watch } from "./watch";

export type Member = MemberInfo & { link: LinkState };
export type ChatItem = ChatEntry & { pending?: boolean };

export type RoomView = {
  phase: "lobby" | "joining" | "room";
  notice: { text: string; bad: boolean } | null;
  room: string;
  selfId: number;
  /** 自己在这个房间里的名字。昵称和别人重复时，房主会在后面加编号 */
  selfName: string;
  /** 不含自己 */
  members: Member[];
  /** 每个昵称最近用的头像。人走了，说过的话旁边还是原来的头像 */
  faces: Record<string, string | undefined>;
  quality: Record<number, Quality>;
  /** 自己是房主时，可以发给朋友的地址 */
  hosting: { port: number; addresses: LocalAddress[]; web: boolean } | null;
  /** 在自建服务器上时，它的地址 */
  server: Address | null;
  /** 和房主断开、正在恢复 */
  recovering: boolean;
  /** 网页版：房主换人后的新网址。浏览器不能直接连过去，要用户自己点 */
  movedTo: string | null;
  chat: ChatItem[];
  unread: number;
  muted: boolean;
  deafened: boolean;
  talking: boolean;
  monitoring: boolean;
  micError: string | null;
  sharing: PeerState["share"];
  shareStats: ShareStats | null;
  /** 正在观看的共享，可以同时看几个 */
  watching: { owner: number; ready: boolean; stream: MediaStream }[];
};

const lobby: Omit<RoomView, "notice"> = {
  phase: "lobby",
  room: "",
  selfId: 0,
  selfName: "",
  members: [],
  faces: {},
  quality: {},
  hosting: null,
  server: null,
  recovering: false,
  movedTo: null,
  chat: [],
  unread: 0,
  muted: false,
  deafened: false,
  talking: false,
  monitoring: false,
  micError: null,
  sharing: null,
  shareStats: null,
  watching: [],
};

export const view = new Store<RoomView>({ ...lobby, notice: null });

/** 房主换人后，还没连回来的成员最多等这么久 */
const RETURN_GRACE = 15_000;
/** 恢复连接的总时限。服务器重启可能要久一点，而且没有别的房主可以换，所以多等一会儿 */
const RECOVER_LIMIT = 45_000;
const SERVER_LIMIT = 180_000;
/** 每位候选人有这么长时间接任，超时轮到下一位 */
const HEIR_TURN = 7000;
/** 谁的语音都断了，多半是自己没网：先等这么久再考虑接任，这期间一直在试着连回去 */
const CUT_OFF_WAIT = 20_000;
/** 接任以后，继续找原来的房主这么久：他也许只是断网了一会儿，房间还开着 */
const FORMER_LIMIT = 30 * 60_000;
/** 接任这么久还没有一个人进来，说明别人连不到自己（多半是防火墙挡着） */
const LONELY = 6000;

let me: Identity | null = null;
let signal: Signal | null = null;
/** 已经进了房间、但麦克风还没打开完，暂时没接手的那条连接 */
let arriving: Signal | null = null;
let voice: Voice | null = null;
const watches = new Map<number, Watch>();
/** 服务器断开时正在看谁。它重启后什么都不记得，等对方重新报到，就再要一次画面 */
const resume = new Set<number>();
/** 会话断开重连时需要的信息 */
let link = { address: { host: "", port: 0 }, roomId: "", hostId: 0, selfSeq: 0 };
/** 每次离开或开始新的恢复都加一，让旧的恢复过程停下 */
let run = 0;
/** 自己接任之前在房间里的先后。接任后会重新编号，和别人比谁先进房要用原来的；没接任过就是 0 */
let rank = 0;
let hostedAt = 0;
/** 意外断线后接任的，记着原来房主的地址 */
let former: Former | null = null;
type Former = { address: Address; id: number };
/** 上次告诉某个也在当房主的人“这里由我接任”是什么时候 */
const told = new Map<number, number>();
/** 网页版换房主时会换一个网址，原来静音着的，过去了也要静音 */
let startMuted = false;
const heirs = new Map<number, Address[]>();
/** 正在尝试连接某位新房主时，他又走了：用来立刻放弃这次尝试 */
const abandon = new Map<number, () => void>();
/** 亲口说过再见的人。每次进房编号都会变，所以不会误伤再次加入的人 */
const farewells = new Set<number>();
const awaited = new Map<number, number>();
let lastAlive = 0;
let noticeTimer = 0;

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** text 可以是翻译好的，也可以是中文原文，显示时会再认一次 */
export function notify(text: string, bad = false) {
  clearTimeout(noticeTimer);
  if (bad) log.warn("提示", text);
  view.set({ notice: { text, bad } });
  noticeTimer = window.setTimeout(() => view.set({ notice: null }), bad || text.length > 24 ? 7000 : 3500);
}

/** 昵称可以是任何字，包括对象本来就有的 constructor 这些，所以不能直接取 */
const own = <T>(all: Record<string, T>, name: string): T | undefined => (Object.hasOwn(all, name) ? all[name] : undefined);
export const volumeOf = (name: string) => own(settings.get().volumes, name) ?? 100;
export const faceIn = (faces: RoomView["faces"], name: string) => own(faces, name);

// ---------- 进出房间 ----------

async function identify(password: string, canHost: boolean) {
  const addrs = await native.localAddresses().catch(() => []);
  return newIdentity(settings.get().name.trim(), password, addrs.map((a) => a.ip), canHost, { avatar: settings.get().avatar });
}

export async function createRoom(name: string, password: string) {
  await enter(async () => {
    me = await identify(password, true);
    const hosted = await native.createRoom({ name, password, hostName: me.name, hostId: me.id });
    return { address: { host: "127.0.0.1", port: hosted.port }, hosting: hosted };
  });
}

export async function joinRoom(address: Address, password: string) {
  await enter(async () => {
    // 服务器上没有房主，断线后只能等它回来
    me = await identify(password, isNative && !address.server);
    return { address, hosting: null };
  });
}

async function enter(prepare: () => Promise<{ address: Address; hosting: RoomView["hosting"] }>) {
  view.set({ phase: "joining" });
  const mine = ++run;
  const began = Date.now();
  try {
    const { address, hosting } = await prepare();
    const s = await Signal.connect(address, me!);
    if (mine !== run) {
      s.bye();
      throw new JoinError("cancelled", "已取消");
    }
    arriving = s;
    const v = new Voice(me!.id, (to, data) => signal?.send(to, data));
    voice = v;
    v.onLink = (id, state) => {
      const before = view.get().members.find((m) => m.id === id)?.link;
      if (state !== before && state !== "connecting") log[state === "lost" ? "warn" : "info"](`和成员 ${id} 的语音${state === "lost" ? "断开了" : "接通了"}`);
      patchMember(id, { link: state });
      if (before === "lost" && state === "ok" && view.get().hosting) void askAround();
    };
    v.onControl = onControl;
    // 设备刚断开时多半还打不开，稍等一下
    v.onMicLost = () => {
      log.warn("麦克风被系统断开了，准备重新打开");
      setTimeout(() => voice === v && void recoverMic(), 1000);
    };
    v.setMicGain(settings.get().micGain);
    void v.setSpeaker(settings.get().speakerId);
    view.set({ ...lobby, phase: "room", room: s.room, selfId: me!.id, selfName: me!.name, hosting, notice: null, muted: startMuted });
    startMuted = false;
    // 先拿到麦克风权限再建立连接，否则浏览器不会给出真实的本机地址
    await v.prepare();
    await v.openMic();
    // 这期间点了离开，leave 已经告别过了
    if (mine !== run) throw new JoinError("cancelled", "已取消");
    applyTransmit();
    applyEnhance();
    micKnown = !v.micError;
    view.set({ micError: v.micError });
    retryMic(v, 0);
    const asked = me!.name;
    attach(s);
    v.chime("enter");
    log.info(`进了房间（${hosting ? "自己开的" : address.server || s.relay ? "服务器" : "朋友开的"}），成员编号 ${me!.id}，共 ${s.members.length} 人，用了 ${Date.now() - began} 毫秒`);
    if (me!.name !== asked) notify(t("房间里已经有人叫“{asked}”了，你在这里显示为“{name}”", { asked, name: me!.name }));
  } catch (e) {
    // 要密码是正常的一步，接着就会弹出输入框
    const code = e instanceof JoinError ? e.code : "";
    if (code !== "need-password") log.warn(`没能进房间${code && `（${code}）`}`, e);
    if (mine === run) leave();
    throw e;
  }
}

/** 服务器就在这台电脑上时，这样的地址别人用不了 */
const LOOPBACK = /^(127\.|localhost$)/i;

/** 接上一条新的房主连接：首次进房、断线重连、换房主后都走这里。 */
function attach(s: Signal) {
  signal = s;
  arriving = null;
  if (s.address.host !== "127.0.0.1") former = null;
  voice?.setRelay(s.relay);
  heirs.clear();
  const self = s.members.find((m) => m.id === me!.id);
  if (self) me!.name = self.name;
  link = { address: s.address, roomId: s.roomId, hostId: s.hostId, selfSeq: self?.seq ?? 0 };
  const here = new Set(s.members.map((m) => m.id));
  view.set({ selfName: me!.name, recovering: false, movedTo: null, server: s.relay && { ...s.address, host: LOOPBACK.test(s.address.host) ? s.relay.host : s.address.host }, chat: mergeChat(s.chat, view.get().chat) });
  if (s.relay) watches.forEach((_, owner) => resume.add(owner));
  for (const m of s.members) if (m.id !== me!.id && !farewells.has(m.id)) arrive(m);
  for (const m of view.get().members) if (!here.has(m.id)) expect(m.id);
  s.start({
    joined(m) {
      const known = view.get().members.some((x) => x.id === m.id);
      arrive(m);
      if (!known) voice?.chime("in");
    },
    left(id) {
      if (view.get().members.some((m) => m.id === id)) voice?.chime("out");
      depart(id);
    },
    state(id, state) {
      patchMember(id, { state });
      if (!state.share) stopWatching(id);
      else if (resume.delete(id)) startWatching(id);
    },
    chat: onChat,
    signal: onSignal,
    closed: (graceful) => void recover(graceful),
  });
  for (const m of s.members) if (m.state.share && resume.delete(m.id)) startWatching(m.id);
  publish();
  for (const c of view.get().chat) if (c.pending) s.sendChat(c.mid, c.text, c.image);
}

function arrive(m: MemberInfo) {
  clearTimeout(awaited.get(m.id));
  awaited.delete(m.id);
  const known = view.get().members.find((x) => x.id === m.id);
  if (known) {
    // 平时语音还在，这一句什么都不做；只有回到原来房主那里时才要重新接
    voice?.add(m.id, volumeOf(m.name));
    // 网络刚恢复：语音断着的马上重接，不等它自己的定时器
    if (signal?.relay || known.link === "lost") voice?.renew(m.id);
    return patchMember(m.id, m);
  }
  const members: Member[] = [...view.get().members, { ...m, link: "connecting" }];
  view.set({ members, faces: remember(view.get().faces, members) });
  voice?.add(m.id, volumeOf(m.name));
}

/** 换房主后还没露面的人：先留着语音，过一会儿还不来才移除。 */
function expect(id: number) {
  clearTimeout(awaited.get(id));
  awaited.set(id, window.setTimeout(() => depart(id), RETURN_GRACE));
}

function depart(id: number) {
  clearTimeout(awaited.get(id));
  awaited.delete(id);
  voice?.remove(id);
  loudness.delete(id);
  if (view.get().sharing) void native.shareDrop(id);
  stopWatching(id);
  const { [id]: _, ...quality } = view.get().quality;
  view.set({ members: view.get().members.filter((m) => m.id !== id), quality });
}

const remember = (faces: RoomView["faces"], members: Member[]) => ({ ...faces, ...Object.fromEntries(members.map((m) => [m.name, m.state.avatar])) });

function patchMember(id: number, patch: Partial<Member>) {
  const v = view.get();
  const members = v.members.map((m) => (m.id === id ? { ...m, ...patch } : m));
  view.set({ members, ...(patch.state && { faces: remember(v.faces, members) }) });
}

export function leave() {
  if (view.get().phase === "room") log.info("离开房间");
  run++;
  watches.forEach((w) => w.close());
  watches.clear();
  resume.clear();
  (signal ?? arriving)?.bye();
  voice?.close();
  awaited.forEach((t) => clearTimeout(t));
  awaited.clear();
  heirs.clear();
  farewells.clear();
  loudness.clear();
  told.clear();
  signal = arriving = voice = me = null;
  former = null;
  rank = 0;
  clearTimeout(micTimer);
  // 正在启动的共享也作废
  shareTurn++;
  void native.stopShare();
  void native.closeRoom();
  view.set(lobby);
}

function publish() {
  const v = view.get();
  if (!me) return;
  me.state = { muted: v.muted || !!v.micError, deaf: v.deafened, share: v.sharing, avatar: settings.get().avatar };
  signal?.setState(me.state);
}

// ---------- 断线恢复和房主交接 ----------

async function recover(graceful: boolean) {
  const mine = ++run;
  const began = Date.now();
  const old = link;
  const active = () => mine === run && !!me && !!voice;
  signal = null;
  lastAlive = 0;
  view.set({ recovering: true });
  log.warn(`和${view.get().server ? "服务器" : "房主"}断开了（${graceful ? "对方主动关闭" : "意外断线"}），开始恢复`);
  // 自己就是房主却断开了：多半是电脑睡了一觉，房间还在；不在了就重新开一个
  let own = view.get().hosting;
  const wasHost = !!own;
  view.set({ hosting: null });
  if (farewells.has(old.hostId)) graceful = true;
  if (graceful) depart(old.hostId);
  farewells.forEach(depart);

  // 等待期间还可能有人离开，所以每次都重新排
  const line = () =>
    [...view.get().members, { id: me!.id, seq: old.selfSeq, canHost: me!.canHost }]
      .filter((m) => m.canHost && (m.id !== old.hostId || wasHost))
      .sort((a, b) => a.seq - b.seq);

  const cutOff = () => {
    const others = view.get().members.filter((m) => m.id !== old.hostId);
    return others.length > 0 && others.every((m) => m.link !== "ok");
  };

  let claimed = false;
  const join = async (address: Address, timeout: number) => {
    let won = false;
    const claim = () => !claimed && !signal && active() && (claimed = won = true);
    const s = await Signal.connect(address, me!, old.roomId, timeout, claim).catch(() => null);
    if (won) claimed = false;
    if (!s) return false;
    if (active()) {
      attach(s);
      if (own && address.port === own.port && (address.host === "127.0.0.1" || own.addresses.some((a) => a.ip === address.host))) {
        view.set({ hosting: own });
        hostedAt = Date.now();
        void askAround();
      } else if (own) void native.closeRoom(); // 去了别人那里，自己的不能还开着，否则有人会搬进来
      own = null;
      log.info(`恢复了，用了 ${Date.now() - began} 毫秒，共 ${s.members.length} 人`);
    } else s.close();
    return true;
  };

  const limit = view.get().server ? SERVER_LIMIT : RECOVER_LIMIT;
  const searching = () => active() && !signal && Date.now() - began < limit;
  if (own && (await join({ host: "127.0.0.1", port: own.port }, 1500))) return;
  // 原房主也许只是网络闪断。连一个已关闭的端口要等上两秒，所以单独进行，不耽误换房主
  if (!graceful && !wasHost)
    void (async () => {
      while (searching() && !(await join(old.address, 2500))) await sleep(300);
    })();

  while (searching()) {
    if (graceful && !line().length) {
      leave();
      return notify("房主离开了，房间已关闭");
    }
    if (!isNative && heirs.size) return view.set({ movedTo: newPage([...heirs.values()][0]) });
    // 有人已经接任：他有几个地址就同时试几个
    for (const [id, options] of [...heirs]) {
      const gone = new Promise<boolean>((r) => abandon.set(id, () => r(false)));
      if (await Promise.race([any(options.map((a) => join(a, 3000))), gone])) return;
    }
    if (!searching()) break;

    const waited = Date.now() - began;
    const turn = wasHost ? 0 : line().findIndex((m) => m.id === me!.id);
    const patience = graceful || wasHost ? 0 : cutOff() ? CUT_OFF_WAIT : 1000;
    if (turn >= 0 && waited >= patience + turn * HEIR_TURN && Date.now() - lastAlive > 3000) {
      // 先问一圈：如果别人都还连着房主，那是自己网络的问题，不该另起炉灶
      voice!.tellAll({ t: "host?" });
      await sleep(graceful ? 50 : 500);
      if (!searching() || !(graceful || Date.now() - lastAlive > 3000)) continue;
      own = null; // 下面会开一个新的，旧的自然就关了
      if (await inherit(old.roomId, join)) {
        if (!view.get().hosting) return;
        if (!wasHost) [rank, former] = [old.selfSeq, graceful ? null : { address: old.address, id: old.hostId }];
        if (former) void seekFormer(former);
        return;
      }
    }
    await sleep(150);
  }
  if (active() && !signal) {
    log.error(`${Math.round((Date.now() - began) / 1000)} 秒内没能恢复，放弃了`);
    leave();
    notify(limit === SERVER_LIMIT ? "服务器一直没有回应，已离开房间" : "和房间的连接断开了，没能恢复", true);
  }
}

let moving = false;
/**
 * 关掉自己的房间，带着大家去另一位房主那里。先连上对方、告诉大家去哪里，再关自己的，
 * 否则连不上时两头落空，别人也会以为房主走了，又选出一个新的。
 */
async function moveTo(options: Address[]): Promise<"moved" | "gone" | "failed"> {
  const mine = run;
  const still = () => mine === run && !!me && !!signal && !!view.get().hosting;
  if (moving || !still()) return "failed";
  moving = true;
  try {
    let taken = false;
    const claim = () => !taken && still() && (taken = true);
    const tries = options.map((a) => Signal.connect(a, me!, link.roomId, 2500, claim));
    const s = await Promise.any(tries).catch((e: AggregateError) => e.errors as unknown[]);
    if (Array.isArray(s)) return s.some((e) => e instanceof JoinError && e.code === "other-room") ? "gone" : "failed";
    if (still()) {
      voice?.tellAll({ t: "host", port: s.address.port, addrs: [s.address.host] });
      // 等这句话送到
      await sleep(200);
    }
    if (!still()) {
      s.bye();
      return "failed";
    }
    run++;
    log.info(`把房间并到 ${s.hostId} 那里，那边有 ${s.members.length} 人`);
    signal!.close();
    view.set({ hosting: null });
    // 在我房间里的人会当我走了，再和我重新接一次语音。我这边也重新接，两边才对得上
    for (const m of view.get().members) if (!awaited.has(m.id)) voice?.remove(m.id);
    void native.closeRoom();
    attach(s);
    return "moved";
  } finally {
    moving = false;
  }
}

/**
 * 接任以后继续找原来的房主。他只是断网了一会儿的话，房间还开着，里面只剩他自己；
 * 也可能断网的其实是我，别人都还在他那里。不管哪一种，都并回他的房间，免得一直分成两边。
 */
async function seekFormer({ address, id }: Former) {
  const mine = run;
  const began = Date.now();
  for (let wait = 3000; Date.now() - began < FORMER_LIMIT; wait = Math.min(wait * 1.5, 30_000)) {
    await sleep(wait);
    if (mine !== run) return;
    // 他已经到我这里来了，他那边就算还开着也没人管（0.9.6 及以前会这样）
    if (view.get().members.some((m) => m.id === id) && !awaited.has(id)) return;
    const result = await moveTo([address]);
    if (result === "moved") notify("原来的房主又连上了，已经回到他的房间");
    // gone：他重新打开了软件，原来的房间已经没有了
    if (result !== "failed") return;
  }
}

/** 新房主的网页地址，优先选和当前网址同一个网段的。 */
function newPage(options: Address[]) {
  const net = location.hostname.split(".")[0];
  const a = options.find((o) => o.host.split(".")[0] === net) ?? options[0];
  const { name, avatar, language } = settings.get();
  return `https://${a.host}:${a.port}/#${new URLSearchParams({ name, avatar, language })}`;
}

/** 由自己接任房主，沿用房间编号、密码和聊天记录。 */
async function inherit(roomId: string, join: (a: Address, timeout: number) => Promise<boolean>): Promise<boolean> {
  const v = view.get();
  try {
    const hosted = await native.createRoom({
      name: v.room,
      password: me!.password,
      hostName: me!.name,
      hostId: me!.id,
      id: roomId,
      chat: v.chat.filter((c) => !c.pending),
    });
    const joined = !!me && !signal && (await join({ host: "127.0.0.1", port: hosted.port }, 3000));
    // 准备期间可能已经连回原房主，那就不用接任了
    if (!joined || signal?.address.host !== "127.0.0.1" || signal.address.port !== hosted.port) {
      void native.closeRoom();
      return !!signal;
    }
    view.set({ hosting: hosted });
    hostedAt = Date.now();
    announce();
    log.info("接任房主");
    if (view.get().members.length) notify("房主离开了，现在由你接任");
    return true;
  } catch (e) {
    log.warn("接任房主失败", e);
    return false;
  }
}

/**
 * 房主断了一阵又回来：问问大家现在在哪个房间，别人可能已经接任了。多问几次，因为语音刚通时话还送不到。
 * 0.9.6 及以前的接任人只有被问到才会说。
 */
async function askAround() {
  const mine = run;
  for (let i = 0; i < 6 && mine === run && view.get().hosting; i++) {
    voice?.tellAll({ t: "host?" });
    await sleep(2000);
  }
}

function announce(to?: number) {
  const h = view.get().hosting;
  if (!h) return;
  const msg: Control = { t: "host", port: h.port, addrs: h.addresses.map((a) => a.ip) };
  if (to) voice?.tell(to, msg);
  else voice?.tellAll(msg);
}

let giveWay = 0;
function onControl(from: number, msg: Control) {
  if (msg.t === "host?") {
    if (view.get().hosting && signal) announce(from);
    else if (signal) voice?.tell(from, { t: "alive" });
  } else if (msg.t === "bye") {
    farewells.add(from);
    heirs.delete(from);
    abandon.get(from)?.();
    // 连着房主时由房主通知；正在找新房主时只能靠自己
    if (!signal && view.get().recovering) depart(from);
  } else if (msg.t === "alive") lastAlive = Date.now();
  else if (msg.t === "host" && Array.isArray(msg.addrs)) {
    const { hosting, members } = view.get();
    const options = msg.addrs.slice(0, 8).map((host) => ({ host: String(host), port: Number(msg.port) }));
    // 说的就是我这里：他正带着大家过来
    if (hosting && options.some((o) => o.port === hosting.port && hosting.addresses.some((a) => a.ip === o.host))) return;
    heirs.set(from, options);
    if (!hosting || !signal) return;
    const known = members.find((m) => m.id === from);
    // 两个人都接任了：进房早的那位说了算。但要是一直没人进得来自己这边，就别再占着了
    const alone = () => Date.now() - hostedAt > LONELY && view.get().members.every((m) => awaited.has(m.id));
    const tell = () => {
      if (Date.now() - (told.get(from) ?? 0) < 2000) return;
      told.set(from, Date.now());
      announce(from);
    };
    // 连不到他那里，就反过来请他到我这里；否则是他没听到，再说一次，让他过来
    if (alone() || (known && known.seq < rank)) return void moveTo(options).then((r) => r === "failed" && tell());
    tell();
    // 他要是一直进不来，语音也会跟着断，以后就没机会再说了。到时候还是没人，就自己过去
    const mine = run;
    clearTimeout(giveWay);
    giveWay = window.setTimeout(() => mine === run && view.get().hosting && alone() && void moveTo(options), LONELY + 1000);
  }
}

/** 任意一个成功就算成功。 */
async function any(jobs: Promise<boolean>[]): Promise<boolean> {
  return Promise.any(jobs.map((j) => j.then((ok) => ok || Promise.reject()))).then(
    () => true,
    () => false,
  );
}

// ---------- 聊天 ----------

function mergeChat(history: ChatEntry[], mine: ChatItem[]): ChatItem[] {
  const all = new Map<string, ChatItem>(mine.map((c) => [c.mid, c]));
  // 本地可能还留着房主那边已经清掉的图片
  for (const c of history) all.set(c.mid, { ...c, image: c.image ?? all.get(c.mid)?.image });
  return [...all.values()].sort((a, b) => Number(!!a.pending) - Number(!!b.pending) || a.at - b.at);
}

export function sendChat(text: string, image?: string) {
  if (!me || (!text.trim() && !image)) return;
  const item: ChatItem = { mid: crypto.randomUUID(), from: me.id, name: me.name, at: Date.now(), text: text.trim(), image, pending: true };
  view.set({ chat: [...view.get().chat, item] });
  // 断线期间先留着，连上后会自动补发
  signal?.sendChat(item.mid, item.text, image);
}

function onChat(c: ChatEntry) {
  const v = view.get();
  const mine = c.from === me?.id;
  const unseen = !mine && !(settings.get().chatOpen && document.hasFocus());
  view.set({ chat: mergeChat([c], v.chat), unread: unseen ? v.unread + 1 : v.unread });
  if (unseen) voice?.chime("chat");
}

export const markRead = () => view.get().unread && view.set({ unread: 0 });

// ---------- 麦克风和音量 ----------

function applyTransmit() {
  const v = view.get();
  const s = settings.get();
  voice?.setTransmitting(!v.muted && !v.deafened && (s.mode !== "talk" || v.talking));
  voice?.setThreshold(s.mode === "voice" ? s.threshold / 100 : null);
}

function applyEnhance() {
  voice?.setEnhance(settings.get().enhance);
}

export function toggleMute() {
  const v = view.get();
  // 麦克风用不了的时候，按钮上写的是“开麦”：就照着去打开它，而不是改成静音
  if (v.micError) {
    micKnown = true;
    view.set({ muted: false, deafened: false });
    voice?.setDeafened(false);
    return void reopenMic().then(() => {
      const { micError } = view.get();
      if (micError) return notify(micError, true);
      applyTransmit();
      voice?.chime("unmute");
      publish();
    });
  }
  // 关掉耳机时点麦克风，说明想恢复通话
  view.set(v.deafened ? { deafened: false, muted: false } : { muted: !v.muted });
  afterToggle(!view.get().muted);
}

export function toggleDeafen() {
  view.set({ deafened: !view.get().deafened });
  afterToggle(!view.get().deafened);
}

function afterToggle(on: boolean) {
  voice?.setDeafened(view.get().deafened);
  voice?.chime(on ? "unmute" : "mute");
  applyTransmit();
  publish();
}

export function setMicGain(percent: number) {
  settings.set({ micGain: percent });
  voice?.setMicGain(percent);
}

export function setVolume(member: Member, percent: number) {
  settings.set({ volumes: { ...settings.get().volumes, [member.name]: percent } });
  voice?.setVolume(member.id, percent);
}

/** 在大厅里打开设置时临时接上的麦克风，只用来试音，关掉设置就断开 */
let trial: Voice | null = null;

/** 设置界面开着：静音时也让电平条动起来，方便试麦克风。麦克风接好后返回。 */
export async function setPreview(on: boolean) {
  if (!on && trial) {
    trial.close();
    if (voice === trial) voice = null;
    trial = null;
    loudness.clear();
    return view.set({ micError: null });
  }
  if (voice || !on) return voice?.setPreview(on);
  const s = settings.get();
  const v = (voice = trial = new Voice(view.get().selfId, () => {}));
  v.setPreview(true);
  v.setMicGain(s.micGain);
  void v.setSpeaker(s.speakerId);
  await v.prepare();
  await v.openMic();
  if (voice !== v) return;
  applyTransmit();
  applyEnhance();
  view.set({ micError: v.micError });
}

export function setMonitor(on: boolean) {
  view.set({ monitoring: on });
  voice?.setMonitor(on);
}

let applied = settings.get();
settings.subscribe(() => {
  const s = settings.get();
  const old = applied;
  applied = s;
  const changed = (...keys: (keyof typeof s)[]) => keys.some((k) => s[k] !== old[k]);
  if (changed("mode", "talkKey", "muteKey", "deafenKey")) syncHotkeys();
  if (changed("mode", "threshold")) applyTransmit();
  if (changed("enhance")) applyEnhance();
  if (changed("avatar")) publish();
  if (changed("closeTo")) void native.setOnClose(s.closeTo);
  if (changed("mode", "language")) driveTray();
  if (changed("speakerId")) void voice?.setSpeaker(s.speakerId);
  if (changed("micId", "echoCancel", "noise")) void recoverMic();
});

/** 用户知道自己的麦克风是开着的：它好过，或者他自己点过“开麦” */
let micKnown = false;
let micTimer = 0;

async function reopenMic(tries = 0) {
  const v = voice;
  if (!v) return;
  await v.openMic();
  if (voice !== v) return;
  if (view.get().micError !== v.micError) {
    view.set({ micError: v.micError });
    publish();
  }
  retryMic(v, tries);
}

/** 正被别的程序占着，或者设备还没准备好：过一会儿再试几次 */
function retryMic(v: Voice, tries: number) {
  clearTimeout(micTimer);
  if (v.micBusy && tries < 5) micTimer = window.setTimeout(() => voice === v && void recoverMic(tries + 1), 3000 * 2 ** tries);
}

/** 不是用户自己点的，而是设备回来了。之前界面上一直显示关着麦，不能一声不响就把声音发出去。 */
async function recoverMic(tries = 0) {
  const before = view.get();
  await reopenMic(tries);
  const v = view.get();
  if (v.phase !== "room" || !before.micError || v.micError || v.muted || v.deafened) return;
  if (micKnown) {
    voice?.chime("unmute");
    return notify("麦克风恢复了，别人又能听到你了");
  }
  micKnown = true;
  view.set({ muted: true });
  applyTransmit();
  publish();
  notify("麦克风接好了，点“开麦”就能说话");
}

/** 插上或拔掉了设备。 */
async function onDevices() {
  const v = voice;
  if (!v) return;
  const s = settings.get();
  void v.checkSpeaker(s.speakerId);
  if (view.get().micError) return recoverMic();
  // 选的麦克风刚才不在，暂时用着默认的；现在它回来了
  if (v.micAstray && (await present("audioinput", s.micId)) && voice === v) void reopenMic();
}

let binding = false;
/** 正在设置快捷键时先停用，否则按下去会立刻触发。 */
export function pauseHotkeys(on: boolean) {
  binding = on;
  syncHotkeys();
}

function syncHotkeys() {
  const s = settings.get();
  void native.setHotkeys(binding ? {} : { talk: s.mode === "talk" ? s.talkKey : null, mute: s.muteKey, deafen: s.deafenKey });
  view.set({ talking: false });
  applyTransmit();
}

// ---------- 屏幕共享 ----------

/** 每次开始、停止、离开都加一：启动要一两秒，这期间变了主意的话，启动好了也要停掉 */
let shareTurn = 0;
let starting: Promise<void> = Promise.resolve();
/** 刚启动就停了的原因：窗口在这一两秒里被关掉了 */
let endedEarly = "";

export async function startShare(source: string, options: ShareOptions) {
  const turn = ++shareTurn;
  // 上一次的还没启动完，等它有了结果再说，免得把新的停掉
  const before = starting;
  let done = () => {};
  starting = new Promise((r) => (done = r));
  await before;
  try {
    if (turn !== shareTurn) return;
    endedEarly = "";
    const info = await native.startShare(source, options);
    if (turn !== shareTurn) return await native.stopShare();
    if (endedEarly) throw endedEarly;
    show(info, options);
  } catch (e) {
    log.warn("共享没能开始", e);
    throw e;
  } finally {
    done();
  }
}

function show({ width, height, fps, audio }: ShareInfo, options: ShareOptions) {
  // 不写 dynamic: false 的话，服务器会当作旧版软件，按网速来要求降低码率
  view.set({ sharing: { width, height, fps, audio, kbps: options.kbps, dynamic: false }, shareStats: null });
  publish();
  if (options.audio && !audio) notify("录不到电脑的声音，这次只共享画面", true);
}

export function stopShare() {
  shareTurn++;
  void native.stopShare();
  view.set({ sharing: null, shareStats: null });
  publish();
}

function patchWatch(owner: number, patch: { ready: boolean; stream: MediaStream } | null) {
  const others = view.get().watching.filter((w) => w.owner !== owner);
  const at = view.get().watching.findIndex((w) => w.owner === owner);
  if (patch) others.splice(at < 0 ? others.length : at, 0, { owner, ...patch });
  view.set({ watching: others });
}

export function startWatching(owner: number) {
  stopWatching(owner);
  if (!signal) return notify("正在重新连接，稍后再试", true);
  const w: Watch = new Watch(
    owner,
    (data) => signal?.send(owner, data),
    () => watches.get(owner) === w && patchWatch(owner, { ready: true, stream: w.stream }),
    (reason) => {
      if (watches.get(owner) !== w) return;
      stopWatching(owner);
      notify(reason, true);
    },
  );
  watches.set(owner, w);
  patchWatch(owner, { ready: false, stream: w.stream });
}

export function stopWatching(owner: number) {
  resume.delete(owner);
  const w = watches.get(owner);
  if (!w) return;
  signal?.send(owner, { k: "unwatch" });
  w.close();
  watches.delete(owner);
  patchWatch(owner, null);
}

export const watchStats = (owner: number) => watches.get(owner)?.stats();

async function onSignal(from: number, data: SignalData) {
  switch (data.k) {
    case "watch":
      try {
        const sdp = await native.shareAccept(from, data.sdp);
        signal?.send(from, { k: "watch-answer", sid: data.sid, sdp });
      } catch (e) {
        log.warn(`没能让 ${from} 看到共享`, e);
        signal?.send(from, { k: "watch-error", sid: data.sid, reason: errorText(e) });
      }
      return;
    case "unwatch":
      return void native.shareDrop(from);
    case "audience":
      return void native.shareAudience(data.viewers, data.kbps, data.slow ?? false);
    case "watch-answer":
      if (watches.get(from)?.sid === data.sid) await watches.get(from)!.answer(data.sdp);
      return;
    case "watch-error":
      if (watches.get(from)?.sid === data.sid) watches.get(from)!.fail(data.reason);
      return;
    default:
      return void voice?.signal(from, data);
  }
}

// ---------- 电平条和谁在说话 ----------

const PULSE = 50;
const loudness = new Map<number, Loudness>();
const bars = new Map<HTMLElement, { id: number; pose: (level: number) => string }>();
/** 窗口最小化了，或者被全屏游戏整个挡住 */
let covered = false;
const watched = () => !covered && !document.hidden;

/** 让一个电平条跟着某人的声音动；返回取消的函数。 */
export function showLevel(id: number, el: HTMLElement, pose: (level: number) => string) {
  bars.set(el, { id, pose });
  return () => void bars.delete(el);
}

const speaking = (id: number) => !!loudness.get(id)?.speaking;

/** 全软件只有这一处定时读响度。没人看就不读，也不改界面，这样挂在后台时几乎不占资源。 */
function pulse() {
  const v = voice;
  if (!v) return;
  const drawing = bars.size > 0 && watched();
  if (!drawing && !settings.get().overlay) return;
  const now = performance.now();
  for (const id of [view.get().selfId, ...view.get().members.map((m) => m.id)]) {
    let l = loudness.get(id);
    if (!l) loudness.set(id, (l = new Loudness()));
    l.update(v.power(id), now);
  }
  if (!drawing) return;
  // 窗口没在用时不补中间帧（见 style.css），按音量条的十二格走就够了
  const steps = document.documentElement.dataset.active === "false" ? 12 : 100;
  bars.forEach(({ id, pose }, el) => {
    const l = loudness.get(id);
    if (!l) return;
    // 太小的变化看不出来，不值得动一次
    const at = String(Math.round(l.shown * steps) / steps);
    if (el.dataset.level !== at) {
      el.dataset.level = at;
      (el.firstElementChild as HTMLElement).style.transform = pose(Number(at));
    }
    const name = el.closest<HTMLElement>("[data-voice]");
    if (name && name.dataset.speaking !== String(l.speaking)) name.dataset.speaking = String(l.speaking);
  });
}

// ---------- 悬浮窗 ----------

export type OverlayRow = { id: number; name: string; avatar?: string; speaking: boolean; muted: boolean };

function overlayRows(): OverlayRow[] {
  const v = view.get();
  const off = v.muted || v.deafened || !!v.micError;
  return [
    { id: v.selfId, name: v.selfName, avatar: settings.get().avatar, muted: off, speaking: !off && speaking(v.selfId) },
    ...v.members.map((m) => ({ id: m.id, name: m.name, avatar: m.state.avatar, muted: !!m.state.muted, speaking: speaking(m.id) })),
  ];
}

let overlayOn = "";
let overlaySent = "";
/** 只在进了房间时显示；内容有变化才发送。 */
function driveOverlay() {
  const s = settings.get();
  const want = s.overlay && view.get().phase === "room" ? s.overlayCorner : "";
  if (want !== overlayOn) {
    overlayOn = want;
    overlaySent = "";
    void native.setOverlay(want || null).catch((e) => {
      log.warn("悬浮窗打不开", e);
      notify(errorText(e), true);
    });
  }
  if (!want) return;
  const rows = overlayRows();
  const text = JSON.stringify(rows);
  if (text === overlaySent) return;
  overlaySent = text;
  void native.sendOverlay(rows);
}

/** 这个快捷键在输入框里会不会打出字，或者改动已经打好的字。鼠标键、F1–F24、单独的 Ctrl 等键和 Ctrl、Alt 的组合都不会 */
function typesText(name: HotKeyName) {
  const s = settings.get();
  const k = { talk: s.talkKey, mute: s.muteKey, deafen: s.deafenKey }[name];
  if (!k || k.ctrl || k.alt) return false;
  const c = k.code;
  // 退格、空格、方向键和删除这些，小键盘，字母数字，各种符号
  return c === 8 || c === 9 || c === 13 || (c >= 0x20 && c <= 0x2e) || (c >= 0x30 && c <= 0x5a) || (c >= 0x60 && c <= 0x6f) || c >= 0xba;
}

// ---------- 启动 ----------

function initWeb() {
  // 有的电脑第一次建立连接时浏览器会卡一下，打开网页时先做掉，别等到进房间
  setTimeout(() => new RTCPeerConnection().close(), 300);
  // 换房主时从旧网址带过来的昵称、头像和语言
  const from = new URLSearchParams(location.hash.slice(1));
  const name = from.get("name");
  if (name) settings.set({ name: name.slice(0, 24), avatar: from.get("avatar")?.slice(0, 24) ?? "" });
  const language = from.get("language");
  if (language === "zh" || language === "en") settings.set({ language });
  startMuted = from.get("muted") === "1";
  // 直接关掉网页时也告个别，免得别人那里还留着一会儿
  window.addEventListener("pagehide", leave);
  if (location.hash) history.replaceState(null, "", "/");
  if (settings.get().mode === "talk") settings.set({ mode: "open" });
}

/** 鼠标停在托盘图标上，看得到在哪个房间、麦克风开没开 */
let traySent = "";
function driveTray() {
  const v = view.get();
  const room = v.phase === "room";
  const muted = room && (v.muted || v.deafened || !!v.micError);
  const mic = t(muted ? "已静音" : settings.get().mode === "talk" ? "按键说话" : "麦克风开着");
  const tip = room ? t("PixelTalkie：在“{room}”里，{mic}", { room: v.room, mic }) + (v.sharing ? t("，正在共享屏幕") : "") : "PixelTalkie";
  const labels: [string, string, string, string] = [t("打开 PixelTalkie"), t("静音"), t("离开房间"), t("退出")];
  const key = `${muted} ${tip} ${labels}`;
  if (key === traySent) return;
  traySent = key;
  void native.setTray({ tip, room, muted, labels });
}

export function init() {
  setInterval(pulse, PULSE);
  void native.onCovered((on) => (covered = on));
  if (isNative) {
    setInterval(driveOverlay, 100);
    // 悬浮窗刚打开时还没有内容，它准备好后会来要
    void native.onOverlayReady(() => (overlaySent = ""));
    void native.setOnClose(settings.get().closeTo);
    driveTray();
    view.subscribe(driveTray);
    void native.onTray((item) => {
      if (view.get().phase !== "room") return;
      if (item === "leave") return leave();
      toggleMute();
      // 系统点一下就自己打勾。麦克风本来就用不了时状态没变，也要把勾改回来
      traySent = "";
      driveTray();
    });
  } else initWeb();
  syncHotkeys();
  void native.onClosing(leave);
  void native.onHotkey((name, down) => {
    if (view.get().phase !== "room") return;
    // 正在本软件里打字，不是想按快捷键。不会打出字来的键照样有效
    if (down && typesText(name) && document.hasFocus() && document.activeElement?.matches("input:not([type=range]):not([type=checkbox]), textarea")) return;
    if (name === "mute") return toggleMute();
    if (name === "deafen") return toggleDeafen();
    view.set({ talking: down });
    applyTransmit();
  });
  void native.onShareStats((shareStats) => view.get().sharing && watched() && view.set({ shareStats }));
  void native.onShareEnded((reason) => {
    if (!view.get().sharing) return void (endedEarly = reason);
    stopShare();
    notify(t("共享已停止：{reason}", { reason: say(reason) }), true);
  });
  navigator.mediaDevices.addEventListener("devicechange", () => void onDevices());
  setInterval(async () => {
    const v = voice;
    if (!v || !watched()) return;
    const list = await Promise.all(view.get().members.map(async (m) => [m.id, await v.quality(m.id)] as const));
    if (voice === v) view.set({ quality: Object.fromEntries(list.filter((x): x is [number, Quality] => !!x[1])) });
  }, 2000);
}
