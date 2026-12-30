// Lead structure m5 F3 (mockup docs/design/lead-structure-m5/index.html, F3): the Digest. The core builds the page
// (crates/nunchiro-core/src/digest.rs, `task daily`); the window shows it as a centre tab, keeps where the user last read
// it, and keeps the owner items of a group in the Digest out of the cards (Decisions, the needs-you counts).
import { useEffect, useState } from 'react';
import { busyRetry, type CoreClient } from '../api';
import { defineSetting, useFeatureSetting, writeFeature } from '../settings/useFeatureSetting';
import type { Decision } from '../types';

export const GROUPS = ['merged', 'reviews', 'schedules', 'notes', 'stalls', 'suggestions', 'hands'] as const;
/** Groups that can still switch between Card and Digest in Settings (receipt-kind groups always stay in Digest). */
export const CONFIGURABLE_GROUPS = ['merged', 'reviews', 'suggestions'] as const;
export type Group = (typeof GROUPS)[number];
export type Modes = Partial<Record<Group, 'card' | 'digest'>>;
export type Shows = 'first' | 'morning' | 'off';
export type Line = { at: number; group: Group; text: string; detail?: string; place?: string; task?: string; item?: string; kind?: string; entry?: string; wrong?: boolean };
export type Receipt = {
  id: string;
  at: number;
  group: Group;
  kind: string;
  text: string;
  detail?: string;
  place?: string;
  taint?: 'tool' | 'web' | 'mail';
  undoable?: boolean;
  undo_until?: number;
  undone_at?: number;
  entry?: string;
  task?: string;
  can_tidy?: boolean;
  wrong?: boolean;
};
export type Daily = {
  since: number;
  modes: Modes;
  shows: Shows;
  counts: { merged: number; reviews: number; passed: number; schedules: number; wrong: number };
  lines: Line[];
  cards: number;
  brief?: { from: string; at: number; text: string };
  receipts?: Receipt[];
};

/** Whether an owner item is a Receipt kind that lives in Digest rather than the interactive Decisions card list. */
export const isReceiptOwner = (o: Decision['owner']): boolean =>
  !!o && (o.type === 'loop' || o.type === 'roadmap' || o.type === 'tidy' || o.type === 'stall' || (o.type === 'schedule' && o.change === 'failed'));

/** digest.rs `group_of`: the group of an owner item that may be a line; null is always a card. */
export const groupOf = (o: Decision['owner']): Group | null =>
  !o
    ? null
    : o.type === 'stall'
      ? 'stalls'
      : o.type === 'schedule' && o.change === 'failed'
        ? 'schedules'
        : o.type === 'tidy' || o.type === 'loop' || o.type === 'roadmap'
          ? 'notes'
          : o.type === 'bot'
            ? 'suggestions'
            : null;
export const inDigest = (d: Decision, modes: Modes) => {
  if (isReceiptOwner(d.owner)) return true;
  const g = groupOf(d.owner);
  return !!g && modes[g] !== 'card';
};

// The last page the core sent: its modes filter the owner list (useCoreLink), its lines mark tasks that went wrong.
let last: Daily | null = null;
const subs = new Set<() => void>();
export const lastDaily = () => last;
export const onDaily = (f: () => void) => (subs.add(f), () => void subs.delete(f));
const publish = (d: Daily) => ((last = d), subs.forEach((f) => f()));

// When the user last read the page (ms): "Since you left" starts there. Per window, a convenience only.
const READ = 'nunchiro.digest.read';
export const readAt = () => {
  try {
    return Number(localStorage.getItem(READ)) || 0;
  } catch {
    return 0;
  }
};
export const markRead = (at = Date.now()) => {
  try {
    localStorage.setItem(READ, String(at));
  } catch {
    /* no storage: the page starts at the day's start */
  }
  subs.forEach((f) => f());
};
/** How many lines and receipts are newer than the last read (the sidebar row's "N new"). */
export const freshOf = (d: Daily, read = readAt()) => d.lines.filter((l) => d.modes[l.group] !== 'card' && l.at > read).length + (d.receipts?.filter((r) => r.at > read).length ?? 0);
const dayStart = () => new Date(new Date().setHours(0, 0, 0, 0)).getTime();

const taskOp = (core: CoreClient, operation: string, text: string) => core.request({ op: 'task', operation, text });

/** The schedules whose failed last run still waits for the user (crates/nunchiro-core/src/ledger.rs `FailedRun`). */
export const failedRunIds = async (core: CoreClient): Promise<string[]> => (((await taskOp(core, 'digest', '0')) as { failed_runs?: { schedule: string }[] }).failed_runs ?? []).map((f) => f.schedule);

/** The page since `since` (0: since the last read, else the day's start), refreshed every minute. */
export async function fetchDaily(core: CoreClient, since?: number): Promise<Daily> {
  const text = String(since ?? (readAt() || dayStart()));
  const r = (await busyRetry(() => taskOp(core, 'daily', text))) as { digest?: Daily };
  if (!r?.digest?.modes) throw new Error('no digest in the reply');
  publish(r.digest);
  return r.digest;
}
export function useDaily(core: CoreClient, since?: number) {
  const [d, setD] = useState<Daily | null>(last);
  const [err, setErr] = useState<unknown>(null);
  const [tries, setTries] = useState(0);
  useEffect(() => {
    let live = true;
    const get = () => void fetchDaily(core, since).then((x) => live && (setD(x), setErr(null)), (e) => live && setErr(e));
    get();
    const timer = setInterval(get, 60_000);
    return () => ((live = false), clearInterval(timer));
  }, [core, since, tries]);
  // A switch elsewhere (Settings) sends a page of its own: only its modes and counts of cards are taken here.
  useEffect(() => onDaily(() => setD((p) => (p && last ? { ...p, modes: last.modes, shows: last.shows, cards: last.cards, receipts: last.receipts ?? p.receipts } : last))), []);
  const retry = () => (setErr(null), setTries((n) => n + 1));
  return { d, err, set: setD, retry };
}
/** The user's switch (Settings > General > What comes to you); the core refuses it from an agent. */
export const setMode = async (core: CoreClient, group: Group, mode: 'card' | 'digest') =>
  publish(((await taskOp(core, 'digest-group', `${group} ${mode}`)) as { digest: Daily }).digest);
export const setShows = async (core: CoreClient, when: Shows) =>
  publish(((await taskOp(core, 'digest-shows', when)) as { digest: Daily }).digest);
/** Undoes a reversible Digest receipt within its 24-hour window (owner-only). */
export const undoReceipt = async (core: CoreClient, id: string): Promise<void> => {
  await core.request({ op: 'receipt_undo', id });
};
/** Triggers the teammate tidy wake for a pending oversize-memory Tidy receipt in Digest (owner-only). */
export const tidyReceipt = async (core: CoreClient, id: string): Promise<Daily> => {
  const d = ((await taskOp(core, 'digest-tidy', id)) as { digest: Daily }).digest;
  publish(d);
  return d;
};

/** The Digest as a centre tab, as the History tab (history/history.ts): a window choice, in no project's strip. */
const DIGEST_AT = defineSetting<{ open?: boolean }>('digest.at', {}, (v) => (v && typeof v === 'object' && !Array.isArray(v) ? (v as { open?: boolean }) : undefined));
export const useDigestAt = () => useFeatureSetting(DIGEST_AT);
export const DIGEST_TAB = 'digest:';
export const closeDigestTab = () => writeFeature(DIGEST_AT, {});
const tabAsks = new Set<() => void>();
export const onShowDigestTab = (f: () => void) => (tabAsks.add(f), () => void tabAsks.delete(f));
/** Opens the Digest tab; `front` false only adds it (the day's first open: it never takes the tab you are on). */
export const openDigest = (front = true) => (writeFeature(DIGEST_AT, { open: true }), front && tabAsks.forEach((f) => f()));

// Opened by itself once a day: at the first open of the day, or the first after 08:00.
const OPENED = 'nunchiro.digest.opened';
export function dueToday(shows: Shows, now = new Date()) {
  if (shows === 'off' || (shows === 'morning' && now.getHours() < 8)) return false;
  const today = now.toDateString();
  try {
    if (localStorage.getItem(OPENED) === today) return false;
    localStorage.setItem(OPENED, today);
  } catch {
    return false; // no storage: never opens by itself rather than on every load
  }
  return true;
}

/** The tasks whose stall is a line under Went wrong now (the last page the core sent). */
export function useWentWrong() {
  const of = () => new Set((last?.lines ?? []).filter((l) => l.wrong && l.kind === 'stall' && l.task).map((l) => l.task!));
  const [set, put] = useState(of);
  useEffect(() => onDaily(() => put(of())), []);
  return set;
}
