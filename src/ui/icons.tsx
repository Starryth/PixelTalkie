// 图标来自 Pixelarticons（MIT，见 THIRD_PARTY_NOTICES.md），都画在 12×12 的大格子上
const icon = (d: string, off?: string) =>
  function Icon({ off: isOff = false, big = false }: { off?: boolean; big?: boolean }) {
    return (
      <svg className="icon" data-big={big || undefined} viewBox="0 0 24 24" fill="currentColor" shapeRendering="crispEdges" aria-hidden>
        <path d={isOff && off ? off : d} />
      </svg>
    );
  };
const SLASH = "M2 2h2v2H2zM4 4h2v2H4zM6 6h2v2H6zM8 8h2v2H8zM10 10h2v2h-2zM12 12h2v2h-2zM14 14h2v2h-2zM16 16h2v2h-2zM18 18h2v2h-2zM20 20h2v2h-2z";

export const Mic = icon(
  "M8 2h8v2H8zm0 2h2v10H8zm0 10h8v2H8zm6-10h2v10h-2zM4 10h2v8H4zm2 8h12v2H6zm12-8h2v8h-2zm-7 10h2v2h-2z",
  "M8 2h8v2H8zm0 6h2v8H8zm2 6h4v2h-4zm4-10h2v6h-2zM4 10h2v8H4zm2 8h12v2H6zm12-8h2v4h-2zm-7 10h2v2h-2z" + SLASH,
);
export const Headphones = icon(
  "M14 13h7v2h-7zm2 6h3v2h-3zM14 13h2v8h-2zm5-6h2v12h-2zM3 13h7v2H3zm2 6h3v2H5zM3 7h2v12H3zm5 6h2v8H8zM7 3h10v2H7zM5 5h2v2H5zm12 0h2v2h-2z",
  "M3 7h2v12H3zm2 12h3v2H5zm3-6h2v8H8zM3 13h5v2H3zM9 3h8v2H9zm8 2h2v2h-2zm2 2h2v9h-2z" + SLASH,
);
export const Screen = icon("M2 2h20v2H2zm0 14h20v2H2zM2 4h2v12H2zm18 0h2v12h-2zm-9 14h2v2h-2zm-3 2h8v2H8z", "M8 2h14v2H8zM2 6h2v12H2zm0 10h12v2H2zM20 4h2v12h-2zm-9 14h2v2h-2zm-3 2h8v2H8z" + SLASH);
export const Chat = icon("M22 2H2v2h20zm0 14H6v2h16zm0-12h-2v12h2zM4 4H2v18h2zm2 14H4v2h2zm0-6h4v2H6zm0-4h8v2H6z");
export const Sliders = icon("M17 18h5v2h-5v2h-2v-6h2v2Zm-4 2H2v-2h11v2Zm-4-5H7v-2H2v-2h5V9h2v6Zm13-2H11v-2h11v2Zm-7-9h7v2h-7v2h-2V2h2v2Zm-4 2H2V4h9v2Z");
export const Leave = icon("M8 11h12v2H8zm8-2h2v2h-2zM14 7h2v10h-2zm2 6h2v2h-2zM4 2h16v2H4zm0 18h16v2H4zM4 4h2v16H4zm14 0h2v3h-2zm0 13h2v3h-2z");
export const Lock = icon("M3 8h18v2H3zm0 12h18v2H3zm0-10h2v10H3zm16 0h2v10h-2zM7 4h2v4H7zm0-2h10v2H7zm8 2h2v4h-2z");
export const Expand = icon("M2 2h8v2H2zM2 4h2v6H2zM14 2h8v2h-8zM20 4h2v6h-2zM2 20h8v2H2zM2 14h2v6H2zM14 20h8v2h-8zM20 14h2v6h-2z");
export const Image = icon(
  "M2 2h20v2H2zm0 18h20v2H2zM2 4h2v16H2zm18 0h2v16h-2zm-4 8h2v2h-2zm-2 2h2v2h-2zm4 0h2v2h-2zm-8 0h2v2h-2zm2 2h2v2h-2zm2 2h2v2h-2zM8 16h2v2H8zm-2 2h2v2H6zM8 6h2v2H8zM6 8h2v2H6zm2 2h2v2H8zm2-2h2v2h-2z",
);
export const Close = icon("M7 19H5V17H7V19ZM19 19H17V17H19V19ZM9 15V17H7V15H9ZM17 17H15V15H17V17ZM11 15H9V13H11V15ZM15 15H13V13H15V15ZM13 13H11V11H13V13ZM11 11H9V9H11V11ZM15 11H13V9H15V11ZM9 9H7V7H9V9ZM17 9H15V7H17V9ZM7 7H5V5H7V7ZM19 7H17V5H19V7Z");
export const Copy = icon("M6 6h16v2H6zM2 2h16v2H2zm4 6h2v12H6zM2 4h2v12H2zm4 16h16v2H6zM20 8h2v12h-2zm-4-4h2v2h-2zM2 16h4v2H2z");
export const Up = icon("M11 20h2V4h-2zm2-12h2V6h-2zm2 2h2V8h-2zm2 2h2v-2h-2zm-6-4H9V6h2zM15 10H7V8h8zm2 2H5v-2h12z");
/** 自己画的：两台叠着的机器，各有一盏灯 */
export const Server = icon("M2 3h20v2H2zM2 5h4v2H2zM8 5h14v2H8zM2 7h20v2H2zM2 11h20v2H2zM2 13h4v2H2zM8 13h14v2H8zM2 15h20v2H2zM4 19h4v2H4zM16 19h4v2h-4z");
/** 自己画的：铅笔 */
export const Pencil = icon("M16 2h4v2h-4zM20 4h2v4h-2zM14 4h2v2h-2zM12 6h2v2h-2zM10 8h2v2h-2zM8 10h2v2H8zM6 12h2v2H6zM4 14h2v2H4zM2 16h2v6H2zM4 20h4v2H4zM8 18h2v2H8zM10 16h2v2h-2zM12 14h2v2h-2zM14 12h2v2h-2zM16 10h2v2h-2zM18 8h2v2h-2zM16 6h2v2h-2z");
export const Minus = icon("M4 11h16v2H4z");
export const Square = icon("M4 4h16v2H4zM4 18h16v2H4zM4 6h2v12H4zM18 6h2v12h-2z");
