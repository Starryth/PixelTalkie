import { useEffect, useRef, useState } from "react";
import { say, useLang } from "../lib/lang";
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
      <div className="min-h-0 flex-1">{phase === "room" ? <Room /> : isNative ? <Lobby busy={phase === "joining"} /> : <WebLobby busy={phase === "joining"} />}</div>
      {closing && <CloseDialog onClose={() => setClosing(false)} />}
      {notice && <Notice key={notice.text} {...notice} />}
    </div>
  );
}

function Notice({ text, bad }: { text: string; bad: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  useLeave(ref, { opacity: 0, transform: "translateY(-16px)" });
  return (
    <div className="pointer-events-none fixed inset-x-0 top-12 z-50 flex justify-center">
      <div ref={ref} role="status" className="box drop flex max-w-[min(30rem,92vw)] items-center gap-3 px-4 py-2">
        <span className={bad ? "text-red" : "text-gold"}>{bad ? "!" : "▶"}</span>
        {say(text)}
      </div>
    </div>
  );
}
