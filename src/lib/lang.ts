// 界面语言。代码里直接写中文，英文在 en.ts 里，中文原句就是它的编号
import { useSyncExternalStore } from "react";
import { en, spoken } from "./en";
import { settings } from "./settings";

export type Key = keyof typeof en;
type Values = Record<string, string | number>;

const system = navigator.language.toLowerCase().startsWith("zh") ? "zh" : "en";
export const lang = (): "zh" | "en" => {
  const chosen = settings.get().language;
  return chosen === "auto" ? system : chosen;
};

/** 换语言时让组件重画。只在最外层用一次，里面的会跟着重画 */
export const useLang = () => useSyncExternalStore(settings.subscribe, lang);

const fill = (text: string, values: Values) => text.replace(/\{(\w+)\}/g, (all, k) => String(values[k] ?? all));

/** 界面上的字。en.ts 里没有的句子，编译时就会报错。values 填进 {名字} 的位置 */
export function t(key: Key, values: Values = {}): string {
  return fill(lang() === "zh" ? key : en[key], values);
}

/** 带空位的句子，用来认出后端拼好的报错 */
const patterns = Object.entries(spoken)
  .filter(([zh]) => zh.includes("{"))
  .map(([zh, text]) => {
    const names = [...zh.matchAll(/\{(\w+)\}/g)].map((m) => m[1]);
    const shape = zh
      .split(/\{\w+\}/)
      .map((s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
      .join("(.+?)");
    return { names, text, shape: new RegExp(`^${shape}$`, "s") };
  });

const HALF: Record<string, string> = { "，": ", ", "。": ". ", "：": ": ", "（": " (", "）": ")", "、": ", " };

/**
 * 翻译已经成形的句子：后端、房主和服务器给的报错都是中文，旧版本也一样，在这里认出来再换成英文。
 * 认不出的原样返回，所以本来就是英文、或者是别人起的名字，都可以放心传进来。
 */
export function say(text: string): string {
  if (lang() === "zh") return text;
  if (Object.hasOwn(en, text)) return en[text as Key];
  for (const { names, text: english, shape } of patterns) {
    const m = text.match(shape);
    if (m) return fill(english, Object.fromEntries(names.map((n, i) => [n, say(m[i + 1])])));
  }
  // “做什么失败了：系统给的原因”
  const colon = text.indexOf("：");
  if (colon > 0 && Object.hasOwn(en, text.slice(0, colon))) return `${en[text.slice(0, colon) as Key]}: ${tail(text.slice(colon + 1))}`;
  return text;
}

const tail = (text: string) => {
  const said = say(text);
  return said === text ? text.replace(/[，。：（）、]/g, (c) => HALF[c]).trim() : said;
};
