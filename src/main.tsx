import { createRoot } from "react-dom/client";
import { App } from "./ui/App";
import { Overlay } from "./ui/Overlay";
import { catchErrors } from "./lib/log";
import { init } from "./lib/session";
import { initPixels } from "./lib/pixel";
import { initTheme } from "./lib/theme";
import "./style.css";

catchErrors();

// 这是软件不是网页：去掉右键菜单和刷新，免得误操作掉线
if (import.meta.env.PROD) {
  window.addEventListener("contextmenu", (e) => {
    if (!(e.target as Element).closest("input, textarea, .select-text")) e.preventDefault();
  });
  window.addEventListener("keydown", (e) => {
    if (e.key === "F5" || (e.ctrlKey && e.key.toLowerCase() === "r")) e.preventDefault();
  });
}

// 文件拖到聊天以外的地方：不理它，否则整个页面会变成那个文件，也就掉线了
window.addEventListener("dragover", (e) => {
  if (e.defaultPrevented) return;
  e.preventDefault();
  e.dataTransfer!.dropEffect = "none";
});
window.addEventListener("drop", (e) => e.preventDefault());

const page = document.documentElement;
// 不在前台时，装饰性的动画停下，标题栏变暗
const focus = () => (page.dataset.active = String(document.hasFocus()));
window.addEventListener("focus", focus);
window.addEventListener("blur", focus);
focus();
initPixels();

const root = createRoot(document.getElementById("root")!);
const overlay = location.hash.match(/^#overlay=([a-z-]+)$/);
if (overlay) {
  // 悬浮窗叠在游戏上，固定用深色
  document.body.style.background = "transparent";
  page.dataset.theme = "dark";
  root.render(<Overlay corner={overlay[1]} />);
} else {
  initTheme();
  init();
  root.render(<App />);
}
