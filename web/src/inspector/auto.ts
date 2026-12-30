// OD28-01e: the Inspector opens by itself on a wide window (the switch in its own target bar, on by default). Pure: the
// pure specs load this file in Node; inspector/useAuto.ts feeds it what the window shows and does what it says.
//   - At WIDE px and more, with nothing shown on the Inspector's side, it opens.
//   - Under WIDE px it closes, to keep the chat wide, and opens again once the window is wide again.
//   - Closed by hand, or another widget opened on its side: it stays closed (`dismissed`) until the user opens it again.
//   - While it has the focus or a typed text, it neither closes nor gives its side away by itself (useAuto.ts `holds`).
//   - A terminal or browser that opens by itself (pane/auto.ts) may take the side from an Inspector this rule opened; the
//     Inspector comes back when that side is empty again (an agent's waiting screen must never hide behind it).
export const WIDE = 1280;
export const INSPECTOR = 'inspector';

/** What the window shows: `shown` is the occupant of the Inspector's side (a widget, a pane, an over view) or null;
 *  `ready` says an open may happen now (the Inspector is on a bar, a session is in view, Layout is not being edited). */
export type View = { wide: boolean; shown: string | null; ready: boolean };
/** `dismissed` is kept with the window settings; `expect` is the change this rule asked for and has not seen yet;
 *  `ours` says the Inspector shown now was opened by this rule (only such a one yields to a pane that opens by itself). */
export type Mem = { dismissed: boolean; expect?: 'open' | 'close' | 'yield'; ours?: boolean };
export type Act = 'open' | 'close' | null;

const met = (e: Mem['expect'], shown: string | null) => (e === 'open' ? shown === INSPECTOR : e === 'close' ? shown === null : e === 'yield' ? shown !== INSPECTOR : false);

/** One step: `prev` is the view of the last step (null at the first). */
export function autoStep(prev: View | null, now: View, on: boolean, m: Mem): { act: Act; m: Mem } {
  let { dismissed, ours = false } = m;
  let expect = m.expect;
  if (prev && prev.shown !== now.shown) {
    if (met(expect, now.shown)) ours = expect === 'open';
    else if (now.shown === INSPECTOR) (dismissed = false), (ours = false); // opened by hand
    else if (prev.shown === INSPECTOR || now.shown !== null) (dismissed = true), (ours = false); // closed by hand, or another widget
    expect = undefined;
  }
  const keep = { dismissed, ours, ...(expect ? { expect } : {}) };
  if (!on) return { act: null, m: keep };
  const narrowed = !now.wide && (!prev || prev.wide);
  if (narrowed && now.shown === INSPECTOR) return { act: 'close', m: { dismissed, ours: false, expect: 'close' } };
  if (now.wide && now.ready && !dismissed && now.shown === null && expect !== 'open') return { act: 'open', m: { dismissed, ours, expect: 'open' } };
  return { act: null, m: keep };
}

/** A pane opening by itself may take the side only from an Inspector this rule opened; the caller then says `yielded`. */
export const mayYield = (m: Mem, shown: string | null) => shown === INSPECTOR && !!m.ours;
export const yielded = (m: Mem): Mem => ({ dismissed: m.dismissed, ours: false, expect: 'yield' });

/** The session the Inspector shows: its pin (a layout `inspector@<session>` or its own 📌, `pinned`), else the session of
 *  the split pane last focused, else the session in view. A focused split whose session is gone falls back too. */
export function target<S extends { id: string }>(pinned: S | null | undefined, pin: string | undefined, focused: string | null, sessions: S[], current: S | null): S | null {
  if (pin) return pinned ?? null;
  return (focused ? sessions.find((s) => s.id === focused) : undefined) ?? current;
}
