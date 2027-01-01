import { useEffect, useRef, useState, type ReactNode } from "react";
import { t } from "../lib/lang";
import { startWatching, stopWatching, view, watchStats } from "../lib/session";
import { settings } from "../lib/settings";
import { useStore } from "../lib/store";
import { Fader } from "./controls";
import { Close, Expand, Screen } from "./icons";

/** 连续三次都成立才算，一不成立马上收回。数据每秒来一次，网速偶尔抖一下时提示不会闪 */
function useSteady(on: boolean, beat: unknown) {
  const [times, setTimes] = useState(0);
  useEffect(() => setTimes((n) => (on ? Math.min(n + 1, 3) : 0)), [on, beat]);
  return on && times >= 3;
}

/** 用逗号连起来，没有的跳过 */
const list = (...parts: (string | false | null | undefined)[]) => parts.filter(Boolean).join(t("，"));

/** 自己在共享，而有人的网速跟不上 */
function useSlow() {
  const { shareStats: s } = useStore(view);
  return useSteady(!!s?.viewers && s.slow, s);
}

/** 自己在共享，同时又在看别人的：名单上方没有提示条，就单独说一声 */
export function SlowHint() {
  const slow = useSlow();
  const { sharing } = useStore(view);
  return sharing && slow ? <p className="box drop mb-3 shrink-0 px-3 py-2 text-gold">{t("有人看你的共享时网速跟不上，可以调低码率")}</p> : null;
}

/** 有人在共享、自己还没看时，名单上方的提示条 */
export function Shares() {
  const { sharing, shareStats: s, members } = useStore(view);
  const sharers = members.filter((m) => m.state.share);
  const slow = useSlow();
  if (!sharing && !sharers.length) return null;
  return (
    <div className="mt-4 flex shrink-0 flex-wrap justify-center gap-4 px-1">
      {sharing && (
        <Banner title={t("你正在共享屏幕")}>
          {list(
            s?.viewers ? t("{n} 人在看", { n: s.viewers }) : t("还没有人在看"),
            s && `${s.width}×${s.height}`,
            s && t("{n} 帧", { n: Math.round(s.fps) }),
            s && `${(s.kbps / 1000).toFixed(1)} Mbps`,
            sharing.audio && t("带声音"),
          )}
          {slow && <span className="text-gold">{t("，有人的网速跟不上，可以调低码率")}</span>}
        </Banner>
      )}
      {sharers.map((m) => (
        <Banner
          key={m.id}
          title={t("{name} 正在共享屏幕", { name: m.name })}
          action={
            <button className="btn-main" onClick={() => startWatching(m.id)}>
              {t("观看")}
            </button>
          }
        >
          {list(`${m.state.share!.width}×${m.state.share!.height}`, t("{n} 帧", { n: m.state.share!.fps }), m.state.share!.audio && t("带声音"))}
        </Banner>
      ))}
    </div>
  );
}

function Banner({ title, action, children }: { title: string; action?: ReactNode; children: ReactNode }) {
  return (
    <div className="box drop flex w-full max-w-md items-center gap-4 p-3 [--edge:var(--color-accent)]">
      <span className="text-gold"><Screen /></span>
      <div className="min-w-0 flex-1">
        <p className="truncate">{title}</p>
        <p className="text-dim">{children}</p>
      </div>
      {action}
    </div>
  );
}

/** 按可用空间挑列数，让每个 16:9 的画面尽量大。 */
function columns(count: number, width: number, height: number) {
  let best = 1;
  let size = 0;
  for (let c = 1; c <= count; c++) {
    const w = Math.min(width / c, (height / Math.ceil(count / c)) * (16 / 9));
    if (w > size) [best, size] = [c, w];
  }
  return best;
}

export function Wall() {
  const { watching } = useStore(view);
  const ref = useRef<HTMLElement>(null);
  const [cols, setCols] = useState(1);
  useEffect(() => {
    const fit = () => ref.current && setCols(columns(watching.length, ref.current.clientWidth, ref.current.clientHeight));
    const watcher = new ResizeObserver(fit);
    watcher.observe(ref.current!);
    return () => watcher.disconnect();
  }, [watching.length]);
  return (
    <section
      ref={ref}
      aria-label={t("观看共享")}
      className="wall col-start-2 row-[1/3] ml-3 -my-3 grid min-h-0 gap-2 bg-black"
      style={{ gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))`, gridAutoRows: "minmax(0, 1fr)" }}
    >
      {watching.map((w) => (
        <Player key={w.owner} owner={w.owner} ready={w.ready} stream={w.stream} />
      ))}
    </section>
  );
}

function Player({ owner: ownerId, ready, stream }: { owner: number; ready: boolean; stream: MediaStream }) {
  const { members, deafened } = useStore(view);
  const { speakerId } = useStore(settings);
  const box = useRef<HTMLDivElement>(null);
  const video = useRef<HTMLVideoElement>(null);
  const [volume, setVolume] = useState(100);
  const [stats, setStats] = useState("");
  const owner = members.find((m) => m.id === ownerId);

  useEffect(() => {
    if (video.current) video.current.srcObject = stream;
  }, [stream]);
  useEffect(() => {
    if (video.current) {
      video.current.volume = volume / 100;
      video.current.muted = deafened;
    }
  }, [volume, deafened]);
  useEffect(() => {
    void (video.current as HTMLVideoElement & { setSinkId?(id: string): Promise<void> })?.setSinkId?.(speakerId).catch(() => {});
  }, [speakerId]);
  useEffect(() => {
    let last = { bytes: 0, frames: 0, at: 0 };
    const timer = setInterval(async () => {
      const report = await watchStats(ownerId);
      report?.forEach((r) => {
        if (r.type !== "inbound-rtp" || r.kind !== "video") return;
        const secs = (r.timestamp - last.at) / 1000;
        if (last.at && secs > 0 && r.frameWidth) {
          const fps = Math.round((r.framesDecoded - last.frames) / secs);
          const mbps = ((r.bytesReceived - last.bytes) * 8) / secs / 1e6;
          setStats(list(`${r.frameWidth}×${r.frameHeight}`, t("{n} 帧", { n: fps }), `${mbps.toFixed(1)} Mbps`));
        }
        last = { bytes: r.bytesReceived, frames: r.framesDecoded, at: r.timestamp };
      });
    }, 1000);
    return () => clearInterval(timer);
  }, []);

  const toggleFull = () => {
    if (document.fullscreenElement) return void document.exitFullscreen();
    void box.current?.requestFullscreen();
  };

  return (
    <div ref={box} data-owner={owner?.name} className="player relative flex min-h-0 flex-col bg-black text-white" style={{ colorScheme: "dark" }}>
      <div className="relative min-h-0 flex-1">
        <video ref={video} data-shared-screen autoPlay playsInline className="absolute inset-0 size-full object-contain" onDoubleClick={toggleFull} />
        {!ready && <p className="absolute inset-0 grid place-items-center text-[#96b780]">{t("正在连接 {name} 的屏幕…", { name: owner?.name ?? "" })}</p>}
      </div>
      {/* 鼠标：动一动才浮现；触屏没有悬停，固定放在画面下面 */}
      <div className="player-bar box flex items-center gap-3 py-1 pr-2 pl-4 text-text [@media(hover:hover)]:absolute [@media(hover:hover)]:inset-x-4 [@media(hover:hover)]:top-4">
        <span className="min-w-0 flex-1 truncate">
          {t("{name}的屏幕", { name: owner?.name ?? "" })} <span className="ml-2 text-dim">{stats}</span>
        </span>
        {owner?.state.share?.audio && (
          <label className="flex w-44 shrink-0 items-center gap-2">
            <span className="shrink-0">{t("声音")}</span>
            <Fader label={t("共享声音")} value={volume} max={100} onChange={setVolume} />
          </label>
        )}
        <button className="btn-icon" title={t("全屏，双击画面也可以")} aria-label={t("全屏")} onClick={toggleFull}>
          <Expand />
        </button>
        <button className="btn-icon" title={t("停止观看")} aria-label={t("停止观看")} onClick={() => stopWatching(ownerId)}>
          <Close />
        </button>
      </div>
    </div>
  );
}
