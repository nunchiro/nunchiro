// Resizing a window by hand: eight handles (4 edges, 4 corners) and their movement, one for every window of the app. The
// window stays centred, so a drag moves both sides: twice the pointer's move keeps the dragged side under the pointer.
// How a size is kept is the window's own: Overlay and ResizeFrame keep pixels, the file preview a share of the window.
import { useEffect, useRef, useState, type ComponentProps, type CSSProperties, type PointerEvent, type ReactNode, type RefObject } from 'react';

export type Size = { w: number; h: number };
const EDGES = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'] as const;
/** Which way a drag on this edge grows each side: +1 to the east/south, -1 to the west/north, 0 not at all. */
const grow = (edge: string): Size => ({ w: edge.includes('e') ? 1 : edge.includes('w') ? -1 : 0, h: edge.includes('s') ? 1 : edge.includes('n') ? -1 : 0 });
/** The sides of a window that opens at a place of its own: they have no handle and never move, so the other side follows
 *  the pointer once, not twice. */
export type Fixed = 'top' | 'top left' | 'top right' | 'right'; // 'right': over the full height, so only its left edge moves

type Props = {
  box: RefObject<HTMLElement | null>;
  min: Size;
  /** The largest size, read when a drag starts. */
  room: () => Size;
  fixed?: Fixed;
  /** Each move, with only the sides that the drag changed: the window keeps what it had for the other one. */
  onSize: (size: Partial<Size>) => void;
  onEnd?: () => void;
  /** A double click on any handle. */
  onReset?: () => void;
  className?: string;
};

/** Render beside the window's scroll area, never in it: the handles would scroll away. */
export function ResizeHandles({ box, min, room, fixed, onSize, onEnd, onReset, className = 'ovl-rz' }: Props) {
  const [top, left, right] = [!!fixed?.startsWith('top'), fixed === 'top left', !!fixed?.endsWith('right')];
  const drag = useRef<{ by: Size; id: number; x: number; y: number; from: Size; max: Size; to: Partial<Size> } | null>(null);
  const down = (edge: string) => (e: PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault(); // a drag selects no text
    e.currentTarget.setPointerCapture(e.pointerId);
    const r = box.current!.getBoundingClientRect();
    drag.current = { by: grow(edge), id: e.pointerId, x: e.clientX, y: e.clientY, from: { w: r.width, h: r.height }, max: room(), to: {} };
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
    const side = (k: 'w' | 'h', moved: number) => {
      if (!d.by[k] || !moved) return d.to[k];
      // A window can open lower than its min: that side stays as it is, and never grows on a drag that makes it smaller.
      const v = Math.max(Math.min(min[k], d.from[k]), Math.min(d.max[k], d.from[k] + ((k === 'w' ? left || right : top) ? 1 : 2) * d.by[k] * moved));
      // A small app window caps what is shown. While the shown size stays the same, a larger kept size stays too.
      return d.to[k] === undefined && Math.abs(Math.min(v, d.max[k]) - d.from[k]) < 1 ? undefined : Math.round(v);
    };
    const [w, h] = [side('w', e.clientX - d.x), side('h', e.clientY - d.y)];
    d.to = { ...(w !== undefined && { w }), ...(h !== undefined && { h }) };
    if (w !== undefined || h !== undefined) onSize(d.to);
  };
  return EDGES.filter((edge) => (fixed !== 'right' || edge === 'w') && !(top && edge.includes('n')) && !(left && edge.includes('w')) && !(right && edge.includes('e'))).map((edge) => <div key={edge} className={className} data-edge={edge} aria-hidden="true" onPointerDown={down(edge)} onPointerMove={move} onPointerUp={end} onPointerCancel={end} onLostPointerCapture={end} onDoubleClick={onReset} />);
}

/** The sides that the user changed, in pixels, kept under `key`; null is the window's own size. Another `key` reads its own;
 *  without a `key` they last until the window closes.
 *  `keep` adds the sides that it gets to the kept ones; null forgets both. */
export function useKeptSize(key: string | null): [Partial<Size> | null, (size: Partial<Size> | null) => void, again: () => void] {
  const read = (): Partial<Size> | null => {
    try {
      const v = JSON.parse((key && localStorage.getItem(key)) ?? 'null');
      return v && (v.w > 0 || v.h > 0) ? { ...(v.w > 0 && { w: v.w }), ...(v.h > 0 && { h: v.h }) } : null;
    } catch {
      return null;
    }
  };
  const [kept, setKept] = useState(() => ({ key, size: read() }));
  if (kept.key !== key) setKept({ key, size: read() });
  const keep = (sides: Partial<Size> | null) => {
    const size = sides && { ...kept.size, ...sides };
    setKept({ key, size });
    if (!key) return;
    try {
      if (size) localStorage.setItem(key, JSON.stringify(size));
      else localStorage.removeItem(key);
    } catch {
      /* storage blocked: the size lasts until the window closes */
    }
  };
  return [kept.size, keep, () => setKept({ key, size: read() })];
}

const MARGIN = 32; // both sides together, as .rzf's max-width and max-height in chrome.css

type FrameProps = {
  /** The name its size is kept under. A question about a permission has none: a small size kept from the last one would hide
   *  what the next one asks about. */
  name?: string;
  min: Size;
  /** A native dialog is in the browser's top layer, so it is the frame itself; its `className` goes to the window in it. */
  dialog?: ComponentProps<'dialog'> & { ref: RefObject<HTMLDialogElement | null> };
  /** The id of a popover: many can wait in the page, so each reads the kept size when it opens. */
  popover?: string;
  /** Its place is in chrome.css (.rzf[data-fixed]); `style` carries what that place is counted from. */
  fixed?: Fixed;
  style?: CSSProperties;
  children: ReactNode;
};

/** The frame of a centred window: wrap the `role="dialog"` element, which keeps its own size until a drag. */
export function ResizeFrame({ name, min, dialog, popover, fixed, style, children }: FrameProps) {
  const own = useRef<HTMLDivElement>(null);
  const box = dialog?.ref ?? own;
  const [size, keep, again] = useKeptSize(name ? `nunchiro.window.size.${name}` : null);
  // A smaller window scrolls: the control with the focus stays in view, and nothing else pushes it away.
  useEffect(() => {
    const el = box.current!;
    const show = () => {
      const x = el.querySelector('[data-sized] > :first-child :focus');
      (x?.closest('label') ?? x)?.scrollIntoView({ block: 'nearest' });
    };
    const watch = new ResizeObserver(show);
    watch.observe(el);
    return () => watch.disconnect();
  }, []);
  const room = () => {
    const r = box.current!.getBoundingClientRect();
    return { w: fixed?.startsWith('top ') ? parseFloat(getComputedStyle(box.current!).maxWidth) : window.innerWidth - MARGIN, h: window.innerHeight - (fixed ? r.top + 8 : MARGIN) }; // as the max sizes in chrome.css
  };
  const Frame = (dialog ? 'dialog' : 'div') as 'div';
  return (
    <Frame {...(dialog as object)} {...(popover && { id: popover, popover: 'auto', onBeforeToggle: again })} ref={box as RefObject<HTMLDivElement | null>} className="rzf" data-fixed={fixed} data-sized={size ? Object.keys(size).join(' ') : undefined} style={{ ...style, ...(size && { width: size.w, height: size.h }) }}>
      {dialog ? <div className={dialog.className}>{children}</div> : children}
      <ResizeHandles box={box} min={min} room={room} fixed={fixed} onSize={keep} onReset={() => keep(null)} />
    </Frame>
  );
}
