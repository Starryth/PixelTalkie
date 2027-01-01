import { useEffect, useRef, useState } from "react";
import { say, t } from "../lib/lang";
import { errorText, native, type Source } from "../lib/native";
import { HEIGHTS, KBPS, mbps, RATES, realHeight, recommend } from "../lib/quality";
import { startShare, stopShare, view } from "../lib/session";
import { settings, type Settings } from "../lib/settings";
import { useStore } from "../lib/store";
import { Dialog, Fader, Toggle } from "./controls";

/** 屏幕的名字是我们起的，要翻译；窗口标题是别人的，原样显示 */
const titleOf = (s: Source) => (s.kind === "monitor" ? say(s.title) : s.title);

export function SourceDialog({ onClose }: { onClose(): void }) {
  const { share } = useStore(settings);
  const { server } = useStore(view);
  const [sources, setSources] = useState<Source[] | null>(null);
  const [picked, setPicked] = useState<Source | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const load = () => {
    setSources(null);
    setError("");
    native.listSources().then(
      (list) => {
        setSources(list);
        setPicked((p) => list.find((s) => s.id === p?.id) ?? list[0] ?? null);
      },
      (e) => setError(errorText(e)),
    );
  };
  useEffect(load, []);

  const advised = recommend(share.height, share.fps, picked);
  const kbps = share.kbps ?? advised;
  const change = (patch: Partial<Settings["share"]>) => {
    setError("");
    settings.set({ share: { ...share, ...patch } });
  };

  // 还在启动就把窗口关了，是不想共享了
  const pending = useRef(false);
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
      if (pending.current) stopShare();
    };
  }, []);

  const start = async () => {
    if (!picked || pending.current) return;
    pending.current = true;
    setBusy(true);
    setError("");
    const failed = await startShare(picked.id, { ...share, kbps }).then(() => "", errorText);
    pending.current = false;
    if (gone.current) return;
    if (!failed) return onClose();
    setError(failed);
    setBusy(false);
  };

  return (
    <Dialog title={t("共享哪个画面")} onClose={onClose} wide>
      {/* 窗口矮、文字大时让这里缩，下面的设置和按钮始终看得到 */}
      <div className="min-h-12 flex-1 overflow-y-auto p-5">
        {!sources && !error && <p className="py-14 text-center text-dim">{t("正在获取画面列表…")}</p>}
        <div className="grid grid-cols-3 gap-5">
          {sources?.map((s) => (
            <button key={s.id} data-source={s.id} aria-pressed={picked?.id === s.id} onClick={() => setPicked(s)} onDoubleClick={start} className="group min-w-0">
              <div className="box grid aspect-video place-items-center overflow-hidden !bg-[#121c17] [--edge:var(--color-line)] group-hover:[--edge:var(--color-text)] group-aria-pressed:[--edge:var(--color-accent)]">
                {s.thumb ? <img src={s.thumb} alt="" className="size-full object-contain" /> : <span className="text-[#96b780]">{t("没有预览")}</span>}
              </div>
              <p className="mt-2 truncate px-1 group-aria-pressed:bg-accent group-aria-pressed:text-ink" title={titleOf(s)}>
                {titleOf(s)}
              </p>
            </button>
          ))}
        </div>
        <p className="mt-4 text-dim">
          {t("最小化的窗口不会出现，请先还原再")}
          <button className="px-1 text-gold underline" onClick={load}>
            {t("刷新列表")}
          </button>
        </p>
      </div>
      <footer className="flex shrink-0 flex-col gap-3 border-t-(length:--px) border-text px-5 py-4">
        <div>
          <div className="flex items-center gap-4">
            {/* 换了组合，之前自己调的码率就不合适了 */}
            <select aria-label={t("分辨率")} className="field !w-[calc(6.6em+48px)] shrink-0" value={share.height} onChange={(e) => change({ height: Number(e.target.value), kbps: null })}>
              {HEIGHTS.map((h) => (
                <option key={h.value} value={h.value}>
                  {say(h.name)}
                </option>
              ))}
            </select>
            <select aria-label={t("帧率")} className="field !w-[calc(3.6em+48px)] shrink-0" value={share.fps} onChange={(e) => change({ fps: Number(e.target.value), kbps: null })}>
              {RATES.map((fps) => (
                <option key={fps} value={fps}>
                  {t("{n} 帧", { n: fps })}
                </option>
              ))}
            </select>
            <label className="flex min-w-0 flex-1 items-center gap-3">
              <span className="shrink-0">{t("码率")}</span>
              <Fader label={t("码率")} {...KBPS} value={kbps} text={`${mbps(kbps)} Mbps`} mark={advised} onChange={(kbps) => change({ kbps })} />
              <span className="min-w-[4.8em] shrink-0 text-right whitespace-nowrap">{mbps(kbps)} Mbps</span>
            </label>
          </div>
          {/* 右边总有字，拖滑块时这一行不会忽高忽低 */}
          <p className="mt-2 flex flex-wrap justify-between gap-x-2 text-dim">
            <span>{t(server ? "只上传一份，由服务器分发" : "直连时每多一位观众，就多占一份上传")}</span>
            {kbps === advised ? (
              <span>{t("已是推荐码率")}</span>
            ) : (
              <span>
                {t("推荐 {n} Mbps", { n: mbps(advised) })}
                <button className="pl-2 text-gold underline" onClick={() => change({ kbps: null })}>
                  {t("用推荐值")}
                </button>
              </span>
            )}
          </p>
        </div>
        <Toggle
          plain
          label={t("同时共享声音")}
          hint={t(picked?.kind === "window" ? "只包含这个程序的声音" : "电脑的全部声音，不含队友说话")}
          checked={share.audio}
          onChange={(audio) => change({ audio })}
        />
        <div className="flex items-center gap-5">
          <p className={`min-w-0 flex-1 ${error ? "text-red" : "text-dim"}`}>
            {error ? say(error) : picked && realHeight(share.height, picked) < share.height && t("画面本身只有 {w}×{h}，会按原尺寸共享", { w: picked.width, h: picked.height })}
          </p>
          <button className="btn-main shrink-0" disabled={!picked || busy} onClick={start}>
            {t(busy ? "正在启动" : "开始共享")}
          </button>
        </div>
      </footer>
    </Dialog>
  );
}
