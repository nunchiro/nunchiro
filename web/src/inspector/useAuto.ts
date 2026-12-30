// OD28-01e: the window side of inspector/auto.ts (the rails call it), the Inspector's own 📌, and the split pane in focus.
import { useEffect, useRef, useSyncExternalStore } from 'react';
import { defineSetting, useFeatureSetting } from '../settings/useFeatureSetting';
import { autoStep, mayYield, yielded, WIDE, type Mem, type View } from './auto';

/** The wide-window switch (off when `off`) and the user's "closed by hand" (`dismissed`), kept per window. */
export type AutoSetting = { off?: true; dismissed?: true };
const cleanAuto = (v: unknown): AutoSetting | undefined => {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return undefined;
  const o = v as Record<string, unknown>;
  return { ...(o.off === true ? { off: true } : {}), ...(o.dismissed === true ? { dismissed: true } : {}) };
};
// Test seam, built in only for the suite (VITE_FEATURE_FIXTURES, as board/views.ts): the specs open a 1440 px window, where
// an Inspector opening by itself would take the right side every other spec expects empty. Their fixtures set this key;
// the Inspector specs clear it.
const suiteOff = (() => {
  try {
    return !!import.meta.env?.VITE_FEATURE_FIXTURES && localStorage.getItem('nunchiro.test.inspector-auto') === 'off';
  } catch {
    return false;
  }
})();
export const INSPECTOR_AUTO = defineSetting<AutoSetting>('inspector.auto', suiteOff ? { off: true } : {}, cleanAuto);
export const useInspectorAuto = () => useFeatureSetting(INSPECTOR_AUTO);
/** The Inspector's own pin: a session id, resolved as a layout `inspector@<session>` pin is (App.tsx `pinned`). */
export const INSPECTOR_PIN = defineSetting<string>('inspector.pin', '', (v) => (typeof v === 'string' && v.length <= 200 ? v : undefined));
export const useInspectorPin = () => useFeatureSetting(INSPECTOR_PIN);

const useWide = () =>
  useSyncExternalStore(
    (f) => (window.addEventListener('resize', f), () => window.removeEventListener('resize', f)),
    () => window.innerWidth >= WIDE,
  );

/** Whether the Inspector on its side bar has the focus, or a text in a field: closing it would end what the person does there. */
const holds = () => {
  const at = document.querySelector('.sbar[data-widget="inspector"]');
  if (!at) return false;
  const typed = [...at.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('textarea, input:not([type="checkbox"], [type="radio"])')];
  return at.contains(document.activeElement) || typed.some((f) => f.value.trim() !== '');
};

/** Runs the rule on every change of what the Inspector's side shows. `open` and `close` act on the Inspector only;
 *  `canYield` answers whether a pane opening by itself may take the side, `yieldNow` says it took it. */
export function useAutoInspector({ shown, ready, open, close }: { shown: string | null; ready: boolean; open: () => void; close: () => void }) {
  const [setting, setSetting] = useInspectorAuto();
  const wide = useWide();
  const mem = useRef<Mem>({ dismissed: !!setting.dismissed });
  const prev = useRef<View | null>(null);
  const acts = useRef({ open, close, setting, setSetting });
  acts.current = { open, close, setting, setSetting };
  const keep = (m: Mem) => {
    const { setting: s, setSetting: set } = acts.current;
    if (m.dismissed !== !!s.dismissed) set({ ...(s.off ? { off: true } : {}), ...(m.dismissed ? { dismissed: true } : {}) });
    mem.current = m;
  };
  useEffect(() => {
    const now: View = { wide, shown, ready };
    const step = autoStep(prev.current, now, !setting.off, mem.current);
    // One that holds stays open after that too: it closes with the next change of the window, not when the text goes.
    const { act, m } = step.act === 'close' && holds() ? autoStep(prev.current, now, false, mem.current) : step;
    prev.current = now;
    keep(m);
    if (act === 'open') acts.current.open();
    else if (act === 'close') acts.current.close();
  }, [wide, shown, ready, setting.off]); // eslint-disable-line react-hooks/exhaustive-deps
  return {
    canYield: () => mayYield(mem.current, shown) && !holds(),
    yieldNow: () => keep(yielded(mem.current)),
  };
}

// The split pane in focus (SPLITS): its session id, or null for the session view itself. split/SplitHost.tsx reports it.
let focused: string | null = null;
const subs = new Set<() => void>();
export function focusSplit(id: string | null) {
  if (focused === id) return;
  focused = id;
  subs.forEach((f) => f());
}
export const useSplitFocus = () => useSyncExternalStore((f) => (subs.add(f), () => void subs.delete(f)), () => focused);

// How many Inspectors are drawn (a sidebar or a zone): a split pane's ⓘ shows only while none is.
let drawn = 0;
const drawnSubs = new Set<() => void>();
export function useInspectorDrawn() {
  useEffect(() => {
    drawn++;
    drawnSubs.forEach((f) => f());
    return () => {
      drawn--;
      drawnSubs.forEach((f) => f());
    };
  }, []);
}
export const useInspectorShown = () => useSyncExternalStore((f) => (drawnSubs.add(f), () => void drawnSubs.delete(f)), () => drawn > 0);
