// Quick Look's size: kept as ratios of the window, so the same preference fits a laptop screen and an ultrawide one.
// The pixels are worked out from the current window each time, clamped to 480x360 and 92% of the window.
export const MIN_W = 480;
export const MIN_H = 360;
export const MAX_RATIO = 0.92;
export const PRESETS = { default: { w: 0.56, h: 0.68 }, large: { w: 0.82, h: 0.84 } } as const;
export type Preset = keyof typeof PRESETS;

export interface QlPref {
  /** Width and height as a share of the window width and height. */
  w: number;
  h: number;
  /** Locked: the edges and corners no longer resize the window. */
  locked: boolean;
}
export const DEFAULT_PREF: QlPref = { ...PRESETS.default, locked: false };

const KEY = 'nunchiro.quicklook.size';

/** One side in pixels: the share of the window, at least `min`, at most 92% of the window (the cap wins on a small window). */
export const clampPx = (ratio: number, view: number, min: number) => Math.round(Math.min(view * MAX_RATIO, Math.max(min, ratio * view)));
export const sizePx = (p: Pick<QlPref, 'w' | 'h'>, vw: number, vh: number) => ({ w: clampPx(p.w, vw, MIN_W), h: clampPx(p.h, vh, MIN_H) });
/** A side in pixels back to its share of the window. */
export const ratioOf = (px: number, view: number) => Math.min(MAX_RATIO, Math.max(0.01, view > 0 ? px / view : 0));

export function parsePref(raw: unknown): QlPref {
  const o = (raw && typeof raw === 'object' ? raw : {}) as Record<string, unknown>;
  const ok = (n: unknown): n is number => typeof n === 'number' && Number.isFinite(n) && n > 0;
  return {
    w: ok(o.w) ? Math.min(MAX_RATIO, o.w) : DEFAULT_PREF.w,
    h: ok(o.h) ? Math.min(MAX_RATIO, o.h) : DEFAULT_PREF.h,
    locked: o.locked === true,
  };
}
export function readPref(): QlPref {
  try {
    return parsePref(JSON.parse(localStorage.getItem(KEY) ?? 'null'));
  } catch {
    return DEFAULT_PREF;
  }
}
export function writePref(p: QlPref) {
  try {
    localStorage.setItem(KEY, JSON.stringify(p));
  } catch {
    // Storage blocked: the size lasts until the window closes.
  }
}

/** The preset whose shape the preference has, if any. */
export const presetOf = (p: QlPref): Preset | null =>
  (Object.keys(PRESETS) as Preset[]).find((k) => Math.abs(PRESETS[k].w - p.w) < 0.005 && Math.abs(PRESETS[k].h - p.h) < 0.005) ?? null;

export type Edge = 'n' | 's' | 'e' | 'w' | 'ne' | 'nw' | 'se' | 'sw';
export const EDGES: Edge[] = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'];
/** Which way a drag on this edge grows each side: +1 to the east/south, -1 to the west/north. */
export const grow = (edge: Edge) => ({ x: edge.includes('e') ? 1 : edge.includes('w') ? -1 : 0, y: edge.includes('s') ? 1 : edge.includes('n') ? -1 : 0 });
