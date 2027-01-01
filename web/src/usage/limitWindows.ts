// What the Limits table and its answer line may say about one limit: its own time, its pace, and whether it is recent.
import type { AccountUsage, AgyLimitGroup, UsageLimit } from '../api';
import { agyBucketLive, passed } from '../chrome/usageWindows';

/** The answer line leaves an older number out: the limit of the status bar (chrome/UsageBlock.tsx). */
export const RECENT_MS = 10 * 60_000;
/** Two Macs, and the core's whole seconds, do not agree better than this. A time further ahead is no known time. */
const CLOCK_MS = 60_000;
const H5 = 5 * 3600;
const WEEK = 7 * 86_400;

export type LimitWindow = {
  id: string;
  kind: 'h5' | 'week' | 'extra';
  /** The model of an extra limit. */
  name?: string;
  limit: { left_pct: number; resets_at?: number };
  /** The length of the window, in seconds. */
  span: number;
  /** When the agent recorded this number (ms); null when nothing says it. */
  at: number | null;
  off?: boolean;
};
export type LimitRead = { session?: UsageLimit; weekly?: UsageLimit; at: number };

const ms = (seconds?: number) => (seconds && seconds > 0 ? seconds * 1000 : null);

/** The limits of an account that are still ahead. `read`: a direct answer of codex, which wins unless a record is newer. */
export function accountLimits(row: AccountUsage, now: number, read?: LimitRead): LimitWindow[] {
  // `limits_at` is the time of the last report, and that report can be about another limit: only a limit's own time counts.
  const pick = (own: UsageLimit | undefined, at: number | null, asked?: UsageLimit) => (read && asked && !(own && at && at > read.at) ? { limit: asked, at: read.at } : own && { limit: own, at });
  const session = pick(row.session, ms(row.session_at), read?.session);
  const weekly = pick(row.weekly, ms(row.weekly_at), read?.weekly);
  const all: LimitWindow[] = [
    ...(session ? [{ id: 'h5', kind: 'h5' as const, span: H5, ...session }] : []),
    ...(weekly ? [{ id: 'week', kind: 'week' as const, span: WEEK, ...weekly }] : []),
    // The core keeps an extra limit from an earlier day and does not say when it was recorded.
    ...(row.extra_limits ?? []).map((e) => ({ id: e.key, kind: 'extra' as const, name: extraName(e.key), span: e.window_mins ? e.window_mins * 60 : WEEK, limit: e.limit, at: null })),
  ];
  return all.filter((w) => !passed(w.limit.resets_at, now / 1000));
}

const extraName = (key: string) =>
  key
    .replace(/^(seven_day|five_hour)[_-]?/, '')
    .split(/[_-]+/)
    .filter(Boolean)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(' ');

/** The limits of one Antigravity group. All its numbers come from one run of `agy`; a failed run leaves the old time. */
export const agyWindows = (g: AgyLimitGroup, updated: number, now: number): LimitWindow[] =>
  g.buckets
    .filter((b) => agyBucketLive(b, updated, now / 1000))
    .map((b) => ({ id: b.id, kind: b.window === '5h' ? ('h5' as const) : ('week' as const), span: b.window === '5h' ? H5 : WEEK, limit: b, at: ms(updated), off: b.disabled }))
    .sort((a, b) => (a.kind === b.kind ? 0 : a.kind === 'h5' ? -1 : 1));

export const recent = (w: LimitWindow, now: number) => w.at !== null && w.at <= now + CLOCK_MS && now - w.at <= RECENT_MS;

export type Judged = { used: number; pace: number | null; state: 'full' | 'out' | 'ahead' | 'ok' | 'plain'; when?: number };
/** The used share against the share of the window that has passed. `when`: the run-out time at this pace. */
export function judge({ limit, span }: LimitWindow, now: number): Judged {
  const exact = Math.max(0, Math.min(100, 100 - limit.left_pct));
  const used = Math.round(exact);
  const pace = limit.resets_at && limit.resets_at > 0 ? Math.round(Math.min(100, Math.max(0, 100 * (1 - (limit.resets_at - now / 1000) / span)))) : null;
  if (exact >= 100) return { used, pace, state: 'full' };
  if (pace === null) return { used, pace, state: 'plain' };
  if (exact > pace && pace >= 5) return { used, pace, state: 'out', when: now + ((100 - exact) / exact) * (pace / 100) * span * 1000 };
  return { used, pace, state: exact > pace + 4 ? 'ahead' : 'ok' };
}
