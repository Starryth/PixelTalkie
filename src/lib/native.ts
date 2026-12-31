// 与 Rust 后端之间的全部接口
import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import { emitTo, listen as tauriListen } from "@tauri-apps/api/event";

/** 在浏览器里打开时没有 Rust 后端：不能当房主、不能共享屏幕、没有全局快捷键。 */
export const isNative = "__TAURI_INTERNALS__" in window;

const invoke = <T,>(cmd: string, args?: Record<string, unknown>, web?: T): Promise<T> =>
  isNative ? tauriInvoke<T>(cmd, args) : web !== undefined ? Promise.resolve(web) : Promise.reject("网页版不支持这个功能");
const listen: typeof tauriListen = (name, f) => (isNative ? tauriListen(name, f) : Promise.resolve(() => {}));

export type LocalAddress = { ip: string; network: string };
/** 通往自建服务器的加密通道：页面连本机的 port，fingerprint 是服务器证书的指纹 */
export type Tunnel = { port: number; fingerprint: string; ip: string };
export type Hosted = { port: number; addresses: LocalAddress[]; web: boolean };
export type FoundRoom = {
  id: string;
  name: string;
  hostName: string;
  /** 房主选的头像，旧版本没有 */
  avatar: string;
  address: string;
  port: number;
  locked: boolean;
  count: number;
  network: string;
};
export type Source = {
  id: string;
  kind: "monitor" | "window";
  title: string;
  width: number;
  height: number;
  thumb: string | null;
};
export type HotKey = { code: number; label: string; ctrl?: boolean; alt?: boolean; shift?: boolean };
export type HotKeyName = "talk" | "mute" | "deafen";
export type RoomSetup = {
  name: string;
  password: string;
  hostName: string;
  hostId: number;
  id?: string;
  chat?: ChatEntry[];
};
export type ChatEntry = { mid: string; from: number; name: string; at: number; text: string; image?: string };
/** dynamic：网速不够时自动降低码率，kbps 是上限；关掉就一直用 kbps */
export type ShareOptions = { height: number; fps: number; kbps: number; dynamic: boolean; audio: boolean };
export type ShareInfo = { width: number; height: number; fps: number; audio: boolean; encoder: string };
export type ShareStats = {
  viewers: number;
  fps: number;
  kbps: number;
  targetKbps: number;
  audioPeak: number;
  width: number;
  height: number;
  /** 有观众的网速跟不上现在的码率 */
  slow: boolean;
};

export const native = {
  createRoom: (setup: RoomSetup) => invoke<Hosted>("create_room", { setup }),
  closeRoom: () => invoke<void>("close_room", {}, null!),
  openTunnel: (host: string, port: number) => invoke<Tunnel>("open_tunnel", { host, port }),
  foundRooms: () => invoke<FoundRoom[]>("found_rooms"),
  localAddresses: () => invoke<LocalAddress[]>("local_addresses", {}, []),
  listSources: () => invoke<Source[]>("list_sources"),
  startShare: (source: string, options: ShareOptions) => invoke<ShareInfo>("start_share", { source, options }),
  stopShare: () => invoke<void>("stop_share", {}, null!),
  shareAccept: (viewer: number, offer: string) => invoke<string>("share_accept", { viewer, offer }),
  shareDrop: (viewer: number) => invoke<void>("share_drop", { viewer }, null!),
  shareAudience: (viewers: number, kbps: number, slow: boolean) => invoke<void>("share_audience", { viewers, kbps, slow }, null!),
  setHotkeys: (keys: Partial<Record<HotKeyName, HotKey | null>>) => invoke<void>("set_hotkeys", { keys }, null!),
  openLink: async (url: string) => {
    if (isNative) return invoke<void>("open_link", { url });
    window.open(url, "_blank", "noopener,noreferrer");
  },
  setOverlay: (corner: string | null) => invoke<void>("set_overlay", { corner }),
  sendOverlay: (rows: unknown) => emitTo("overlay", "overlay-rows", rows),
  onOverlayRows: (f: (rows: any) => void) => listen("overlay-rows", (e) => f(e.payload)),
  overlayReady: () => emitTo("main", "overlay-ready"),
  onOverlayReady: (f: () => void) => listen("overlay-ready", f),
  writeLog: (level: string, text: string) => invoke<void>("write_log", { level, text }, null!),
  /** 把日志存进“下载”文件夹，返回文件的位置 */
  exportLog: () => invoke<string>("export_log"),
  /** 在资源管理器里显示刚导出的日志 */
  showLog: () => invoke<void>("show_log", {}, null!),
  /** 点关闭时怎么办 */
  setOnClose: (choice: "ask" | "tray" | "quit") => invoke<void>("set_on_close", { choice }, null!),
  /** labels 依次是打开、静音、离开、退出 */
  setTray: (status: { tip: string; room: boolean; muted: boolean; labels: [string, string, string, string] }) => invoke<void>("set_tray", { status }, null!),
  /** 在托盘图标的菜单里点了静音或离开房间 */
  onTray: (f: (item: "mute" | "leave") => void) => listen<"mute" | "leave">("tray", (e) => f(e.payload)),
  /** 第一次点关闭，要问一下 */
  onCloseAsked: (f: () => void) => listen("close-asked", f),
  /** 软件要退出了：有零点几秒时间和大家告别 */
  onClosing: (f: () => void) => listen("app-closing", f),
  /** 主窗口现在看不看得见：缩到托盘、最小化或被全屏游戏挡住时为 true */
  onCovered: (f: (covered: boolean) => void) => listen<boolean>("covered", (e) => f(e.payload)),
  onHotkey: (f: (name: HotKeyName, down: boolean) => void) =>
    listen<{ name: HotKeyName; down: boolean }>("hotkey", (e) => f(e.payload.name, e.payload.down)),
  onShareEnded: (f: (reason: string) => void) => listen<string>("share-ended", (e) => f(e.payload)),
  onShareStats: (f: (s: ShareStats) => void) => listen<ShareStats>("share-stats", (e) => f(e.payload)),
};

export const DEFAULT_PORT = 47800;

export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  return e instanceof Error ? e.message : String(e);
}
