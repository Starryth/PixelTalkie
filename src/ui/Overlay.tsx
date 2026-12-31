import { useEffect, useState } from "react";
import { native } from "../lib/native";
import type { OverlayRow } from "../lib/session";
import { Avatar } from "./controls";
import { Mic } from "./icons";

/** 窗口里放得下这么多人，再多就只显示自己和正在说话的 */
const FIT = 8;
/** 说完再留一会儿，名字才不会忽隐忽现 */
const LINGER = 2000;

/** 悬浮窗的内容：单独一个透明窗口，由主窗口告诉它谁在说话。 */
export function Overlay({ corner }: { corner: string }) {
  const [rows, setRows] = useState<OverlayRow[]>([]);
  useEffect(() => {
    let timer = 0;
    const talking = new Set<number>();
    const stopped = new Map<number, number>();
    const show = (all: OverlayRow[]) => {
      clearTimeout(timer);
      const now = Date.now();
      for (const r of all) {
        if (r.speaking) talking.add(r.id);
        else if (talking.delete(r.id)) stopped.set(r.id, now);
      }
      if (all.length <= FIT) return setRows(all);
      // 第一个是自己
      const heard = all.filter((r, i) => !i || r.speaking || now - (stopped.get(r.id) ?? 0) < LINGER);
      setRows(heard.slice(0, FIT));
      if (heard.some((r, i) => i && !r.speaking)) timer = window.setTimeout(() => show(all), LINGER);
    };
    void native.onOverlayRows(show).then(() => native.overlayReady());
  }, []);
  const right = corner.startsWith("right");
  return (
    <ul className={`flex h-full flex-col gap-1.5 p-1.5 ${right ? "items-end" : "items-start"} ${corner.endsWith("bottom") ? "justify-end" : ""}`}>
      {rows.map((r) => (
        <li
          key={r.id}
          data-speaking={r.speaking}
          className={`flex max-w-full items-center gap-2 bg-[#18261f]/85 transition-opacity duration-150 ${right ? "flex-row-reverse pl-2.5" : "pr-2.5"} ${r.speaking ? "" : "opacity-60"}`}
        >
          <Avatar name={r.name} avatar={r.avatar} size="xs" off={r.muted} />
          <span className="name truncate">{r.name}</span>
          {r.muted && (
            <span className="shrink-0 text-red">
              <Mic off />
            </span>
          )}
        </li>
      ))}
    </ul>
  );
}
