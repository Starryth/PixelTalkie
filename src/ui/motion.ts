// CSS 自己做不了的两种动画：东西消失时的退场、列表变化时其他项滑到新位置
import { useLayoutEffect, useRef, type RefObject } from "react";

/** 和 style.css 的 --ease-glide 一致 */
const GLIDE = "cubic-bezier(0.2, 0.8, 0.2, 1)";
const calm = matchMedia("(prefers-reduced-motion: reduce)");
const skip = () => calm.matches || document.hidden;

/**
 * 元素马上要被移除：在原地留一个不能操作的替身，播完退场再消失。
 * 真正的元素立刻移除，所以状态不会因为动画没播完而错乱。
 */
export function leaveGhost(el: HTMLElement, to: Keyframe, { ms = 180, scrim = false } = {}) {
  const box = el.getBoundingClientRect();
  if (skip() || !box.width) return;
  const ghost = document.createElement("div");
  const copy = el.cloneNode(true) as HTMLElement;
  ghost.className = el.className;
  ghost.append(...copy.childNodes);
  ghost.inert = true;
  ghost.ariaHidden = "true";
  ghost.querySelectorAll("[id]").forEach((e) => e.removeAttribute("id"));
  Object.assign(ghost.style, {
    position: "fixed",
    left: `${box.left}px`,
    top: `${box.top}px`,
    width: `${box.width}px`,
    height: `${box.height}px`,
    margin: "0",
    maxHeight: "none",
    maxWidth: "none",
    zIndex: "60",
    pointerEvents: "none",
    animation: "none",
    transition: "none",
    transform: "none",
  });
  const all: Element[] = [ghost];
  if (scrim) {
    const shade = document.createElement("div");
    Object.assign(shade.style, { position: "fixed", inset: "0", zIndex: "59", pointerEvents: "none", background: "rgb(8 14 10 / 0.62)" });
    all.unshift(shade);
  }
  document.body.append(...all);
  // 复制出来的元素不记得滚动位置和下拉框选了哪项
  const now = ghost.querySelectorAll("*");
  el.querySelectorAll("*").forEach((e, i) => {
    if (e.scrollTop) now[i].scrollTop = e.scrollTop;
    if (e instanceof HTMLSelectElement) (now[i] as HTMLSelectElement).selectedIndex = e.selectedIndex;
  });
  for (const e of all) {
    e.animate([{}, e === ghost ? to : { opacity: 0 }], { duration: ms, easing: "ease-out", fill: "forwards" }).finished.then(
      () => e.remove(),
      () => e.remove(),
    );
  }
}

/** 组件移除时播放退场。when 返回 false 时不播，例如整个页面一起换掉的时候。 */
export function useLeave(ref: RefObject<HTMLElement | null>, to: Keyframe, when: () => boolean = () => true) {
  useLayoutEffect(() => {
    const el = ref.current;
    return () => {
      if (el && when()) leaveGhost(el, to);
    };
  }, []);
}

/** 有人加入或离开时，其余的项滑到新位置，而不是跳过去。 */
export function useGlide(ref: RefObject<HTMLElement | null>) {
  const last = useRef(new Map<Element, [number, number]>());
  useLayoutEffect(() => {
    const now = new Map<Element, [number, number]>();
    for (const e of (ref.current?.children ?? []) as Iterable<HTMLElement>) now.set(e, [e.offsetLeft, e.offsetTop]);
    const was = last.current;
    last.current = now;
    const changed = now.size !== was.size || [...now.keys()].some((e) => !was.has(e));
    if (!changed || skip()) return;
    now.forEach(([x, y], e) => {
      const p = was.get(e);
      if (p && (p[0] !== x || p[1] !== y)) e.animate([{ transform: `translate(${p[0] - x}px, ${p[1] - y}px)` }, { transform: "none" }], { duration: 280, easing: GLIDE });
    });
  });
}
