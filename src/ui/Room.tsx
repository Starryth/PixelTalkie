import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { say, t } from "../lib/lang";
import { leave, notify, setMicGain, setVolume, startWatching, stopShare, toggleDeafen, toggleMute, view, volumeOf, type Member } from "../lib/session";
import { DEFAULT_PORT, isNative } from "../lib/native";
import { settings } from "../lib/settings";
import { useStore } from "../lib/store";
import type { Quality } from "../lib/voice";
import { Chat } from "./Chat";
import { Avatar, Fader, Meter } from "./controls";
import { FaceDialog } from "./FaceDialog";
import { Chat as ChatIcon, Copy, Headphones, Leave, Mic, Screen, Sliders } from "./icons";
import { InviteDialog } from "./InviteDialog";
import { keyLabel } from "./KeyButton";
import { useGlide, useLeave } from "./motion";
import { SettingsDialog } from "./SettingsDialog";
import { SourceDialog } from "./SourceDialog";
import { Shares, SlowHint, Wall } from "./Stage";

/** 观看共享时，手停下这么久就把按钮收起来 */
const IDLE = 2500;
/** 一个队伍四个位置，没满就显示空位 */
const SEATS = 4;
/** 超过这么多人，大卡片一屏放不下，换成小的 */
const CROWD = 8;

export function Room() {
  const v = useStore(view);
  const s = useStore(settings);
  const [dialog, setDialog] = useState<"settings" | "source" | "face" | null>(null);
  const silent = v.muted || v.deafened || !!v.micError;
  const theater = v.watching.length > 0;
  const box = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLUListElement>(null);
  useGlide(list);
  // 五个人以内排一行，再多就分两行
  const n = Math.max(SEATS, v.members.length + 1);
  const crowd = n > CROWD;
  const cols = n <= 5 ? n : Math.ceil(n / 2);
  const chat = useLinger(s.chatOpen, 260);

  // 只改一个属性，不经过 React，鼠标怎么动都不会重画界面
  useEffect(() => {
    const el = box.current!;
    if (!theater) return;
    let timer = 0;
    const wake = () => {
      if (el.dataset.idle) delete el.dataset.idle;
      clearTimeout(timer);
      timer = window.setTimeout(() => (el.dataset.idle = "true"), IDLE);
    };
    wake();
    el.addEventListener("mousemove", wake);
    el.addEventListener("keydown", wake);
    return () => {
      clearTimeout(timer);
      delete el.dataset.idle;
      el.removeEventListener("mousemove", wake);
      el.removeEventListener("keydown", wake);
    };
  }, [theater]);

  return (
    <div ref={box} data-theater={theater} className="room page">
      <aside className="party">
        <header className={`flex shrink-0 flex-wrap items-baseline justify-between gap-x-4 ${theater ? "box mb-3 px-3 py-2" : "px-1"}`}>
          <h1 className="t-title truncate" title={v.room}>
            {v.room}
          </h1>
          <p className="text-dim">{t("{n} 人在线", { n: v.members.length + 1 })}</p>
        </header>

        {theater ? <SlowHint /> : <Shares />}

        <ul ref={list} className="roster" data-crowd={crowd} style={{ "--cols": cols } as CSSProperties}>
          <Person
            id={v.selfId}
            name={v.selfName}
            avatar={s.avatar}
            onPick={() => setDialog("face")}
            self
            muted={silent}
            deaf={v.deafened}
            sharing={!!v.sharing}
            status={v.micError ? say(v.micError) : s.mode !== "talk" ? t(crowd ? "音量" : "麦克风音量") : v.talking ? t("正在说话") : t(crowd ? "按住 {key}" : "按住 {key} 说话", { key: keyLabel(s.talkKey) })}
            bad={!!v.micError}
            slider={!v.micError && <Volume label={t("麦克风音量")} value={s.micGain} onChange={setMicGain} />}
          />
          {v.members.map((m) => (
            <MemberRow key={m.id} member={m} volume={volumeOf(m.name)} quality={v.quality[m.id]} watching={v.watching.some((w) => w.owner === m.id)} />
          ))}
          {Array.from({ length: Math.max(0, SEATS - 1 - v.members.length) }, (_, i) => (
            <li key={`seat${i}`} aria-hidden className="card empty">
              <span className="avatar t-title">?</span>
              <span className="title">{t("空位")}</span>
            </li>
          ))}
        </ul>

        {!theater && !v.sharing && !v.members.some((m) => m.state.share) && (
          <p className="hint shrink-0 pb-4 text-center text-dim">
            <span className="text-gold">▶ </span>
            {t(v.members.length ? "语音已接通，还没有人共享屏幕" : "房间已就绪，等朋友进来")}
          </p>
        )}
        {(v.hosting || (v.server && isNative)) && <Invite narrow={theater} />}
      </aside>

      {theater && <Wall />}

      <div className="chat-slot" data-open={s.chatOpen} hidden={!chat}>
        {chat && (
          <aside className="box overflow-hidden">
            <Chat />
          </aside>
        )}
      </div>

      <footer className="dock box">
        {isNative && (
          <button className={`cmd main ${v.sharing ? "!bg-red-fill" : ""}`} aria-label={t(v.sharing ? "停止共享" : "共享屏幕")} title={t(v.sharing ? "停止共享" : "共享屏幕")} onClick={v.sharing ? stopShare : () => setDialog("source")}>
            <Screen off={!!v.sharing} />
            <span className="word">{t(v.sharing ? "停止共享" : "共享屏幕")}</span>
          </button>
        )}
        <Command icon={<Mic off={silent} />} word={t(silent ? "开麦" : "静音")} name={t(silent ? "打开麦克风" : "静音")} on={silent} onClick={toggleMute} />
        <Command icon={<Headphones off={v.deafened} />} word={t(v.deafened ? "收听" : "耳机")} name={t(v.deafened ? "恢复收听" : "关闭所有声音")} on={v.deafened} onClick={toggleDeafen} />
        <Command icon={<ChatIcon />} word={t("聊天")} name={t("聊天")} onClick={() => settings.set({ chatOpen: !s.chatOpen })}>
          {v.unread > 0 && !s.chatOpen && (
            <span key={v.unread} className="drop absolute -top-2 right-0 min-w-6 bg-red-fill px-1 text-center text-ink">
              {Math.min(v.unread, 99)}
            </span>
          )}
        </Command>
        <Command icon={<Sliders />} word={t("设置")} name={t("设置")} onClick={() => setDialog("settings")} />
        <Command icon={<Leave />} word={t("离开")} name={t("离开房间")} title={v.hosting && v.members.length ? t("离开，由其他人接任房主") : undefined} onClick={leave} />
      </footer>

      {v.recovering && (
        <p role="status" className="box drop fixed top-12 left-1/2 z-30 w-max max-w-[92vw] -translate-x-1/2 px-4 py-2 text-center">
          {v.movedTo ? (
            <>
              {t("房主换人了，")}
              <a className="text-gold underline" href={v.movedTo + (v.muted ? "&muted=1" : "")}>
                {t("点这里继续")}
              </a>
              {t("。浏览器再次警告时照样放行。")}
            </>
          ) : (
            t(v.server ? "和服务器断开了，正在重新连接。" : "和房主断开了，正在恢复。已经接通的语音不受影响。")
          )}
        </p>
      )}

      {dialog === "settings" && <SettingsDialog onClose={() => setDialog(null)} />}
      {dialog === "face" && <FaceDialog onClose={() => setDialog(null)} />}
      {dialog === "source" && <SourceDialog onClose={() => setDialog(null)} />}
    </div>
  );
}

function Command(p: { icon: ReactNode; word: string; name: string; title?: string; on?: boolean; onClick(): void; children?: ReactNode }) {
  return (
    <button className={`cmd ${p.on === undefined ? "" : "warn"}`} data-on={p.on} aria-pressed={p.on} aria-label={p.name} title={p.title ?? p.name} onClick={p.onClick}>
      {p.icon}
      <span className="word">{p.word}</span>
      {p.children}
    </button>
  );
}

/** 关闭后再多留一会儿，等收起的动画播完。 */
function useLinger(open: boolean, ms: number) {
  const [there, setThere] = useState(open);
  useEffect(() => {
    if (open) return setThere(true);
    const timer = setTimeout(() => setThere(false), ms);
    return () => clearTimeout(timer);
  }, [open, ms]);
  return open || there;
}

type PersonProps = { id: number; name: string; avatar?: string; onPick?(): void; self?: boolean; muted?: boolean; deaf?: boolean; sharing?: boolean; status: ReactNode; bad?: boolean; slider?: ReactNode; children?: ReactNode };

function Person(p: PersonProps) {
  const ref = useRef<HTMLLIElement>(null);
  // 自己离开房间时整个页面都换掉，不用逐个退场
  useLeave(ref, { opacity: 0, transform: "translateY(16px)" }, () => view.get().phase === "room");
  return (
    <li ref={ref} data-voice={p.id} className="card row box rise">
      <Avatar name={p.name} avatar={p.avatar} id={p.id} off={p.muted} onPick={p.onPick} />
      <div className="title flex w-full min-w-0 items-center justify-center gap-1.5">
        <span className="name truncate">
          {p.name}
          {p.self && t("（我）")}
        </span>
        {p.sharing && <span className="text-gold" title={t("正在共享屏幕")}><Screen /></span>}
        {p.deaf ? (
          <span className="text-red" title={t("听不到声音")}><Headphones off /></span>
        ) : (
          p.muted && <span className="text-red" title={t("已静音")}><Mic off /></span>
        )}
      </div>
      <Meter id={p.id} />
      {p.slider ? (
        <div className="note">
          <p className="truncate text-dim">{p.status}</p>
          {p.slider}
        </div>
      ) : (
        <p className={`note ${p.bad ? "text-red" : "truncate text-dim"}`}>{p.status}</p>
      )}
      {p.children}
    </li>
  );
}

function Volume({ label, value, onChange }: { label: string; value: number; onChange(v: number): void }) {
  return (
    <div className="flex items-center gap-2">
      <Fader label={label} value={value} onChange={onChange} />
      <span className="w-[3.2em] shrink-0 text-right">{value}%</span>
    </div>
  );
}

function MemberRow({ member: m, volume, quality, watching }: { member: Member; volume: number; quality?: Quality; watching: boolean }) {
  const status =
    m.link === "connecting" ? (
      t("连接中")
    ) : m.link === "lost" ? (
      <span className="text-gold">{t("重连中")}</span>
    ) : (
      quality ? <Network quality={quality} /> : t("已连接")
    );
  return (
    <Person
      id={m.id}
      name={m.name}
      avatar={m.state.avatar}
      muted={m.state.muted}
      deaf={m.state.deaf}
      sharing={!!m.state.share}
      status={status}
      slider={<Volume label={t("{name}的音量", { name: m.name })} value={volume} onChange={(p) => setVolume(m, p)} />}
    >
      {m.state.share && !watching && (
        <button className="btn more" onClick={() => startWatching(m.id)}>
          {t("观看共享")}
        </button>
      )}
    </Person>
  );
}

/** 平时只显示延迟；丢包明显时换成丢包率，因为它更影响听感。 */
function Network({ quality: q }: { quality: Quality }) {
  const loss = Math.round(q.loss * 100);
  if (q.loss >= 0.03) return <span className="text-red" title={t("延迟 {rtt} 毫秒，最近丢包 {loss}%", { rtt: q.rtt, loss })}>{t("丢包 {loss}%", { loss })}</span>;
  return <span className={q.rtt > 150 ? "text-gold" : ""} title={t("网络往返延迟")}>{q.rtt} ms</span>;
}

function Invite({ narrow }: { narrow: boolean }) {
  const { hosting, server } = useStore(view);
  const [inviting, setInviting] = useState(false);
  // 自己开的房间给出本机地址，服务器上的房间给出服务器地址
  const at = hosting ?? (server && { port: server.port, addresses: [{ ip: server.host, network: t("服务器") }], web: true });
  if (!at) return null;
  const text = (ip: string) => (at.port === DEFAULT_PORT ? ip : `${ip}:${at.port}`);
  return (
    <section className={`box shrink-0 ${narrow ? "p-3" : "flex flex-wrap items-center justify-center gap-x-5 gap-y-2 px-4 py-3"}`}>
      <h2 className="text-dim">{t(narrow ? "把地址发给朋友" : "把地址发给朋友，点一下复制")}</h2>
      <ul className={narrow ? "my-1" : "flex flex-wrap gap-x-3 gap-y-1"}>
        {at.addresses.map((a) => (
          <li key={a.ip}>
            <button
              className="flex w-full items-center gap-2 px-2 py-1 text-left hover:bg-text hover:text-ground"
              title={say(a.network)}
              onClick={() => navigator.clipboard.writeText(text(a.ip)).then(() => notify("地址已复制"), () => notify("复制失败，请手动输入", true))}
            >
              <Copy />
              <span>{text(a.ip)}</span>
              {!narrow && <span className="opacity-70">{say(a.network)}</span>}
            </button>
          </li>
        ))}
      </ul>
      {at.web && (
        <button className={`btn ${narrow ? "w-full !px-2" : ""}`} onClick={() => setInviting(true)}>
          {t("用浏览器加入")}
        </button>
      )}
      {inviting && <InviteDialog port={at.port} addresses={at.addresses} server={!hosting} onClose={() => setInviting(false)} />}
    </section>
  );
}
