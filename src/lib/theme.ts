// 外观：跟随系统、浅色、深色。颜色本身都写在 style.css 里，这里只决定用哪一套
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { isNative } from "./native";
import { settings } from "./settings";

const page = document.documentElement;
const calm = matchMedia("(prefers-reduced-motion: reduce)");
const night = matchMedia("(prefers-color-scheme: dark)");

function dress() {
  const { theme } = settings.get();
  if (theme === "auto") delete page.dataset.theme;
  else page.dataset.theme = theme;
  // 拉大窗口时，页面还没画到的地方先露出这个颜色（和 style.css 的 --color-ground 一致）
  const dark = theme === "auto" ? night.matches : theme === "dark";
  if (isNative) void getCurrentWebviewWindow().setBackgroundColor(dark ? "#18261f" : "#cdd9a6").catch(() => {});
}

export function initTheme() {
  dress();
  night.addEventListener("change", dress);
  let was = settings.get().theme;
  settings.subscribe(() => {
    const { theme } = settings.get();
    if (theme === was) return;
    was = theme;
    // 整个画面淡入淡出地换，不会先闪一下
    if (!document.startViewTransition || document.hidden || calm.matches) return dress();
    document.startViewTransition(dress);
  });
}
