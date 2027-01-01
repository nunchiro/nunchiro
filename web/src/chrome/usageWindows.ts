// The limit windows the status bar's usage block and its popover show (chrome/UsageBlock.tsx): which two windows of an
// account take the bar's two rows, and which Antigravity groups collapse to a chip. No React, no requests.
import type { AccountUsage, AgyLimitBucket, AgyLimits, UsageLimit } from '../api';
import type { T } from '../i18n';

/** What the bar colours a window by. */
export type Kind = '5h' | '7d' | 'model' | 'gem';
export type Window = {
  key: string;
  /** The popover's name for it. */
  label: string;
  /** The bar's two or three letters. */
  tag: string;
  kind: Kind;
  used: number;
  /** Epoch seconds; 0 when the source gave none. */
  resets_at: number;
  /** Antigravity turned this window off: it has no number to show. */
  off?: boolean;
};

const minutes = (seconds: number) => Math.max(1, Math.round(seconds / 60));
/** "4h 12m", "5d 6h", "40m": the two largest units of the time left (the popover). */
export function timeLeft(t: T, seconds: number) {
  const m = minutes(seconds);
  const [d, h, min] = [Math.floor(m / 1440), Math.floor((m % 1440) / 60), m % 60];
  const parts = d ? [t('board.watch.ago.d', { n: d }), h && t('board.watch.ago.h', { n: h })] : h ? [t('board.watch.ago.h', { n: h }), min && t('board.watch.ago.m', { n: min })] : [t('board.watch.ago.m', { n: min })];
  return parts.filter(Boolean).join(' ');
}
/** "6d", "4h", "45m": the largest unit only (the bar). */
export function shortLeft(t: T, seconds: number) {
  const m = minutes(seconds);
  if (m >= 1440) return t('board.watch.ago.d', { n: Math.floor(m / 1440) });
  return m >= 60 ? t('board.watch.ago.h', { n: Math.floor(m / 60) }) : t('board.watch.ago.m', { n: m });
}

const usedOf = (left_pct: number) => Math.max(0, Math.min(100, 100 - left_pct));
export const passed = (resets_at: number | undefined, now: number) => !!resets_at && resets_at > 0 && resets_at <= now;

export const most = (ws: Window[]) => ws.reduce<Window | undefined>((a, w) => (!a || w.used > a.used ? w : a), undefined);

const MODELS: [RegExp, string][] = [
  [/fable/i, 'Fbl'],
  [/opus/i, 'Ops'],
  [/sonnet/i, 'Snt'],
];
const rank = (key: string) => {
  const i = MODELS.findIndex(([re]) => re.test(key));
  return i < 0 ? MODELS.length : i;
};

function modelWindow(t: T, key: string, limit: UsageLimit, mins?: number): Window {
  const words = key.replace(/^(seven_day|five_hour)[_-]?/, '').split(/[_-]+/).filter(Boolean);
  const name = words.map((w) => w[0].toUpperCase() + w.slice(1)).join(' ') || key;
  const span = mins ? (mins >= 1440 ? t('board.watch.ago.d', { n: Math.round(mins / 1440) }) : t('board.watch.ago.h', { n: Math.round(mins / 60) })) : '';
  return { key, label: span ? `${name} (${span})` : name, tag: MODELS[rank(key)]?.[1] ?? name.slice(0, 3), kind: 'model', used: usedOf(limit.left_pct), resets_at: limit.resets_at };
}

export type Limits = { session?: Window; weekly?: Window; extras: Window[] };
/** An account's windows still ahead of `now`, so one leaves at the clock's tick after its reset; the model windows are
 *  the most used first, a tie going Fable, Opus, Sonnet. */
export function accountWindows(t: T, row: AccountUsage | undefined, now: number): Limits {
  const one = (kind: '5h' | '7d', label: string, l?: UsageLimit): Window | undefined =>
    l && !passed(l.resets_at, now) ? { key: kind, label, tag: label, kind, used: usedOf(l.left_pct), resets_at: l.resets_at } : undefined;
  const extras = (row?.extra_limits ?? [])
    .filter((e) => !passed(e.limit.resets_at, now))
    .map((e) => modelWindow(t, e.key, e.limit, e.window_mins))
    .sort((a, b) => b.used - a.used || rank(a.key) - rank(b.key));
  return { session: one('5h', t('usageBar.session'), row?.session), weekly: one('7d', t('usageBar.weekly'), row?.weekly), extras };
}
export const allWindows = ({ session, weekly, extras }: Limits) => [session, weekly, ...extras].filter((w): w is Window => !!w);

/** The bar's two rows. Without a model window: 5 h over the week. With one: the week (or a lone 5 h window) over the
 *  most used model window. With three or more and 5 h at 80 % or more: the two most used, so a near-limit 5 h window is
 *  never behind a less used one. */
export function barRows(limits: Limits): Window[] {
  const { session, weekly, extras } = limits;
  const all = allWindows(limits);
  if (session && session.used >= 80 && all.length >= 3) {
    const top = [...all].sort((a, b) => b.used - a.used).slice(0, 2); // a tie keeps 5 h, the first
    return all.filter((w) => top.includes(w));
  }
  if (!extras[0]) return all;
  const base = weekly ?? session;
  return base ? [base, extras[0]] : extras.slice(0, 2);
}

export type AgyGroupView = {
  name: string;
  /** The collapsed chip's and the sub-label's name. */
  short: string;
  /** The matrix column's letter. */
  letter: string;
  gemini: boolean;
  h5?: Window;
  week?: Window;
  /** Used up with no 5 h window to show: one chip instead of two rows. */
  collapsed: boolean;
};

/** A bucket that hasn't started has no reset time. Its number still expires after one full window. Times in seconds. */
export function agyBucketLive(b: AgyLimitBucket, updated: number, now: number) {
  const span = b.window === '5h' ? 5 * 3600 : 7 * 86_400;
  return updated > 0 && now - updated < span && !passed(b.resets_at, now);
}

/** The groups with something to show, Gemini first. */
export function agyGroups(t: T, limits: AgyLimits | null, now: number): AgyGroupView[] {
  if (!limits) return [];
  const out = limits.groups.map((g): AgyGroupView => {
    const gemini = /gemini/i.test(g.name);
    const short = gemini ? 'Gem' : /claude|gpt/i.test(g.name) ? 'C·G' : g.name.trim().slice(0, 3);
    const letter = gemini ? 'G' : short.charAt(0).toUpperCase() || '?';
    const pick = (window: AgyLimitBucket['window']): Window | undefined => {
      const live = g.buckets.filter((b) => b.window === window && agyBucketLive(b, limits.updated_at, now));
      if (!live.length) return undefined;
      const on = live.filter((b) => !b.disabled).sort((a, b) => a.left_pct - b.left_pct)[0];
      const b = on ?? live[0];
      const label = window === '5h' ? t('usageBar.session') : t('usageBar.weekly');
      return { key: `${g.name}:${window}`, label, tag: label, kind: window === '5h' ? '5h' : gemini ? 'gem' : '7d', used: usedOf(b.left_pct), resets_at: b.resets_at ?? 0, off: !on };
    };
    const [h5, week] = [pick('5h'), pick('weekly')];
    const full = (w?: Window) => !!w && !w.off && w.used >= 100;
    const collapsed = ((!h5 || !!h5.off) && full(week)) || (!week && full(h5));
    return { name: g.name, short, letter, gemini, h5, week, collapsed };
  });
  return out.filter((g) => g.h5 || g.week).sort((a, b) => Number(b.gemini) - Number(a.gemini));
}

/** The bar has room for two groups: the most used ones, in their usual order. */
export function barGroups(groups: AgyGroupView[]) {
  const peak = (g: AgyGroupView) => Math.max(-1, ...[g.h5, g.week].map((w) => (w && !w.off ? w.used : -1)));
  const top = [...groups].sort((a, b) => peak(b) - peak(a)).slice(0, 2);
  return groups.filter((g) => top.includes(g));
}
