import { Component, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { say, t, useLang } from "../lib/lang";
import { log } from "../lib/log";
import { isNative, native } from "../lib/native";
import { view } from "../lib/session";
import { useStore } from "../lib/store";
import { CloseDialog } from "./CloseDialog";
import { Lobby } from "./Lobby";
import { useLeave } from "./motion";
import { Room } from "./Room";
import { TitleBar } from "./TitleBar";
import { WebLobby } from "./WebLobby";

export function App() {
  const { phase, notice } = useStore(view);
  const [closing, setClosing] = useState(false);
  // 换语言时从这里开始整个重画一遍，下面的组件就不用各自留意
  const language = useLang();
  useEffect(() => void (document.documentElement.lang = language === "zh" ? "zh-CN" : "en"), [language]);
  useEffect(() => void native.onCloseAsked(() => setClosing(true)), []);
  return (
    <div className="flex h-full flex-col">
      <TitleBar />
      <div className="min-h-0 flex-1">
        <Safety>{phase === "room" ? <Room /> : isNative ? <Lobby busy={phase === "joining"} /> : <WebLobby busy={phase === "joining"} />}</Safety>
      </div>
      {closing && <CloseDialog onClose={() => setClosing(false)} />}
      {notice && <Notice key={notice.text} {...notice} />}
    </div>
  );
}

/** 界面出了错就只剩一片空白，连离开都点不了。接住它，让人可以重新显示；语音不受影响 */
class Safety extends Component<{ children: ReactNode }, { broken: boolean }> {
  state = { broken: false };
  static getDerivedStateFromError = () => ({ broken: true });
  componentDidCatch(e: unknown) {
    log.error("界面出错", e);
  }
  render() {
    if (!this.state.broken) return this.props.children;
    return (
      <div className="grid h-full place-content-center justify-items-center gap-4 p-6 text-center">
        <p>{t("界面出了点问题，语音不受影响。")}</p>
        <button className="btn-main" onClick={() => this.setState({ broken: false })}>
          {t("重新显示")}
        </button>
      </div>
    );
  }
}

function Notice({ text, bad }: { text: string; bad: boolean }) {
  const layer = useRef<HTMLDivElement>(null);
  const ref = useRef<HTMLDivElement>(null);
  // 对话框在浏览器的最顶层，z-index 再大也盖不过它，提示要自己也进到那一层
  useLayoutEffect(() => layer.current?.showPopover?.(), []);
  useLeave(ref, { opacity: 0, transform: "translateY(-16px)" });
  return (
    <div ref={layer} popover="manual" className="pointer-events-none fixed inset-x-0 top-12 bottom-auto z-50 m-0 flex h-auto w-auto justify-center overflow-visible border-0 bg-transparent p-0 text-text">
      <div ref={ref} role="status" className="box drop flex max-w-[min(30rem,92vw)] items-center gap-3 px-4 py-2">
        <span className={bad ? "text-red" : "text-gold"}>{bad ? "!" : "▶"}</span>
        {say(text)}
      </div>
    </div>
  );
}
