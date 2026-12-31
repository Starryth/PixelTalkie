// 日志：在软件里记到文件（见 core/src/journal.rs），在浏览器里只写到控制台
import { errorText, isNative, native } from "./native";

// 会发给别人看：不要写昵称、房间名、密码和聊天内容。IP 由后端统一遮掉
const write = (level: "info" | "warn" | "error") => (what: string, why?: unknown) => {
  // 浏览器的报错，名字往往比说明更有用
  const text = why === undefined ? what : `${what}：${why instanceof DOMException ? `${why.name} ` : ""}${errorText(why)}`;
  if (isNative) native.writeLog(level, text).catch(() => {});
  else console[level](text);
};

export const log = { info: write("info"), warn: write("warn"), error: write("error") };

/** 没人处理的错误也记下来，不然界面坏了都不知道为什么 */
export function catchErrors() {
  const where = (e: unknown) => (e instanceof Error && e.stack ? e.stack : errorText(e));
  window.addEventListener("error", (e) => {
    // 这一条是浏览器的提醒，不影响使用，量却很大
    if (!e.message.startsWith("ResizeObserver loop")) log.error("页面出错", e.error ? where(e.error) : e.message);
  });
  window.addEventListener("unhandledrejection", (e) => log.error("页面里有个操作失败了", where(e.reason)));
}
