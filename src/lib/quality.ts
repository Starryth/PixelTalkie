// 共享画面的画质：分辨率、帧率和推荐码率

export const HEIGHTS: { value: number; name: string }[] = [
  { value: 720, name: "720p" },
  { value: 1080, name: "1080p" },
  { value: 1440, name: "1440p（2K）" },
  { value: 2160, name: "2160p（4K）" },
];
export const RATES = [30, 60, 120];

/** 码率滑块的范围 */
export const KBPS = { min: 1000, max: 50_000, step: 500 };

type Size = { width: number; height: number };

/** 画面只缩小不放大。竖屏按短边算，和后端一致 */
export const realHeight = (height: number, source?: Size | null) => (source ? Math.min(height, source.width, source.height) : height);

/** 以 1080p 60 帧 10 Mbps 为准。像素和帧数翻倍时，相邻的像素、相邻的帧更像，码率不用跟着翻倍 */
export function recommend(height: number, fps: number, source?: Size | null): number {
  const h = realHeight(height, source);
  const kbps = 10_000 * ((h * h) / (1080 * 1080)) ** 0.8 * (fps / 60) ** 0.6;
  return Math.min(KBPS.max, Math.max(KBPS.min, Math.round(kbps / KBPS.step) * KBPS.step));
}

/** 整数不带小数点：10、6.5 */
export const mbps = (kbps: number) => `${Math.round(kbps / 100) / 10}`;
