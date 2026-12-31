import { useEffect, useState, type FormEvent } from "react";
import { lang, t } from "../lib/lang";
import { errorText } from "../lib/native";
import { joinRoom, notify } from "../lib/session";
import { settings } from "../lib/settings";
import { useStore } from "../lib/store";
import { Avatar } from "./controls";
import { FaceDialog } from "./FaceDialog";

type Info = { name: string; hostName?: string; avatar?: string; locked: boolean; count?: number; server?: boolean };

/** 用浏览器打开房主或服务器地址时看到的页面：只能进这一个房间。 */
export function WebLobby({ busy }: { busy: boolean }) {
  const { name, avatar } = useStore(settings);
  const [picking, setPicking] = useState(false);
  const [info, setInfo] = useState<Info | null>(null);
  const [gone, setGone] = useState(false);
  const [password, setPassword] = useState("");

  useEffect(() => {
    const load = () =>
      fetch("/info")
        .then((r) => r.json())
        .then(
          (i) => {
            setInfo(i);
            setGone(false);
          },
          () => setGone(true),
        );
    void load();
    const timer = setInterval(load, 3000);
    return () => clearInterval(timer);
  }, []);

  const join = (e: FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return notify("先填一个昵称，朋友才知道你是谁", true);
    joinRoom({ host: location.hostname, port: Number(location.port) || 443, server: info?.server }, password).catch((e) => notify(errorText(e), true));
  };

  return (
    <main className="grid h-full place-items-center overflow-y-auto p-6">
      <form className="box rise flex w-full max-w-sm flex-col gap-4 p-6" onSubmit={join}>
        <div className="flex flex-col items-center text-center">
          <Avatar name={info?.hostName ?? info?.name ?? ""} avatar={info?.avatar} size="xl" />
          <h1 className="t-title mt-4 break-words">{info?.name ?? t("正在查找房间")}</h1>
          <p className="mt-1 text-dim">{gone ? t("连不上，对方可能已经关了") : info && (info.server ? t("自建服务器") : t("{host} 开的，{n} 人在里面", { host: info.hostName ?? "", n: info.count ?? 0 }))}</p>
        </div>
        <div className="flex items-end gap-4">
          <Avatar name={name} avatar={avatar} size="l" onPick={() => setPicking(true)} />
          <label className="min-w-0 flex-1">
            <span className="mb-2 block">{t("我的昵称")}</span>
            <input id="nickname" className="field !h-11" maxLength={24} value={name} placeholder={t("朋友看到的名字")} onChange={(e) => settings.set({ name: e.target.value })} />
          </label>
        </div>
        {info?.locked && (
          <label>
            <span className="mb-2 block">{t("密码")}</span>
            <input id="room-password" className="field !h-11" type="password" autoComplete="off" value={password} onChange={(e) => setPassword(e.target.value)} />
          </label>
        )}
        <button className="btn-main mt-1 !h-11" disabled={busy || !info || gone || (info.locked && !password)}>
          {t(busy ? "正在加入" : "加入语音")}
        </button>
        <p className="text-dim">{t("浏览器会询问麦克风权限，请选择允许。网页版可以说话、聊天和观看共享，共享自己的屏幕要用电脑版。")}</p>
        <button type="button" className="self-center px-3 py-1 text-dim hover:text-text" onClick={() => settings.set({ language: lang() === "zh" ? "en" : "zh" })}>
          {lang() === "zh" ? "English" : "中文"}
        </button>
      </form>
      {picking && <FaceDialog onClose={() => setPicking(false)} />}
    </main>
  );
}
