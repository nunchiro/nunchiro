// Lazy overlay chunks and idle prefetch, kept out of App.tsx so the shell stays composition-only.
import { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState, type ComponentProps } from 'react';
import { type BrowserNotice, type CoreClient, type PairRequest } from '../api';
import { prefetchMarkdown } from '../chat/Rows';
import type { Early } from '../Palette';
import { PLAIN } from '../plainText';
import { usePaletteDismiss } from './paletteDismiss';

export const loadSettingsView = () => import('../SettingsView').then((m) => ({ default: m.SettingsView }));
export const SettingsView = lazy(loadSettingsView);
// An IME composition in the palette's waiting field, and its end.
let composing: Promise<void> | undefined;
let composed = () => {};
// Palette Settings search needs every feature page's registered fields (features/index.ts, loaded by SettingsView). The
// palette takes the waiting field's place only between compositions: a swap while a syllable is composing breaks it.
const Palette = lazy(() => Promise.all([import('../Palette'), loadSettingsView()]).then(async ([m]) => (await composing, { default: m.Palette })));
export const QuickOpen = lazy(() => import('../files/QuickOpen').then((m) => ({ default: m.QuickOpen })));
export const BotsView = lazy(() => import('../bots/BotsView').then((m) => ({ default: m.BotsView })));
const PairSheet = lazy(() => import('../pairing/PairSheet').then((m) => ({ default: m.PairSheet })));
export const Search = lazy(() => import('../search/Search').then((m) => ({ default: m.Search })));

/** Holds the focus and the typed text while the palette's chunk loads (a few hundred ms on the first open). With an empty
 *  fallback those keys went to whatever had the focus, a terminal or a composer included. A real field, so IME input works. */
function PaletteWait({ early, label, onClose }: { early: Early; label: string; onClose: () => void }) {
  const box = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    early.from ??= document.activeElement;
    box.current?.focus();
  }, [early]);
  useEffect(() => () => composed(), []); // a field closed while composing may get no compositionend
  usePaletteDismiss(box, () => {
    (early.from as HTMLElement | null)?.focus();
    onClose();
  });
  return (
    <input
      {...PLAIN}
      ref={box}
      className="sr"
      aria-label={label}
      onChange={(e) => void (early.q = e.target.value)}
      onCompositionStart={() => (composing = new Promise((r) => (composed = r)))}
      onCompositionEnd={() => composed()}
    />
  );
}

export function PaletteHost(props: Omit<ComponentProps<typeof Palette>, 'early'>) {
  const [early] = useState<Early>(() => ({ q: '', from: null }));
  return (
    <Suspense fallback={<PaletteWait early={early} label={props.t('palette.search')} onClose={props.onClose} />}>
      <Palette {...props} t={props.t} early={early} />
    </Suspense>
  );
}

function scheduleIdle(fn: () => void) {
  const ric = (window as Window & { requestIdleCallback?: (cb: () => void, opts?: { timeout: number }) => number }).requestIdleCallback;
  if (typeof ric === 'function') ric(fn, { timeout: 1500 });
  else window.setTimeout(fn, 0);
}

/** Prefetches Markdown/KaTeX and SettingsView once the browser is idle after startup_drawn. */
export function scheduleIdlePrefetch() {
  scheduleIdle(() => {
    prefetchMarkdown();
    void loadSettingsView().catch(() => {});
  });
}

/** Preloads SettingsView in feature-fixture builds so feature-registry tests see every registered page immediately. */
export function useFixtureSettingsPrefetch() {
  useEffect(() => {
    if (import.meta.env.VITE_FEATURE_FIXTURES) void loadSettingsView().catch(() => {});
  }, []);
}

/** Keeps core.onBrowser wired from frame 0 while deferring PairSheet + pairing.css until a pairing request or fresh notice arrives. */
export function PairSheetHost({ core }: { core: CoreClient }) {
  const [pending, setPending] = useState<PairRequest[]>([]);
  const [notices, setNotices] = useState<BrowserNotice[]>([]);
  const [seen, setSeen] = useState<number | null>(null);
  const [mounted, setMounted] = useState(false);
  useEffect(() => {
    core.onBrowser = (p, n) => {
      setPending(p);
      setNotices(n);
      // The first event after connecting: what it already lists is history, not news.
      setSeen((s) => s ?? (n.at(-1)?.seq ?? 0));
    };
    return () => {
      core.onBrowser = () => {};
    };
  }, [core]);
  const hasFresh = seen !== null && notices.some((n) => n.seq > seen);
  const active = mounted || pending.length > 0 || hasFresh;
  useEffect(() => {
    if (active && !mounted) setMounted(true);
  }, [active, mounted]);
  if (!active) return null;
  return (
    <Suspense fallback={null}>
      <PairSheet core={core} pending={pending} notices={notices} seen={seen} onSeen={setSeen} />
    </Suspense>
  );
}
