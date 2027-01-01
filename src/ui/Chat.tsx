import { useEffect, useLayoutEffect, useRef, useState, type ClipboardEvent, type DragEvent } from "react";
import { lang, t } from "../lib/lang";
import { errorText, native } from "../lib/native";
import { faceIn, markRead, notify, sendChat, view, type ChatItem } from "../lib/session";
import { settings } from "../lib/settings";
import { useStore } from "../lib/store";
import { Avatar, Dialog } from "./controls";
import { Chat as Bubble, Close, Image, Up } from "./icons";

const MAX_SIDE = 1600;
/** 同一个人几分钟内连着发的消息不重复显示名字 */
const GROUP_GAP = 3 * 60_000;
/** 聊天记录太大时，房主会丢掉旧图片，在原来的位置留下这几个字 */
const DROPPED = /\[较早的图片\]$/;

export function Chat() {
  const { chat, selfId, selfName, faces } = useStore(view);
  const list = useRef<HTMLOListElement>(null);
  const pinned = useRef(true);
  const picker = useRef<HTMLInputElement>(null);
  const [text, setText] = useState("");
  const [zoomed, setZoomed] = useState<string | null>(null);

  const { chatOpen, avatar } = useStore(settings);
  const opened = useRef(Date.now());

  useEffect(() => {
    if (!chatOpen) return;
    markRead();
    window.addEventListener("focus", markRead);
    return () => window.removeEventListener("focus", markRead);
  }, [chatOpen]);
  // 正在往上翻旧消息时不要跳到底部
  const stick = () => pinned.current && list.current?.scrollTo(0, list.current.scrollHeight);
  useLayoutEffect(() => void stick(), [chat]);
  // 字打多了输入框会变高，消息区就矮了一截，最后一条不能被挡住
  useEffect(() => {
    const watch = new ResizeObserver(stick);
    watch.observe(list.current!);
    return () => watch.disconnect();
  }, []);

  const send = () => {
    if (!text.trim()) return;
    pinned.current = true;
    sendChat(text);
    setText("");
  };
  const sendImages = async (files: Iterable<File>) => {
    for (const f of files) {
      if (!f.type.startsWith("image/")) continue;
      pinned.current = true;
      await shrink(f).then(
        (url) => sendChat("", url),
        () => notify("这张图片打不开", true),
      );
    }
  };
  const paste = (e: ClipboardEvent) => {
    const files = [...e.clipboardData.files];
    if (!files.length) return;
    e.preventDefault();
    void sendImages(files);
  };
  const drop = (e: DragEvent) => {
    e.preventDefault();
    void sendImages([...e.dataTransfer.files]);
  };

  return (
    <section aria-label={t("聊天")} className="flex h-full min-h-0 flex-col" onDrop={drop} onDragOver={(e) => e.preventDefault()}>
      <header className="flex shrink-0 items-center justify-between bg-text py-1 pr-1 pl-4 text-ground">
        <h2>{t("聊天")}</h2>
        <button className="btn-icon hover:!bg-ground hover:!text-text" aria-label={t("收起聊天")} title={t("收起聊天")} onClick={() => settings.set({ chatOpen: false })}>
          <Close />
        </button>
      </header>
      <ol
        ref={list}
        className="relative min-h-0 flex-1 overflow-x-hidden overflow-y-auto px-3 pb-3 select-text"
        onScroll={(e) => {
          const t = e.currentTarget;
          pinned.current = t.scrollHeight - t.scrollTop - t.clientHeight < 40;
        }}
      >
        {chat.length === 0 && (
          <li className="absolute inset-0 grid place-content-center justify-items-center gap-2 px-8 text-center text-dim">
            <Bubble big />
            {t("发点文字，或者直接粘贴截图。后来的人也能看到之前的消息。")}
          </li>
        )}
        {chat.map((c, i) => (
          <Message key={c.mid} item={c} avatar={c.from === selfId || c.name === selfName ? avatar : faceIn(faces, c.name)} mine={c.from === selfId} fresh={c.at >= opened.current - 1000} grouped={i > 0 && chat[i - 1].from === c.from && c.at - chat[i - 1].at < GROUP_GAP} onZoom={setZoomed} onGrow={stick} />
        ))}
      </ol>
      <form
        className="flex shrink-0 items-end gap-1 border-t-(length:--px) border-text p-2"
        onSubmit={(e) => {
          e.preventDefault();
          send();
        }}
      >
        <textarea
          id="chat-input"
          aria-label={t("输入消息")}
          className="block max-h-32 min-h-9 min-w-0 flex-1 resize-none bg-transparent px-2 py-1.5 field-sizing-content select-text placeholder:text-dim focus:outline-none"
          rows={1}
          maxLength={4000}
          value={text}
          placeholder={t("说点什么")}
          onPaste={paste}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={(e) => {
            // 输入法选字时的回车不能当作发送
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              send();
            }
          }}
        />
        <button type="button" className="btn-icon" aria-label={t("发送图片")} title={t("发送图片，也可以直接粘贴")} onClick={() => picker.current?.click()}>
          <Image />
        </button>
        <button aria-label={t("发送")} title={t("发送")} disabled={!text.trim()} className={`btn-icon ${text.trim() ? "bg-accent text-ink" : ""}`}>
          <Up />
        </button>
        <input
          ref={picker}
          type="file"
          accept="image/*"
          multiple
          hidden
          onChange={(e) => {
            void sendImages([...(e.target.files ?? [])]);
            e.target.value = "";
          }}
        />
      </form>
      {zoomed && (
        <Dialog title={t("图片")} wide onClose={() => setZoomed(null)}>
          <div className="min-h-0 overflow-auto p-5">
            <img src={zoomed} alt="" className="mx-auto max-w-full" />
          </div>
        </Dialog>
      )}
    </section>
  );
}

type MessageProps = { item: ChatItem; avatar?: string; mine: boolean; fresh: boolean; grouped: boolean; onZoom(url: string): void; /** 图片要加载完才知道多高 */ onGrow(): void };
function Message({ item: c, avatar, mine, fresh, grouped, onZoom, onGrow }: MessageProps) {
  const time = new Date(c.at).toLocaleTimeString(lang() === "zh" ? "zh-CN" : "en-GB", { hour: "2-digit", minute: "2-digit" });
  return (
    <li className={`flex flex-col ${mine ? "items-end pl-6" : "items-start pr-6"} ${grouped ? "mt-2" : "mt-4"} ${fresh ? "rise" : ""} ${c.pending ? "opacity-55" : ""}`} title={c.pending ? t("等待发送") : undefined}>
      {!grouped && (
        <div className={`mb-2 flex max-w-full items-center gap-2 text-dim ${mine ? "flex-row-reverse" : ""}`}>
          <Avatar name={c.name} avatar={avatar} size="s" />
          {!mine && <span className="truncate text-text">{c.name}</span>}
          <time>{time}</time>
        </div>
      )}
      {c.text && <p className={`mx-1 max-w-[calc(100%-8px)] px-3 py-1.5 break-words whitespace-pre-wrap ${mine ? "bg-accent text-ink" : "bg-well"}`}>{linkify(c.text.replace(DROPPED, t("[较早的图片]")))}</p>}
      {c.image && (
        <button className="mx-1 block max-w-[calc(100%-8px)]" aria-label={t("放大图片")} onClick={() => onZoom(c.image!)}>
          <img src={c.image} alt={t("{name}发的图片", { name: c.name })} className="max-h-56 max-w-full object-contain" onLoad={onGrow} />
        </button>
      )}
    </li>
  );
}

function linkify(text: string) {
  return text.split(/(https?:\/\/[^\s<>"'，。；！？、）】》]+)/g).map((part, i) =>
    i % 2 ? (
      <a
        key={i}
        href={part}
        className="[overflow-wrap:anywhere] underline underline-offset-2"
        onClick={(e) => {
          e.preventDefault();
          native.openLink(part).catch((e) => notify(errorText(e), true));
        }}
      >
        {part}
      </a>
    ) : (
      part
    ),
  );
}

/** 缩到合适的大小再发，免得大截图堵住网络。 */
async function shrink(file: File): Promise<string> {
  const bitmap = await createImageBitmap(file);
  const scale = Math.min(1, MAX_SIDE / Math.max(bitmap.width, bitmap.height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(bitmap.width * scale);
  canvas.height = Math.round(bitmap.height * scale);
  canvas.getContext("2d")!.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  bitmap.close();
  for (const quality of [0.85, 0.7, 0.5]) {
    const url = canvas.toDataURL("image/webp", quality);
    if (url.length < 1_400_000) return url;
  }
  throw new Error("too large");
}
