import { useEffect, useState } from "react";
import { version } from "../../package.json";
import { say, t, type Key } from "../lib/lang";
import { errorText, isNative, native } from "../lib/native";
import { setMicGain, setMonitor, setPreview, view } from "../lib/session";
import { textSize } from "../lib/pixel";
import { settings, type Corner, type Settings } from "../lib/settings";
import { useStore } from "../lib/store";
import { Avatar, Dialog, Fader, Group, Meter, Segmented, ThemePicker, Toggle } from "./controls";
import { FaceDialog } from "./FaceDialog";
import { KeyButton } from "./KeyButton";

const MODES: { id: Settings["mode"]; name: Key; hint: Key }[] = [
  { id: "open", name: "一直开着", hint: "所有声音都会发出去。" },
  { id: "voice", name: "语音感应", hint: "声音超过门槛才发出去，能挡住键盘声和环境声。" },
  { id: "talk", name: "按键说话", hint: "按住按键时才发出去，游戏里也有效。" },
];

const NOISE: { id: Settings["noise"]; name: Key; hint: Key }[] = [
  { id: "off", name: "不降噪", hint: "原声直出，适合安静环境和好麦克风。" },
  { id: "normal", name: "普通", hint: "压低风扇、空调这类持续的声音。" },
  { id: "strong", name: "强力", hint: "推荐。连键盘和鼠标的敲击声也去掉，会多约 20 毫秒延迟。" },
];
const TEXT_SIZES: { id: "small" | "large"; name: Key }[] = [
  { id: "small", name: "小号文字" },
  { id: "large", name: "大号文字" },
];
const CORNERS: { id: Corner; name: Key }[] = [
  { id: "left-top", name: "左上" },
  { id: "right-top", name: "右上" },
  { id: "left-bottom", name: "左下" },
  { id: "right-bottom", name: "右下" },
];

/** 两种语言的名字都用它自己的文字写，选错了也找得回来 */
const LANGUAGES: { id: Settings["language"]; name: string }[] = [
  { id: "auto", name: "跟随系统" },
  { id: "zh", name: "中文" },
  { id: "en", name: "English" },
];

export function SettingsDialog({ onClose }: { onClose(): void }) {
  const s = useStore(settings);
  const { selfId, micError, monitoring } = useStore(view);
  const [devices, setDevices] = useState<MediaDeviceInfo[]>([]);
  const [picking, setPicking] = useState(false);

  useEffect(() => {
    const load = () => navigator.mediaDevices.enumerateDevices().then(setDevices);
    void load();
    navigator.mediaDevices.addEventListener("devicechange", load);
    // 麦克风接上以后，浏览器才肯给出设备名字。接麦克风会占住界面几十毫秒，等窗口滑出来再做
    const timer = setTimeout(() => void setPreview(true).then(load), 260);
    return () => {
      clearTimeout(timer);
      setMonitor(false);
      void setPreview(false);
      navigator.mediaDevices.removeEventListener("devicechange", load);
    };
  }, []);

  const pick = (kind: MediaDeviceKind, key: "micId" | "speakerId", label: string) => (
    <label className="block p-3">
      <span className="mb-3 block">{label}</span>
      <select className="field" value={s[key]} onChange={(e) => settings.set({ [key]: e.target.value })}>
        <option value="">{t("跟随系统默认")}</option>
        {devices
          .filter((d) => d.kind === kind && d.deviceId && d.deviceId !== "default" && d.deviceId !== "communications")
          .map((d) => (
            <option key={d.deviceId} value={d.deviceId}>
              {d.label || t("未命名设备")}
            </option>
          ))}
      </select>
    </label>
  );

  const keys = {
    talk: { label: t("说话按键"), key: s.mode === "talk" ? s.talkKey : null },
    mute: { label: t("开关麦克风"), key: s.muteKey },
    deafen: { label: t("开关全部声音"), key: s.deafenKey },
  };

  return (
    <Dialog title={t("设置")} onClose={onClose}>
      <div className="flex flex-col gap-6 overflow-y-auto p-5">
        <Group title={t("麦克风和耳机")}>
          {pick("audioinput", "micId", t("麦克风"))}
          <div className="flex items-center gap-4 p-3">
            <span className="shrink-0">{t("输入音量")}</span>
            <div className="flex-1">{micError ? <p className="text-red">{say(micError)}</p> : <Meter id={selfId} lit />}</div>
          </div>
          <label className="flex items-center gap-4 p-3">
            <span className="shrink-0">{t("麦克风音量")}</span>
            <Fader label={t("麦克风音量")} value={s.micGain} onChange={setMicGain} />
            <span className="w-[3.2em] shrink-0 text-right">{s.micGain}%</span>
          </label>
          <Toggle label={t("试听自己的声音")} hint={t("请戴耳机，关掉设置后自动停止")} checked={monitoring} onChange={setMonitor} />
          {pick("audiooutput", "speakerId", t("耳机或扬声器"))}
        </Group>

        <Group title={t("说话方式")} note={t(MODES.find((m) => m.id === s.mode)!.hint)}>
          <Segmented label={t("说话方式")} value={s.mode} options={MODES.filter((m) => isNative || m.id !== "talk")} onChange={(mode) => settings.set({ mode })} />
          {s.mode === "voice" && (
            <div className="p-3">
              <div className="flex items-center gap-4">
                <span className="shrink-0">{t("感应门槛")}</span>
                <div className="flex-1">
                  <Meter id={selfId} lit />
                  <Fader label={t("感应门槛")} value={s.threshold} max={100} onChange={(threshold) => settings.set({ threshold })} />
                </div>
              </div>
              <p className="text-dim">{t("不说话时，音量条应该停在滑块左边。")}</p>
            </div>
          )}
          {s.mode === "talk" && <KeyButton label={keys.talk.label} value={s.talkKey} taken={[keys.mute, keys.deafen]} onChange={(k) => k && settings.set({ talkKey: k })} />}
        </Group>

        <Group title={t("降噪")} note={t(NOISE.find((n) => n.id === s.noise)!.hint)}>
          <Segmented label={t("降噪")} value={s.noise} options={NOISE} onChange={(noise) => settings.set({ noise })} />
        </Group>

        <Group title={t("声音处理")}>
          <Toggle label={t("人声增强")} hint={t("去掉低频轰鸣，让咬字更清楚")} checked={s.enhance} onChange={(v) => settings.set({ enhance: v })} />
          <Toggle label={t("回声消除")} hint={t("用音箱时一定要开")} checked={s.echoCancel} onChange={(v) => settings.set({ echoCancel: v })} />
        </Group>

        {isNative && (
          <Group title={t("快捷键")} note={t("在游戏里也有效。")}>
            <KeyButton combo label={keys.mute.label} value={s.muteKey} taken={[keys.talk, keys.deafen]} onChange={(muteKey) => settings.set({ muteKey })} />
            <KeyButton combo label={keys.deafen.label} value={s.deafenKey} taken={[keys.talk, keys.mute]} onChange={(deafenKey) => settings.set({ deafenKey })} />
          </Group>
        )}

        {isNative && (
          <Group title={t("游戏内悬浮窗")} note={t("鼠标点得穿，不会出现在共享画面里。游戏要用窗口化或无边框模式。")}>
            <Toggle label={t("在屏幕角落显示谁在说话")} checked={s.overlay} onChange={(overlay) => settings.set({ overlay })} />
            {s.overlay && <Segmented label={t("悬浮窗位置")} value={s.overlayCorner} options={CORNERS} onChange={(overlayCorner) => settings.set({ overlayCorner })} />}
          </Group>
        )}

        {isNative && (
          <Group title={t("窗口")}>
            <Toggle label={t("关窗口时缩到托盘")} hint={t("语音不会断，点右下角的图标再打开。关掉这项，点关闭就直接退出")} checked={s.closeTo !== "quit"} onChange={(on) => settings.set({ closeTo: on ? "tray" : "quit" })} />
          </Group>
        )}

        <Group title={t("外观")}>
          <div className="flex items-center gap-4 p-3">
            <Avatar name={s.name} avatar={s.avatar} size="m" />
            <span className="flex-1">{t("我的头像")}</span>
            <button className="btn" onClick={() => setPicking(true)}>
              {t("换头像")}
            </button>
          </div>
          <ThemePicker />
          <Segmented label={t("文字大小")} value={textSize()} options={TEXT_SIZES} onChange={(textSize) => settings.set({ textSize })} />
          <Segmented label={t("语言")} value={s.language} options={LANGUAGES} onChange={(language) => settings.set({ language })} />
        </Group>
        {isNative && <Logs />}
        <p className="text-center text-dim">PixelTalkie {version}</p>
      </div>
      {picking && <FaceDialog onClose={() => setPicking(false)} />}
    </Dialog>
  );
}

/** 出问题时把日志发给别人看 */
function Logs() {
  const [state, setState] = useState<{ text: string; bad?: boolean } | null>(null);
  const save = () =>
    native.exportLog().then(
      (path) => {
        setState({ text: path });
        void native.showLog();
      },
      (e) => setState({ text: errorText(e), bad: true }),
    );
  return (
    <Group title={t("出了问题")} note={t("日志里没有昵称、密码和聊天内容，IP 地址只留前半段。")}>
      <div className="flex items-center justify-between gap-4 p-3">
        <span className="min-w-0">
          {t("错误日志")}
          <span className={`block [overflow-wrap:anywhere] ${state?.bad ? "text-red" : "text-dim"}`}>
            {!state ? t("存成一个文件，方便发给别人看") : state.bad ? say(state.text) : t("已保存到 {path}", { path: state.text })}
          </span>
        </span>
        <button className="btn shrink-0" onClick={() => void save()}>
          {t("导出")}
        </button>
      </div>
    </Group>
  );
}
