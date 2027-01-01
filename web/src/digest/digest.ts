// Lead structure m5 F3 (mockup docs/design/lead-structure-m5/index.html, F3): the Digest. The core builds the page
// (crates/nunchiro-core/src/digest.rs, `task daily`); the window shows it as a centre tab, keeps where the user last read
// it, and keeps the owner items of a group in the Digest out of the cards (Decisions, the needs-you counts).
import { useEffect, useState } from 'react';
import { busyRetry, type CoreClient } from '../api';
import { openBoardPanel } from '../board/boardPanel';
import type { Decision } from '../types';

export const GROUPS = ['merged', 'reviews', 'schedules', 'notes', 'stalls', 'suggestions', 'hands', 'faults'] as const;
/** Groups that can still switch between Card and Digest in Settings (receipt-kind groups stay in Digest; suggestions stay cards). */
export const CONFIGURABLE_GROUPS = ['merged', 'reviews'] as const;
export type Group = (typeof GROUPS)[number];
export type Modes = Partial<Record<Group, 'card' | 'digest'>>;
export type Shows = 'first' | 'morning' | 'off';
export type Fault = { place: 'history' | 'sessions' | 'tasks' | 'room' | 'notes' | 'schedules' | 'team' | 'settings' | 'receipts' | 'libraries' | 'core' | 'app' | 'window'; count: number };
export type Line = { at: number; group: Group; text: string; detail?: string; place?: string; task?: string; item?: string; kind?: string; entry?: string; wrong?: boolean; fault?: Fault };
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
          : null;
/** Receipt-kind owner items always stay in Digest/Activity; suggestions always show as cards in Decisions. */
export const inDigest = (d: Decision, _modes?: Modes) => isReceiptOwner(d.owner);

// The last page the core sent: its modes filter the owner list (useCoreLink), its lines mark tasks that went wrong.
let last: Daily | null = null;
let fetchedAt = 0;
let inflight: Promise<Daily> | null = null;
const subs = new Set<() => void>();
export const lastDaily = () => last;
export const dailyAge = () => Date.now() - fetchedAt;
export const onDaily = (f: () => void) => (subs.add(f), () => void subs.delete(f));
const publish = (d: Daily) => ((last = d), (fetchedAt = Date.now()), subs.forEach((f) => f()));

// When the user last read Activity (ms): global single timestamp (legacy `nunchiro.digest.read`) plus per-project map.
const READ = 'nunchiro.digest.read';
const READ_BY = 'nunchiro.digest.readBy';
const READ_FAULTS = 'nunchiro.digest.readFaults';
// Mark only the versions actually on screen. An older warning can arrive after the last ordinary read.
export function readFaults(): Record<string, number> {
  try {
    return JSON.parse(localStorage.getItem(READ_FAULTS) ?? '{}') ?? {};
  } catch {
    return {};
  }
}
const placeKey = (place?: string | null, home?: string) => (!place || (home && place === home) ? '' : place);
function readMap(): Record<string, number> {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(READ_BY) ?? '{}');
    return v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, number>) : {};
  } catch {
    return {};
  }
}
export const readAt = (project?: string | null, home?: string) => {
  let g = 0;
  try {
    g = Number(localStorage.getItem(READ)) || 0;
  } catch {
    g = 0;
  }
  if (project === undefined || project === null) return g;
  const p = Number(readMap()[placeKey(project, home)]) || 0;
  return Math.max(g, p);
};
export const markRead = (at = Date.now(), project?: string | null, home?: string, lines: Line[] = []) => {
  try {
    const seen = readFaults();
    for (const line of lines) {
      if (line.fault) seen[line.fault.place] = Math.max(seen[line.fault.place] || 0, line.at);
    }
    if (lines.some((line) => line.fault)) localStorage.setItem(READ_FAULTS, JSON.stringify(seen));
    if (project === undefined || project === null) {
      localStorage.setItem(READ, String(at));
      localStorage.removeItem(READ_BY);
    } else {
      const by = readMap();
      by[placeKey(project, home)] = at;
      localStorage.setItem(READ_BY, JSON.stringify(by));
    }
  } catch {
    /* no storage: the page starts at the day's start */
  }
  subs.forEach((f) => f());
};
const matchesPlace = (place: string | undefined, project?: string | null, home?: string) =>
  !project || place === project || (project === home && !place);
/** How many lines and receipts are newer than the last read (globally or for one project). */
export const freshOf = (d: Daily, read?: number, project?: string | null, home?: string) => {
  const by = readMap();
  const seen = readFaults();
  const globalRead = readAt();
  const at = (place?: string) => read ?? Math.max(globalRead, Number(by[placeKey(place, home)]) || 0);
  return (
    d.lines.filter((l) => l.group !== 'suggestions' && d.modes[l.group] !== 'card' && matchesPlace(l.place, project, home) && l.at > (l.fault ? seen[l.fault.place] || 0 : at(l.place))).length +
    (d.receipts?.filter((r) => matchesPlace(r.place, project, home) && r.at > at(r.place)).length ?? 0)
  );
};
const dayStart = () => new Date(new Date().setHours(0, 0, 0, 0)).getTime();

const taskOp = (core: CoreClient, operation: string, text: string) => core.request({ op: 'task', operation, text });

/** The page since `since` (0: since the last read, else the day's start), refreshed every minute. */
export async function fetchDaily(core: CoreClient, since?: number): Promise<Daily> {
  if (since === undefined && inflight) return inflight;
  const run = (async () => {
    const text = String(since ?? (readAt() || dayStart()));
    const r = (await busyRetry(() => taskOp(core, 'daily', text))) as { digest?: Daily };
    if (!r?.digest?.modes) throw new Error('no digest in the reply');
    publish(r.digest);
    return r.digest;
  })();
  if (since !== undefined) return run;
  inflight = run.finally(() => {
    inflight = null;
  });
  return inflight;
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

/** Opens Activity inside the Board modal (replaces the retired Digest centre tab). */
export const openDigest = (_front = true) => openBoardPanel('act', null);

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
export function useWentWrong(place: string, task: string) {
  const [page, put] = useState(last);
  useEffect(() => onDaily(() => put(last)), []);
  return !!page?.lines.some((l) => l.wrong && l.kind === 'stall' && l.place === place && l.task === task);
}
