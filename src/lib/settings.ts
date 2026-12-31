import type { HotKey, ShareOptions } from "./native";
import { Store } from "./store";

export type Corner = "left-top" | "right-top" | "left-bottom" | "right-bottom";

export type Settings = {
  name: string;
  /** 选的头像编号，见 ui/faces.ts。空的就按昵称生成 */
  avatar: string;
  micId: string;
  speakerId: string;
  /** 百分比，100 为原始音量 */
  micGain: number;
  echoCancel: boolean;
  /** 强力：用 RNNoise 去掉键盘声，会多约 20 毫秒延迟 */
  noise: "off" | "normal" | "strong";
  autoGain: boolean;
  /** 人声增强：去掉低频轰鸣，让咬字更清楚 */
  enhance: boolean;
  /** 一直开着、声音够大才发、按住才发 */
  mode: "open" | "voice" | "talk";
  /** 语音感应的门槛，0–100，和电平条同一刻度 */
  threshold: number;
  talkKey: HotKey;
  muteKey: HotKey | null;
  deafenKey: HotKey | null;
  chatOpen: boolean;
  /** 外观：跟随系统、浅色、深色 */
  theme: "auto" | "light" | "dark";
  textSize: "auto" | "small" | "large";
  /** 界面语言：跟随系统、中文、英文 */
  language: "auto" | "zh" | "en";
  /** 点关闭时：问一下、缩到托盘、直接退出 */
  closeTo: "ask" | "tray" | "quit";
  /** 游戏内悬浮窗，显示谁在说话 */
  overlay: boolean;
  overlayCorner: Corner;
  /** 按昵称记住每个人的音量 */
  volumes: Record<string, number>;
  /** kbps 为 null 就用推荐值，见 lib/quality.ts；数字是自己调的 */
  share: Omit<ShareOptions, "kbps"> & { kbps: number | null };
  lastAddress: string;
  /** 最近用地址加入过的房间 */
  recent: { room: string; address: string }[];
  /** 大厅里停在哪一页 */
  lobby: "near" | "server";
  /** 连过的自建服务器。密码只存在这台电脑上 */
  servers: { address: string; name: string; password: string }[];
};

/** 以前叫 Contact 时定的，换了大家的设置就没了 */
const KEY = "contact.settings";
const defaults: Settings = {
  name: "",
  avatar: "",
  micId: "",
  speakerId: "",
  micGain: 100,
  echoCancel: true,
  noise: "strong",
  autoGain: true,
  enhance: true,
  mode: "open",
  threshold: 35,
  talkKey: { code: 0x56, label: "V" },
  muteKey: null,
  deafenKey: null,
  chatOpen: true,
  theme: "auto",
  textSize: "auto",
  language: "auto",
  closeTo: "ask",
  overlay: false,
  overlayCorner: "left-top",
  volumes: {},
  share: { height: 1080, fps: 30, kbps: null, dynamic: true, audio: true },
  lastAddress: "",
  recent: [],
  lobby: "near",
  servers: [],
};

function load(): Settings {
  try {
    const saved = JSON.parse(localStorage.getItem(KEY) ?? "{}");
    // 0.5 换了更好的降噪模型：之前用默认档的人改用新的默认档。enhance 是 0.5 才有的，拿它认旧设置
    if (saved.enhance === undefined && saved.noise === "normal") saved.noise = defaults.noise;
    // 0.9.4 及以前只有固定的几档画质，存着的码率是档位带来的，不是自己调的，改用推荐值。dynamic 是后来才有的，拿它认旧设置
    if (saved.share && saved.share.dynamic === undefined) {
      delete saved.share.kbps;
      // 1080p 60 帧是那时的默认档，当作没改过，跟着用新的默认帧率
      if (saved.share.height === 1080 && saved.share.fps === 60) delete saved.share.fps;
    }
    return { ...defaults, ...saved, share: { ...defaults.share, ...saved.share } };
  } catch {
    return defaults;
  }
}

export const settings = new Store<Settings>(load());
settings.subscribe(() => localStorage.setItem(KEY, JSON.stringify(settings.get())));
