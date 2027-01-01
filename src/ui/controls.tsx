import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useId, useLayoutEffect, useMemo, useRef, type CSSProperties, type MouseEvent, type ReactNode } from "react";
import { say, t, type Key } from "../lib/lang";
import { showLevel } from "../lib/session";
import { settings, type Settings } from "../lib/settings";
import { useStore } from "../lib/store";
import { faceOf } from "./faces";
import { Close, Pencil } from "./icons";
import { leaveGhost } from "./motion";
import { Sprite } from "./sprite";

/** 多退一点，没声音时左边不会漏出一条细线 */
const fill = (level: number) => `translateX(${((level - 1) * 102).toFixed(1)}%)`;
const speak = (level: number) => (level > 0.22 ? "none" : "scale(0)");
/** 声音越大抬得越高，最多一格 */
const hop = (level: number) => `translateY(${((-100 / 14) * Math.min(1, Math.max(0, level - 0.3) * 2)).toFixed(2)}%)`;

/** 跟着某人声音动的一个元素，由 session 统一更新，不触发 React 重绘 */
function useLevel(id: number | undefined, pose: (level: number) => string) {
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => (id === undefined ? undefined : showLevel(id, ref.current!, pose)), [id, pose]);
  return ref;
}

export function Meter({ id, lit }: { id: number; lit?: boolean }) {
  return (
    <span ref={useLevel(id, fill)} className={`meter bar ${lit ? "lit" : ""}`} aria-hidden>
      <i />
    </span>
  );
}

type AvatarProps = {
  name: string;
  /** 选过的头像编号，没选就按昵称生成 */
  avatar?: string;
  /** 给了就跟着这个人的声音张嘴、跳动 */
  id?: number;
  size?: "xs" | "s" | "m" | "l" | "xl";
  off?: boolean;
  /** 出现时弹一下 */
  pop?: boolean;
  /** 自己的头像，点它可以换 */
  onPick?(): void;
};
export function Avatar({ name, avatar, id, size, off, pop, onPick }: AvatarProps) {
  const face = useMemo(() => faceOf(name, avatar), [name, avatar]);
  const body = useLevel(id, hop);
  const mouth = useLevel(id, speak);
  const look = { "--mx": face.mouth[0], "--my": face.mouth[1], ...(face.gape && { "--gape": face.gape }), ...(size && { "--s": `var(--face-${size})` }) } as CSSProperties;
  const picture = (
    <span ref={body} className="meter">
      <i className="body">
        <Sprite face={face} off={off} />
        <span ref={mouth} className="meter mouth">
          <i />
        </span>
      </i>
    </span>
  );
  if (onPick)
    return (
      <button type="button" className="avatar" data-off={off} style={look} aria-label={t("换头像")} title={t("换头像")} onClick={onPick}>
        {picture}
        <span className="edit">
          <Pencil />
        </span>
      </button>
    );
  return (
    <span className={`avatar ${pop ? "pop" : ""}`} data-off={off} style={look} aria-hidden>
      {picture}
    </span>
  );
}

type FaderProps = {
  label: string;
  value: number;
  min?: number;
  /** 不给就是 0–200% 的音量，正中是原声 */
  max?: number;
  step?: number;
  /** 在这个值的位置画一条短线 */
  mark?: number;
  /** 数值怎么显示，不给就是百分比 */
  text?: string;
  onChange(v: number): void;
  disabled?: boolean;
};
export function Fader(props: FaderProps) {
  const { min = 0, max = 200, mark } = props;
  const at = (v: number) => (v - min) / (max - min);
  return (
    <input
      type="range"
      aria-label={props.label}
      aria-valuetext={props.text}
      title={`${props.label} ${props.text ?? `${props.value}%`}${max === 200 ? t("，双击恢复 100%") : ""}`}
      className={`fader ${max === 200 || mark !== undefined ? "marked" : ""} disabled:opacity-40`}
      // 滑块两端各缩进半个宽度，填充和短线要跟着滑块中心走。背景定位的 100% 已经减掉了短线自己的宽度，得补回来
      style={
        {
          "--at": `calc(6px + (100% - 12px) * ${at(props.value)})`,
          ...(mark !== undefined && { "--mark": `calc(6px + (100% + var(--px) - 12px) * ${at(mark)} - var(--px) / 2)` }),
        } as CSSProperties
      }
      min={min}
      max={max}
      step={props.step ?? (max === 200 ? 5 : 1)}
      value={props.value}
      disabled={props.disabled}
      onChange={(e) => props.onChange(Number(e.target.value))}
      onDoubleClick={() => max === 200 && props.onChange(100)}
    />
  );
}

export function Segmented<T extends string>({ label, value, options, onChange }: { label: string; value: T; options: { id: T; name: string }[]; onChange(v: T): void }) {
  const box = useRef<HTMLDivElement>(null);
  const at = options.findIndex((o) => o.id === value);
  useLayoutEffect(() => {
    const el = box.current!;
    const place = () => {
      const b = el.querySelectorAll("button")[at];
      if (!b) return;
      el.style.setProperty("--x", `${b.offsetLeft}px`);
      el.style.setProperty("--w", `${b.offsetWidth}px`);
    };
    place();
    // 字体加载完、窗口变宽时各项的宽度会变
    const watch = new ResizeObserver(place);
    el.querySelectorAll("button").forEach((b) => watch.observe(b));
    return () => watch.disconnect();
  }, [at, options.length]);
  return (
    <div ref={box} role="group" aria-label={label} className="segmented">
      {at >= 0 && <i className="thumb" aria-hidden />}
      {options.map((o) => (
        <button key={o.id} type="button" aria-pressed={o.id === value} onClick={() => onChange(o.id)}>
          {say(o.name)}
        </button>
      ))}
    </div>
  );
}

const THEMES: { id: Settings["theme"]; name: Key }[] = [
  { id: "auto", name: "跟随系统" },
  { id: "light", name: "浅色" },
  { id: "dark", name: "深色" },
];
export function ThemePicker() {
  const { theme } = useStore(settings);
  return <Segmented label={t("外观")} value={theme} options={THEMES} onChange={(theme) => settings.set({ theme })} />;
}

/**
 * 对话框开着时，浏览器不让点它以外的任何东西，标题栏也在内。点在那上面就替它转达一下，
 * 否则窗口拖不动，点最小化却把对话框关了。返回 false 表示点的不是标题栏。
 */
function titleBar(e: MouseEvent) {
  const bar = document.querySelector("[data-titlebar]");
  const inside = (el: Element) => {
    const r = el.getBoundingClientRect();
    return e.clientX >= r.left && e.clientX < r.right && e.clientY >= r.top && e.clientY < r.bottom;
  };
  if (!bar || !inside(bar)) return false;
  const button = [...bar.querySelectorAll("button")].find(inside);
  if (e.button !== 0) return true;
  if (button) button.click();
  else void getCurrentWindow().startDragging();
  return true;
}

export function Dialog({ title, onClose, wide, children }: { title: string; onClose(): void; wide?: boolean; children: ReactNode }) {
  const ref = useRef<HTMLDialogElement>(null);
  const heading = useId();
  useLayoutEffect(() => {
    const el = ref.current!;
    el.showModal();
    // 有要填的内容就直接能打字，没有就不让焦点落在关闭按钮上
    (el.querySelector<HTMLElement>("[data-first]") ?? el).focus();
    return () => {
      leaveGhost(el, { opacity: 0, transform: "translateY(12px)" }, { scrim: true });
      // 关掉再移除，焦点才会回到打开它的按钮上
      el.close();
    };
  }, []);
  return (
    <dialog
      ref={ref}
      tabIndex={-1}
      aria-labelledby={heading}
      // 这两个事件会从里层的窗口传上来，只认自己的，否则按一次 Esc 会把两层都关掉
      onClose={(e) => e.target === ref.current && onClose()}
      onCancel={(e) => {
        if (e.target !== ref.current) return;
        e.preventDefault();
        onClose();
      }}
      onMouseDown={(e) => e.target === ref.current && !titleBar(e) && onClose()}
      className={`sheet box m-auto max-h-[86vh] w-[calc(100%-2rem)] overflow-hidden text-text ${wide ? "max-w-3xl" : "max-w-[480px]"}`}
    >
      <div className="flex max-h-[86vh] flex-col">
        <header className="flex shrink-0 items-center justify-between bg-text py-1 pr-1 pl-4 text-ground">
          <h2 id={heading}>{title}</h2>
          <button className="btn-icon hover:!bg-ground hover:!text-text" aria-label={t("关闭对话框")} onClick={onClose}>
            <Close />
          </button>
        </header>
        {children}
      </div>
    </dialog>
  );
}

/** 设置里的一组：小标题、方框、下面的说明 */
export function Group({ title, note, children }: { title: string; note?: ReactNode; children: ReactNode }) {
  return (
    <section>
      <h3 className="mb-2 text-gold">{title}</h3>
      <div className="group-box">{children}</div>
      {note && <p className="mt-2 text-dim">{note}</p>}
    </section>
  );
}

export function Toggle({ label, hint, checked, onChange, plain }: { label: string; hint?: string; checked: boolean; onChange(v: boolean): void; plain?: boolean }) {
  return (
    <label className={`flex items-center justify-between gap-4 ${plain ? "" : "px-3 py-2.5"}`}>
      <span>
        {label}
        {hint && <span className="block text-dim">{hint}</span>}
      </span>
      <input type="checkbox" role="switch" className="switch" checked={checked} onChange={(e) => onChange(e.target.checked)} />
    </label>
  );
}
