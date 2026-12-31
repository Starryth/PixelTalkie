import { useState } from "react";
import { say, t } from "../lib/lang";
import type { LocalAddress } from "../lib/native";
import { notify } from "../lib/session";
import { Dialog, Segmented } from "./controls";
import { Copy } from "./icons";

export function InviteDialog({ port, addresses, server, onClose }: { port: number; addresses: LocalAddress[]; server: boolean; onClose(): void }) {
  const [ip, setIp] = useState(addresses[0]?.ip ?? "");
  const url = `https://${ip}:${port}`;

  return (
    <Dialog title={t("用浏览器加入")} onClose={onClose}>
      <div className="flex flex-col gap-5 overflow-y-auto p-5">
        {addresses.length > 1 && <Segmented label={t("网络")} value={ip} options={addresses.map((a) => ({ id: a.ip, name: say(a.network) }))} onChange={setIp} />}
        <div className="flex flex-wrap items-center justify-center gap-x-4 gap-y-3">
          <span className="[overflow-wrap:anywhere] select-text">{url}</span>
          <button className="btn" onClick={() => navigator.clipboard.writeText(url).then(() => notify("网址已复制"), () => notify("复制失败，请手动输入", true))}>
            <Copy />
            {t("复制网址")}
          </button>
        </div>
        <ol className="list-decimal space-y-2 pl-6 text-dim">
          <li>{t(server ? "朋友的电脑能上网就行。进来时要输入服务器的密码。" : "朋友的电脑要和你在同一个局域网，或者用同一款组网软件加入同一个网络。")}</li>
          <li>{t("把网址发给朋友，在浏览器里打开。")}</li>
          <li>
            {t(
              server
                ? "浏览器会提示连接不安全，因为证书是服务器自己签发的。点“高级”，再点“继续访问”。"
                : "浏览器会提示连接不安全，因为证书是这台电脑自己签发的。点“高级”，再点“继续访问”。",
            )}
          </li>
        </ol>
      </div>
    </Dialog>
  );
}
