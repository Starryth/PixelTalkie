import { getCurrentWindow } from "@tauri-apps/api/window";
import { t } from "../lib/lang";
import { native } from "../lib/native";
import { view } from "../lib/session";
import { settings, type Settings } from "../lib/settings";
import { useStore } from "../lib/store";
import { Dialog } from "./controls";

/** 第一次点关闭时问一下。缩到托盘后麦克风还开着，要让人知道 */
export function CloseDialog({ onClose }: { onClose(): void }) {
  const { phase, muted, deafened } = useStore(view);
  const choose = async (closeTo: Settings["closeTo"]) => {
    settings.set({ closeTo });
    onClose();
    // 等后端记下选择，再关一次窗口，这次它就知道该怎么做了
    await native.setOnClose(closeTo);
    await getCurrentWindow().close();
  };
  return (
    <Dialog title={t("关闭窗口")} onClose={onClose}>
      <div className="flex flex-col gap-4 p-5">
        <p>{t(phase !== "room" ? "缩到托盘后，软件会继续在后台运行。" : muted || deafened ? "缩到托盘后你还在房间里，麦克风保持静音。" : "缩到托盘后你还在房间里，麦克风照常开着。")}</p>
        <p className="text-dim">{t("托盘在屏幕右下角，图标可能收在“^”里。点图标打开窗口，右键点可以静音或退出。")}</p>
        <div className="mt-1 flex flex-wrap justify-end gap-4">
          <button className="btn" onClick={() => void choose("quit")}>
            {t("退出软件")}
          </button>
          <button data-first className="btn-main" onClick={() => void choose("tray")}>
            {t("缩到托盘")}
          </button>
        </div>
        <p className="text-dim">{t("以后点关闭都照这次选的来，设置里可以改。")}</p>
      </div>
    </Dialog>
  );
}
