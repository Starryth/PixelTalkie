import { useEffect, useState } from "react";
import { say, t } from "../lib/lang";
import type { HotKey } from "../lib/native";
import { pauseHotkeys } from "../lib/session";

const SIDES: Record<string, [number, string]> = {
  ShiftLeft: [0xa0, "左 Shift"],
  ShiftRight: [0xa1, "右 Shift"],
  ControlLeft: [0xa2, "左 Ctrl"],
  ControlRight: [0xa3, "右 Ctrl"],
  AltLeft: [0xa4, "左 Alt"],
  AltRight: [0xa5, "右 Alt"],
};
const MOUSE: Record<number, [number, string]> = { 1: [4, "鼠标中键"], 3: [5, "鼠标侧键 1"], 4: [6, "鼠标侧键 2"] };

function keyName(e: KeyboardEvent) {
  if (e.code === "Space") return "空格";
  if (e.code.startsWith("Numpad") && e.key.length === 1) return `小键盘 ${e.key}`;
  return e.key.length === 1 ? e.key.toUpperCase() : e.key;
}

/** 按键的名字存的是中文，显示时再翻译。组合键要拆开，一个一个来 */
export const keyLabel = (k: HotKey) => k.label.split(" + ").map(say).join(" + ");

/** 点一下，再按想用的键。combo 允许 Ctrl+M 这样的组合；否则 Ctrl 等键可以单独使用。 */
export function KeyButton({ label, value, combo, onChange }: { label: string; value: HotKey | null; combo?: boolean; onChange(k: HotKey | null): void }) {
  const [listening, setListening] = useState(false);

  useEffect(() => {
    if (!listening) return;
    pauseHotkeys(true);
    const done = (k?: HotKey) => {
      if (k) onChange(k);
      setListening(false);
    };
    const key = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") return done();
      const side = SIDES[e.code];
      if (side) {
        if (!combo) done({ code: side[0], label: side[1] });
        return;
      }
      // 浏览器的 keyCode 与 Windows 虚拟键码一致
      if (!(e.keyCode > 0 && e.keyCode < 255) || e.keyCode === 229) return;
      const mods = combo ? { ctrl: e.ctrlKey, alt: e.altKey, shift: e.shiftKey } : {};
      const prefix = [mods.ctrl && "Ctrl", mods.alt && "Alt", mods.shift && "Shift"].filter(Boolean);
      done({ code: e.keyCode, label: [...prefix, keyName(e)].join(" + "), ...mods });
    };
    const mouse = (e: MouseEvent) => {
      const b = MOUSE[e.button];
      if (!b) return;
      e.preventDefault();
      done({ code: b[0], label: b[1] });
    };
    window.addEventListener("keydown", key, true);
    window.addEventListener("mousedown", mouse, true);
    return () => {
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("mousedown", mouse, true);
      pauseHotkeys(false);
    };
  }, [listening]);

  const name = value ? keyLabel(value) : t("未设置");
  return (
    <div className="flex items-center justify-between gap-3 p-3">
      <span>{label}</span>
      <span className="flex items-center gap-1">
        {value && combo && !listening && (
          <button className="px-2 text-dim hover:text-text" onClick={() => onChange(null)}>
            {t("清除")}
          </button>
        )}
        <button className={`btn min-w-28 ${listening ? "!bg-accent !text-ink" : ""}`} aria-label={`${label}${t("：")}${name}`} onClick={() => setListening(!listening)}>
          {listening ? t("请按键，Esc 取消") : name}
        </button>
      </span>
    </div>
  );
}
