import { useMemo } from "react";
import { t, type Key } from "../lib/lang";
import { settings } from "../lib/settings";
import { useStore } from "../lib/store";
import { Avatar, Dialog } from "./controls";
import { FACES, faceOf, type Group } from "./faces";

const GROUPS: { id: Group; name: Key }[] = [
  { id: "people", name: "人物" },
  { id: "animals", name: "动物" },
  { id: "roles", name: "角色" },
];

/** 从现成的头像里挑一个，点了立刻生效 */
export function FaceDialog({ onClose }: { onClose(): void }) {
  const { name, avatar } = useStore(settings);
  const face = useMemo(() => faceOf(name, avatar), [name, avatar]);
  const pick = (avatar: string) => settings.set({ avatar });
  const random = () => {
    const others = FACES.filter((f) => f.id !== face.id);
    pick(others[Math.floor(Math.random() * others.length)].id);
  };
  return (
    <Dialog title={t("换头像")} wide onClose={onClose}>
      <div className="me flex shrink-0 flex-wrap items-center gap-x-5 gap-y-3 p-5">
        <Avatar key={face.id} name={name} avatar={avatar} size="xl" pop />
        <div className="min-w-0 flex-1">
          <p className="truncate">{t(face.name)}</p>
          <p className="text-dim">{t("点一下就换，朋友也会看到。")}</p>
        </div>
        <div className="flex flex-wrap gap-4">
          <button className="btn" onClick={random}>
            {t("随机换一个")}
          </button>
          <button className="btn" disabled={!face.id} onClick={() => pick("")}>
            {t("按昵称生成")}
          </button>
        </div>
      </div>
      <div className="flex min-h-0 flex-col gap-5 overflow-y-auto px-5 pb-5">
        {GROUPS.map((g) => (
          <section key={g.id} aria-label={t(g.name)}>
            <h3 className="mb-3 text-gold">{t(g.name)}</h3>
            <div className="faces">
              {FACES.filter((f) => f.group === g.id).map((f) => (
                <button key={f.id} aria-label={t(f.name)} title={t(f.name)} aria-pressed={f.id === face.id} onClick={() => pick(f.id)}>
                  <Avatar name="" avatar={f.id} size="l" />
                </button>
              ))}
            </div>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
