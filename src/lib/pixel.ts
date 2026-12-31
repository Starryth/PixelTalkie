// 像素风要好看，每个“像素”必须正好占整数个屏幕像素，否则边缘发虚。
// 显示器缩放比例各不相同，这里按当前比例算出最接近理想大小的那一档，写进 CSS 变量。

import { settings } from "./settings";

const root = document.documentElement;

type Font = { size: number; dots: number; scale: number };

/** 点阵字体只有按整数倍放大才清楚：在给定的几套字里挑最接近目标大小的 */
function font(target: number, dpr: number, sets = [12, 10]): Font {
  let best: Font | undefined;
  for (const dots of sets) {
    for (let scale = 1; scale <= 12; scale++) {
      const size = (dots * scale) / dpr;
      if (size >= 11.9 && (!best || Math.abs(size - target) < Math.abs(best.size - target))) best = { size, dots, scale };
    }
  }
  return best!;
}

/** 正文有两档：默认用笔画完整的 12 点字，另一档是 10 点字。哪档更大取决于显示器缩放比例 */
function bodies(dpr: number) {
  const main = font(16, dpr, [12]);
  const other = font(main.size * 1.1, dpr, [10]);
  return { main, small: main.size < other.size ? main : other, large: main.size < other.size ? other : main };
}

/** 当前正文用的是大号还是小号 */
export function textSize(): "small" | "large" {
  const { textSize: s } = settings.get();
  const b = bodies(window.devicePixelRatio || 1);
  return s !== "auto" ? s : b.main === b.large ? "large" : "small";
}

function measure() {
  const dpr = window.devicePixelRatio || 1;
  const body = bodies(dpr)[textSize()];
  const title = font(body.size * 1.45, dpr);
  const whole = (css: number) => Math.max(1, Math.round(css * dpr)) / dpr;
  const set = (name: string, v: string) => root.style.setProperty(name, v);
  set("--body-size", `${body.size}px`);
  set("--body-line", `${whole(body.size * 1.5)}px`);
  set("--body-font", `"Pixel ${body.dots}"`);
  set("--title-size", `${title.size}px`);
  set("--title-line", `${whole(title.size * 1.35)}px`);
  set("--title-font", `"Pixel ${title.dots}"`);
  // 边框和文字笔画用同一套格子
  set("--px", `${(2 * body.scale) / dpr}px`);
  set("--dot", `${body.scale / dpr}px`);
  set("--icon", `${12 * whole(1.65)}px`);
  // 头像是 14×14 格
  for (const [name, cell] of [["xs", 1.6], ["s", 2.2], ["m", 3.2], ["l", 5], ["xl", 8]] as const) set(`--face-${name}`, `${14 * whole(cell)}px`);
}

export function initPixels() {
  const again = () => {
    measure();
    // 窗口拖到另一台缩放不同的显示器上时重算
    matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`).addEventListener("change", again, { once: true });
  };
  again();
  let was = settings.get().textSize;
  settings.subscribe(() => {
    if (settings.get().textSize === was) return;
    was = settings.get().textSize;
    measure();
  });
}
