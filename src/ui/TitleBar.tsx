import { getCurrentWindow } from "@tauri-apps/api/window";
import { t } from "../lib/lang";
import { isNative } from "../lib/native";
import { Close, Minus, Square } from "./icons";

/** 窗口没有系统标题栏，这一条自己画：左边能拖动，右边是最小化、最大化、关闭 */
export function TitleBar() {
  if (!isNative) return null;
  const w = getCurrentWindow();
  const buttons = [
    { name: t("最小化"), icon: <Minus />, act: () => w.minimize() },
    { name: t("最大化或还原"), icon: <Square />, act: () => w.toggleMaximize() },
    { name: t("关闭窗口"), bad: true, icon: <Close />, act: () => w.close() },
  ];
  return (
    <header data-titlebar className="flex h-9 shrink-0 items-stretch border-b-(length:--px) border-text bg-panel">
      <div data-tauri-drag-region className="flex min-w-0 flex-1 items-center gap-2 pl-3">
        <Wave />
        <span className="pointer-events-none">PixelTalkie</span>
      </div>
      {buttons.map((b) => (
        <button key={b.name} aria-label={b.name} title={b.name} tabIndex={-1} className={`grid w-11 place-items-center ${b.bad ? "hover:bg-red-fill hover:text-ink" : "hover:bg-text hover:text-ground"}`} onClick={() => void b.act()}>
          {b.icon}
        </button>
      ))}
    </header>
  );
}

const Wave = () => (
  <svg className="icon pointer-events-none" viewBox="0 0 12 12" fill="currentColor" shapeRendering="crispEdges" aria-hidden>
    <path d="M0 5h2v2H0zM3 3h2v6H3zM6 0h2v12H6zM9 4h2v4H9z" />
  </svg>
);
