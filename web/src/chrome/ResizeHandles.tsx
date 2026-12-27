// Resizing a window by hand: eight handles (4 edges, 4 corners) and their movement, one for every window of the app. The
// window stays centred, so a drag moves both sides: twice the pointer's move keeps the dragged side under the pointer.
// How a size is kept is the window's own: Overlay and ResizeFrame keep pixels, the file preview a share of the window.
import { useRef, useState, type PointerEvent, type ReactNode, type RefObject } from 'react';

export type Size = { w: number; h: number };
const EDGES = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'] as const;
/** Which way a drag on this edge grows each side: +1 to the east/south, -1 to the west/north, 0 not at all. */
const grow = (edge: string): Size => ({ w: edge.includes('e') ? 1 : edge.includes('w') ? -1 : 0, h: edge.includes('s') ? 1 : edge.includes('n') ? -1 : 0 });

type Props = {
  box: RefObject<HTMLElement | null>;
  min: Size;
  /** The largest size, read when a drag starts. */
  room: () => Size;
  /** Each move. A side that the edge does not drag (0 in `by`) comes back as it is shown, without the limits. */
  onSize: (size: Size, by: Size) => void;
  onEnd?: () => void;
  /** A double click on any handle. */
  onReset?: () => void;
  className?: string;
};

/** Render beside the window's scroll area, never in it: the handles would scroll away. */
export function ResizeHandles({ box, min, room, onSize, onEnd, onReset, className = 'ovl-rz' }: Props) {
  const drag = useRef<{ by: Size; id: number; x: number; y: number; from: Size; max: Size } | null>(null);
  const down = (edge: string) => (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault(); // a drag selects no text
    e.currentTarget.setPointerCapture(e.pointerId);
    const r = box.current!.getBoundingClientRect();
    drag.current = { by: grow(edge), id: e.pointerId, x: e.clientX, y: e.clientY, from: { w: r.width, h: r.height }, max: room() };
  };
  const end = () => {
    if (!drag.current) return;
    drag.current = null;
    onEnd?.();
  };
  const move = (e: PointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    // The button came up where nothing saw it, or another pointer moves: the drag is over.
    if ((e.buttons & 1) === 0 || e.pointerId !== d.id) return end();
    // The smallest size wins over a smaller app window, so that window does not overwrite it; CSS caps what is shown.
    const side = (k: 'w' | 'h', moved: number) => Math.round(d.by[k] ? Math.max(min[k], Math.min(d.max[k], d.from[k] + 2 * d.by[k] * moved)) : d.from[k]);
    onSize({ w: side('w', e.clientX - d.x), h: side('h', e.clientY - d.y) }, d.by);
  };
  return EDGES.map((edge) => <div key={edge} className={className} data-edge={edge} aria-hidden="true" onPointerDown={down(edge)} onPointerMove={move} onPointerUp={end} onPointerCancel={end} onLostPointerCapture={end} onDoubleClick={onReset} />);
}

/** A size in pixels, kept under `key`; null is the window's own size. Another `key` reads its own size. */
export function useKeptSize(key: string): [Size | null, (size: Size | null) => void] {
  const read = (): Size | null => {
    try {
      const v = JSON.parse(localStorage.getItem(key) ?? 'null');
      return v && v.w > 0 && v.h > 0 ? { w: v.w, h: v.h } : null;
    } catch {
      return null;
    }
  };
  const [kept, setKept] = useState(() => ({ key, size: read() }));
  if (kept.key !== key) setKept({ key, size: read() });
  const keep = (size: Size | null) => {
    setKept({ key, size });
    try {
      if (size) localStorage.setItem(key, JSON.stringify(size));
      else localStorage.removeItem(key);
    } catch {
      /* storage blocked: the size lasts until the window closes */
    }
  };
  return [kept.size, keep];
}

const MARGIN = 32; // both sides together, as .rzf's max-width and max-height in chrome.css

/** The frame of a centred window: wrap the `role="dialog"` element, which keeps its own size until a drag. */
export function ResizeFrame({ name, min, children }: { name: string; min: Size; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [size, keep] = useKeptSize(`nunchiro.window.size.${name}`);
  return (
    <div ref={box} className="rzf" data-sized={size ? '' : undefined} style={size ? { width: size.w, height: size.h } : undefined}>
      {children}
      <ResizeHandles box={box} min={min} room={() => ({ w: window.innerWidth - MARGIN, h: window.innerHeight - MARGIN })} onSize={(s) => keep(s)} onReset={() => keep(null)} />
    </div>
  );
}
