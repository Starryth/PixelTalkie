import { memo } from "react";
import type { Face } from "./faces";

const box = (x: number, y: number, w: number, h: number) => `M${x} ${y}h${w}v${h}h-${w}z`;

export const Sprite = memo(function Sprite({ face, off }: { face: Face; off?: boolean }) {
  const [x, y] = face.mouth;
  return (
    <svg viewBox="0 0 14 14" shapeRendering="crispEdges" aria-hidden>
      {face.layers.map(([color, d], i) => (
        <path key={i} fill={color} d={d} />
      ))}
      {off && (
        // 静音的人戴口罩
        <>
          <path fill="#eef3e6" d={box(x - 2, y - 1, 6, 3) + box(x - 3, y - 1, 1, 1) + box(x + 4, y - 1, 1, 1)} />
          <path fill="#b4c2ae" d={box(x - 1, y, 4, 1)} />
        </>
      )}
    </svg>
  );
});
