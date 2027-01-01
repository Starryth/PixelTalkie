import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { say, t, type Key } from "../lib/lang";
import { errorText, native, type FoundRoom } from "../lib/native";
import { createRoom, joinRoom, notify, view } from "../lib/session";
import { settings, type Settings } from "../lib/settings";
import { JoinError, parseAddress } from "../lib/signal";
import { useStore } from "../lib/store";
import { Avatar, Dialog, Segmented, ThemePicker } from "./controls";
import { FaceDialog } from "./FaceDialog";
import { Close, Lock, Server, Sliders } from "./icons";
import { useGlide } from "./motion";
import { SettingsDialog } from "./SettingsDialog";

/** address：手动输入的地址，成功后记下来，下次直接点 */
type Target = { label: string; host: string; port: number; server?: boolean; address?: string; /** 上一次为什么没进去 */ error?: string };
const PAGES: { id: Settings["lobby"]; name: Key }[] = [
  { id: "near", name: "附近的房间" },
  { id: "server", name: "服务器" },
];

export function Lobby({ busy }: { busy: boolean }) {
  const { name, avatar, lastAddress, recent, lobby, servers } = useStore(settings);
  const [roomName, setRoomName] = useState("");
  const [password, setPassword] = useState("");
  const [address, setAddress] = useState(lastAddress);
  const [asking, setAsking] = useState<Target | null>(null);
  const [tuning, setTuning] = useState(false);
  const [picking, setPicking] = useState(false);

  const named = () => {
    if (settings.get().name.trim()) return true;
    notify("先填一个昵称，朋友才知道你是谁", true);
    document.getElementById("nickname")?.focus();
    return false;
  };

  const join = async (to: Target, pw: string) => {
    if (!named()) return;
    try {
      const { host, port, server } = to;
      await joinRoom({ host, port, server }, pw);
      if (to.server) {
        const others = settings.get().servers.filter((s) => s.address !== to.address);
        settings.set({ servers: [{ address: to.address!, name: view.get().room, password: pw }, ...others].slice(0, 8) });
      } else if (to.address) {
        const others = settings.get().recent.filter((r) => r.address !== to.address);
        settings.set({ recent: [{ room: view.get().room, address: to.address }, ...others].slice(0, 5) });
      }
    } catch (e) {
      if (e instanceof JoinError && (e.code === "need-password" || e.code === "password")) {
        setAsking({ ...to, error: e.code === "password" ? e.message : undefined });
      } else notify(errorText(e), true);
    }
  };

  const create = async (e: FormEvent) => {
    e.preventDefault();
    if (!named()) return;
    await createRoom(roomName.trim() || t("{name}的房间", { name: settings.get().name.trim() }), password).catch((e) => notify(errorText(e), true));
  };

  const joinByAddress = (input: string) => {
    const text = input.trim();
    const a = parseAddress(text);
    if (!a) return notify("地址格式不对，应该像 26.12.34.56 这样", true);
    settings.set({ lastAddress: text });
    void join({ label: text, address: text, ...a }, "");
  };

  const joinServer = (input: string, pw: string) => {
    const text = input.trim();
    const a = parseAddress(text);
    if (!a) return notify("地址格式不对，应该像 203.0.113.5 或 voice.example.com 这样", true);
    void join({ label: text, address: text, server: true, ...a }, pw);
  };

  return (
    <main className="page grid h-full grid-cols-[292px_minmax(0,1fr)] gap-6 p-4">
      <aside className="box flex min-h-0 flex-col gap-5 overflow-y-auto p-5">
        <div className="me flex flex-col items-center gap-3">
          <Avatar name={name} avatar={avatar} size="xl" onPick={() => setPicking(true)} />
          <input
            id="nickname"
            aria-label={t("我的昵称")}
            className="field text-center"
            maxLength={24}
            value={name}
            placeholder={t("填一个昵称")}
            onChange={(e) => settings.set({ name: e.target.value })}
          />
        </div>

        <form className="flex flex-col gap-3" onSubmit={create}>
          <h2 className="text-gold">{t("开一个房间")}</h2>
          <Line label={t("房间名")}>
            <input className="field" maxLength={32} value={roomName} placeholder={name.trim() ? t("{name}的房间", { name: name.trim() }) : t("今晚开黑")} onChange={(e) => setRoomName(e.target.value)} />
          </Line>
          <Line label={t("密码")}>
            <input className="field" type="password" autoComplete="off" maxLength={64} value={password} placeholder={t("不设")} onChange={(e) => setPassword(e.target.value)} />
          </Line>
          <button className="btn-main mt-1" disabled={busy}>
            {t("创建并进入")}
          </button>
        </form>

        <div className="mt-auto">
          <ThemePicker />
        </div>
      </aside>

      <div className="flex min-h-0 min-w-0 flex-col gap-4">
        <header className="flex shrink-0 items-center justify-between gap-4 p-1">
          <h1 className="sr-only">{t("选择房间")}</h1>
          <div className="w-64">
            <Segmented label={t("连接方式")} value={lobby} options={PAGES} onChange={(lobby) => settings.set({ lobby })} />
          </div>
          <button className="btn" disabled={busy} onClick={() => setTuning(true)}>
            <Sliders />
            {t("设置")}
          </button>
        </header>
        <div key={lobby} className="rise flex min-h-0 flex-1 flex-col gap-4">
        {lobby === "near" ? (
          <>
            <Nearby
              busy={busy}
              onJoin={(r) => {
                const to = { label: r.name, host: r.address, port: r.port };
                if (!r.locked) void join(to, "");
                else if (named()) setAsking(to);
              }}
            />
            <form
              className="box m-1 flex shrink-0 flex-col gap-3 p-3"
              onSubmit={(e) => {
                e.preventDefault();
                joinByAddress(address);
              }}
            >
              <div className="flex items-center gap-4 p-1">
                <label className="shrink-0" htmlFor="address">
                  {t("房主的地址")}
                </label>
                <input id="address" className="field min-w-0 flex-1" value={address} placeholder="26.12.34.56" onChange={(e) => setAddress(e.target.value)} />
                <button className="btn" disabled={busy || !address.trim()}>
                  {t("加入")}
                </button>
              </div>
              {recent.length > 0 && (
                <ul className="flex gap-1 overflow-x-auto [scrollbar-width:none]" aria-label={t("最近加入过")}>
                  {recent.map((r) => (
                    <li key={r.address} className="shrink-0">
                      <button type="button" disabled={busy} className="px-2 py-1 text-dim hover:bg-text hover:text-ground" title={t("再次加入 {address}", { address: r.address })} onClick={() => joinByAddress(r.address)}>
                        ▶ {r.room}
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </form>
          </>
        ) : (
          <Servers busy={busy} list={servers} onJoin={joinServer} />
        )}
        </div>
      </div>

      {tuning && <SettingsDialog onClose={() => setTuning(false)} />}
      {asking && (
        <PasswordDialog
          label={asking.label}
          error={asking.error}
          onClose={() => setAsking(null)}
          onSubmit={(pw) => {
            const to = asking;
            setAsking(null);
            void join(to, pw);
          }}
        />
      )}
      {picking && <FaceDialog onClose={() => setPicking(false)} />}
    </main>
  );
}

/** 虚拟局域网里朋友开的房间，会自动出现 */
function Nearby({ busy, onJoin }: { busy: boolean; onJoin(r: FoundRoom): void }) {
  const [rooms, setRooms] = useState<FoundRoom[]>([]);
  const list = useRef<HTMLUListElement>(null);
  useGlide(list);
  useEffect(() => {
    let alive = true;
    const refresh = () => native.foundRooms().then((r) => alive && setRooms(r)).catch(() => {});
    void refresh();
    const timer = setInterval(refresh, 1200);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);

  if (!rooms.length)
    return (
      <Empty title={t("正在寻找朋友开的房间")} picture={<Searching />}>
        {t("和朋友在同一个局域网或虚拟局域网里，房间会自动出现。没出现的话，在下面输入房主的地址。")}
      </Empty>
    );
  return (
    <ul ref={list} className="relative flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-1">
      {rooms.map((r) => (
        <li key={r.id} className="box rise flex shrink-0 items-center gap-4 p-3">
          <Avatar name={r.hostName} avatar={r.avatar} size="m" />
          <div className="min-w-0 flex-1">
            <p className="flex items-center gap-2">
              <span className="truncate">{r.name}</span>
              {r.locked && <span className="text-gold" title={t("需要密码")}><Lock /></span>}
            </p>
            <p className="truncate text-dim">
              {t("{host} 开的，{n} 人在里面", { host: r.hostName, n: r.count })}
              {t("，")}
              {say(r.network)} {r.address}
            </p>
          </div>
          <button className="btn-main" disabled={busy} onClick={() => onJoin(r)}>
            {t("加入")}
          </button>
        </li>
      ))}
    </ul>
  );
}

/** 自建服务器：连过的会记住，下次直接点 */
function Servers({ busy, list, onJoin }: { busy: boolean; list: Settings["servers"]; onJoin(address: string, password: string): void }) {
  const [address, setAddress] = useState("");
  const [password, setPassword] = useState("");
  return (
    <>
      {list.length ? (
        <ul className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-1">
          {list.map((s) => (
            <li key={s.address} className="box flex shrink-0 items-center gap-4 p-3">
              <span className="text-gold"><Server /></span>
              <div className="min-w-0 flex-1">
                <p className="truncate">{s.name}</p>
                <p className="truncate text-dim">{s.address}</p>
              </div>
              <button
                className="p-2 text-dim hover:bg-text hover:text-ground"
                aria-label={t("忘记 {name}", { name: s.name })}
                title={t("从列表里去掉")}
                onClick={() => settings.set({ servers: list.filter((x) => x !== s) })}
              >
                <Close />
              </button>
              <button className="btn-main" disabled={busy} onClick={() => onJoin(s.address, s.password)}>
                {t("进入")}
              </button>
            </li>
          ))}
        </ul>
      ) : (
        <Empty title={t("还没有连过服务器")} picture={<span className="text-dim"><Server big /></span>}>
          {t("在云服务器或一直开着的电脑上运行 PixelTalkie 服务端，大家都连到它，就不用装组网软件。")}
        </Empty>
      )}
      <form
        className="box m-1 flex shrink-0 flex-col gap-3 p-4"
        onSubmit={(e) => {
          e.preventDefault();
          onJoin(address, password);
        }}
      >
        <Line label={t("地址")}>
          <input id="server-address" className="field" value={address} placeholder={t("203.0.113.5 或域名")} onChange={(e) => setAddress(e.target.value)} />
        </Line>
        <div className="flex gap-4">
          <Line label={t("密码")} grow>
            <input id="server-password" className="field" type="password" autoComplete="off" value={password} placeholder={t("服务端窗口里有")} onChange={(e) => setPassword(e.target.value)} />
          </Line>
          <button className="btn" disabled={busy || !address.trim() || !password}>
            {t("连接")}
          </button>
        </div>
      </form>
    </>
  );
}

function Empty({ title, picture, children }: { title: string; picture: ReactNode; children: ReactNode }) {
  return (
    <div className="grid min-h-0 flex-1 place-content-center justify-items-center gap-2 text-center">
      {picture}
      <p className="mt-5">{title}</p>
      <p className="max-w-md text-dim">{children}</p>
    </div>
  );
}

function Line({ label, grow, children }: { label: string; grow?: boolean; children: ReactNode }) {
  return (
    <label className={`flex items-center gap-3 ${grow ? "min-w-0 flex-1" : ""}`}>
      <span className="w-[3.2em] shrink-0 [html:lang(en)_&]:w-[4.6em]">{label}</span>
      {children}
    </label>
  );
}

/** 一座发信号的小塔。每秒只换两三格画面，不在前台时停下 */
function Searching() {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    let n = 0;
    const timer = setInterval(() => {
      if (document.documentElement.dataset.active === "true") ref.current!.dataset.frame = String((n = (n + 1) % 4));
    }, 380);
    return () => clearInterval(timer);
  }, []);
  return (
    <div ref={ref} className="signal" data-frame="1" aria-hidden>
      <i />
      <i />
      <i />
      <svg className="mx-3 w-[calc(var(--px)*24)]" viewBox="0 0 12 14" shapeRendering="crispEdges">
        <path fill="var(--color-accent)" d="M5 0h2v2H5z" />
        <path fill="var(--color-text)" d="M5 3h2v2H5zM4 5h1v3H4zM7 5h1v3H7zM5 7h2v1H5zM3 8h1v3H3zM8 8h1v3H8zM4 10h4v1H4zM2 11h1v2H2zM9 11h1v2H9zM1 13h10v1H1z" />
      </svg>
      <i />
      <i />
      <i />
    </div>
  );
}

function PasswordDialog({ label, error, onClose, onSubmit }: { label: string; error?: string; onClose(): void; onSubmit(pw: string): void }) {
  const [value, setValue] = useState("");
  return (
    <Dialog title={t("输入密码")} onClose={onClose}>
      <form
        className="flex flex-col gap-4 p-5"
        onSubmit={(e) => {
          e.preventDefault();
          if (value) onSubmit(value);
        }}
      >
        <label>
          <span className="mb-3 block">{label}</span>
          <input id="room-password" className="field" type="password" data-first autoComplete="off" value={value} aria-invalid={!!error} aria-describedby={error && "password-error"} onChange={(e) => setValue(e.target.value)} />
        </label>
        {error && (
          <p id="password-error" role="alert" className="text-red">
            {say(error)}
          </p>
        )}
        <button className="btn-main" disabled={!value}>
          {t("加入")}
        </button>
      </form>
    </Dialog>
  );
}
