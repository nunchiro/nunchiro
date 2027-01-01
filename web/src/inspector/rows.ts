// The Inspector's Lineage rows (tree-and-permissions spec §1.5, §1.7): the children of the session in view, as rows of
// the shared mark grammar (tree/RowIcon.tsx). Pure, so the order and the folding rules are tested without a page.
// Children are of two kinds: a session the parent started (its `parent` link), which opens as a session, and a
// provider-native subagent from the parent's own transcript (`subagents` read), which opens as the read-only peek.
import type { MarkState } from '../tree/RowIcon';
import { agentState, status, type Kid, type Session } from '../types';

export interface LRow {
  id: string;
  name: string;
  /** The session itself, or a subagent's parent: whose logo or face the row shows. */
  of: Session;
  mark: MarkState;
  /** The slot's time span in ms; absent when the core sent no time for it. */
  ms?: number;
  asks: number;
  /** The machine alias of a row off This Mac; absent on This Mac. */
  machine?: string;
  /** A child session (opens as a session); else a transcript subagent (opens as the peek). */
  session: boolean;
  /** Still running: a Running agents row; else a Previous agents row. */
  live: boolean;
  /** For the history's newest-first order. */
  at: number;
}

/** A finished row stays `done` (green, ✓) this long, then reads as quiet history. */
export const DONE_FRESH_MS = 10 * 60_000;
/** Running rows shown before `+ Show N more`; waiting and failed rows are never folded behind it. */
export const RUNNING_MAX = 8;
/** Previous agents per page. */
export const PAGE = 5;

const asksOf = (s: Session) => s.pending.filter((d) => d.kind !== 'stale' && d.kind !== 'background');

function finished(failed: boolean, started: number | undefined, ended: number | undefined, now: number): Pick<LRow, 'mark' | 'ms' | 'at' | 'live'> {
  const at = ended ?? started ?? 0;
  if (failed) return { mark: 'fail', ms: ended !== undefined ? now - ended : undefined, at, live: false };
  const ms = ended !== undefined && started !== undefined ? ended - started : undefined;
  return { mark: ended !== undefined && now - ended <= DONE_FRESH_MS ? 'done' : 'old', ms, at, live: false };
}

/** The time since `at`; the core sends 0 for a session that has had no activity yet. */
const since = (at: number, now: number) => (at > 0 ? now - at : undefined);

/** A child session as a row: live (needs you, failed, working, idle) or finished (done, old, failed). */
export function sessionRow(s: Session, now: number): LRow {
  const base = { id: s.id, name: s.label || s.kind, of: s, machine: s.machine || undefined, session: true, asks: 0, live: true };
  const st = status(s);
  if (agentState(s) !== 'running') return { ...base, ...finished(st === 'failed', s.started_at, s.ended_at ?? s.closed_at, now) };
  if (st === 'waiting') {
    const asks = asksOf(s);
    const first = asks.length ? Math.min(...asks.map((d) => d.observed_at)) : s.attention.last_activity;
    return { ...base, mark: 'need', ms: since(first, now), asks: asks.length, at: first };
  }
  if (st === 'failed') return { ...base, mark: 'fail', ms: since(s.attention.last_activity, now), at: s.attention.last_activity };
  if (st === 'working') {
    const from = s.attention.working_since || s.started_at || 0;
    return { ...base, mark: 'work', ms: since(from, now), at: from };
  }
  return { ...base, mark: 'idle', ms: since(s.attention.last_activity, now), at: s.attention.last_activity };
}

/** A transcript subagent as a row. `started_at` is in seconds (the core's transcript record); it has no end time. */
export function kidRow(k: Kid, parent: Session, now: number): LRow {
  const started = k.started_at !== undefined ? k.started_at * 1000 : undefined;
  const base = { id: k.id, name: k.label, of: parent, machine: parent.machine || undefined, session: false, asks: 0, live: true };
  if (k.state === 'failed') return { ...base, mark: 'fail', at: started ?? 0, live: false };
  if (k.state === 'done') return { ...base, mark: 'old', at: started ?? 0, live: false };
  if (k.state === 'working' || started !== undefined) return { ...base, mark: 'work', ms: started !== undefined ? now - started : undefined, at: started ?? 0 };
  return { ...base, mark: 'idle', at: 0 };
}

/** Running agents (in order) and Previous agents (newest first). */
export function split(rows: LRow[]): { running: LRow[]; previous: LRow[] } {
  return { running: order(rows.filter((r) => r.live)), previous: rows.filter((r) => !r.live).sort((a, b) => b.at - a.at) };
}

const RANK: Record<MarkState, number> = { need: 0, fail: 1, work: 2, idle: 3, done: 4, old: 5 };

/** Needs you, then failed, then the longest running first. */
export function order(rows: LRow[]): LRow[] {
  return [...rows].sort((a, b) => RANK[a.mark] - RANK[b.mark] || (b.ms ?? -1) - (a.ms ?? -1) || a.name.localeCompare(b.name));
}

/** The rows shown before `+ Show N more`: every waiting and failed row, then others up to RUNNING_MAX in all. */
export function fold(rows: LRow[], all: boolean, limit = RUNNING_MAX): { shown: LRow[]; more: number } {
  if (all) return { shown: rows, more: 0 };
  const urgent = rows.filter((r) => r.mark === 'need' || r.mark === 'fail');
  const rest = rows.filter((r) => !urgent.includes(r));
  const room = Math.max(0, limit - urgent.length);
  return { shown: [...urgent, ...rest.slice(0, room)], more: Math.max(0, rest.length - room) };
}
