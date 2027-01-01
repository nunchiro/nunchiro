// The sidebar's half of the shared row grammar (docs/design/tree-and-permissions.md): which sessions are children (they
// live in the Inspector's Lineage, not the sidebar), the state each row's `[time] [mark]` slot and its Lead's ring show,
// the four header bars, and the machine grouping. Pure, so the rules are tested without a page; RowIcon.tsx draws them.
import type { Group, Machine } from '../tree';
import { agentState, LOCAL_KEYS, shownStatus, status, withResumed, type ChildCounts, type Session } from '../types';
import { asks } from './decisions';
import { finishedAt } from './finished';
import type { MarkState } from './RowIcon';

/** A finished row keeps its green check this long, then reads as quiet history. */
export const FRESH_MS = 10 * 60_000;

/** `resumable`: finished, and its agent can be started again; the tip, the tab and the header say the same word. */
export type Slot = { mark: MarkState; ms?: number; asks: number; ready?: boolean; resumable?: boolean };

const since = (at: number | undefined, now: number) => (at ? now - at : undefined);

/** One session's slot: needs you (oldest ask), failed, working (elapsed), idle, or finished (done for 10 minutes, then old). */
export function sessionSlot(s: Session, now: number): Slot {
  const own = asks(s.pending);
  const st = status(s);
  if (st === 'waiting' || st === 'limited') {
    const first = own.length ? Math.min(...own.map((d) => d.observed_at)) : s.attention.last_activity;
    return { mark: 'need', ms: since(first, now), asks: own.length };
  }
  if (st === 'failed') return { mark: 'fail', ms: since(s.attention.last_activity, now), asks: 0 };
  if (agentState(s) !== 'running') {
    const end = s.ended_at ?? finishedAt(s) ?? undefined;
    const ms = end !== undefined && s.started_at ? end - s.started_at : undefined;
    return { mark: end !== undefined && now - end <= FRESH_MS ? 'done' : 'old', ms, asks: 0, resumable: s.state === 'resumable' || undefined };
  }
  if (shownStatus(s) === 'working') return { mark: 'work', ms: since(s.attention.working_since || s.started_at, now), asks: 0 };
  if (shownStatus(s) === 'ready') return { mark: 'idle', ms: since(s.attention.last_activity, now), asks: 0, ready: true };
  return { mark: 'idle', ms: since(s.attention.last_activity, now), asks: 0 };
}

const RANK: Record<MarkState, number> = { need: 0, fail: 1, work: 2, idle: 3, done: 4, old: 5 };
/** A row of several sessions shows its most urgent one; a row with none (a bare worktree) is quiet history. */
export function rowSlot(sessions: Session[], now: number): Slot {
  const slots = sessions.map((s) => sessionSlot(s, now));
  return slots.sort((a, b) => RANK[a.mark] - RANK[b.mark] || Number(!!b.ready) - Number(!!a.ready))[0] ?? { mark: 'old', asks: 0 };
}

/**
 * Children by owner: a session is a child when its `parent` is a session still in the snapshot (not closed), or when it
 * is a seat a Lead staffed (`workers`, lead.ts `leadWorkers`). The owner is the Level 1 session at the top of the chain,
 * so a worker's worker sits under the same Lead. Level 1 rows are the sessions that are no one's child.
 */
export function childOwners(sessions: Session[], workers: ReadonlySet<string>, leadOf: (s: Session) => string | undefined, roots?: ReadonlySet<string>): Map<string, string> {
  const byId = withResumed(new Map(sessions.map((s) => [s.id, s])), sessions);
  const up = (s: Session): string | undefined => {
    if (roots?.has(s.id)) return undefined;
    const p = s.parent ? byId.get(s.parent) : undefined;
    if (p && p.state !== 'closed') return p.id;
    return workers.has(s.id) ? leadOf(s) : undefined;
  };
  const out = new Map<string, string>();
  for (const s of sessions) {
    let at = up(s);
    if (!at) continue;
    // Walk to the top; a loop in bad data stops where it started.
    for (let next = up(byId.get(at)!), n = 0; next && next !== s.id && n < 16; next = up(byId.get(next)!), n++) at = next;
    if (at !== s.id) out.set(s.id, at);
  }
  return out;
}

/** A child the sidebar still shows for: a running agent, or a failed one while it counts on the red bar (not closed). */
export const liveKid = (s: Session) => agentState(s) === 'running' || (s.state !== 'closed' && barTone(s) === 'fail');
/** The live and failed children of one owner (a finished child is in Lineage's history only). */
export const liveKids = (owner: string, sessions: Session[], owners: ReadonlyMap<string, string>) => sessions.filter((s) => owners.get(s.id) === owner && liveKid(s));

/** Total live/failed descendants in one core summary bucket. */
export const childTotal = (c?: ChildCounts): number => (c ? c.running + c.needs_you + c.failed : 0);

/** Core-provided descendant count on `machine` ('' for This Mac), or undefined when talking to an older core. */
export function childrenOnMachine(s: Pick<Session, 'by_machine'>, machine: string, localNames: readonly string[] = LOCAL_KEYS): number | undefined {
  if (!s.by_machine) return undefined;
  if (machine === '') {
    for (const k of localNames) if (k in s.by_machine) return childTotal(s.by_machine[k]);
    return 0;
  }
  return childTotal(s.by_machine[machine]);
}

export type Ring = 'need' | 'fail' | 'work' | 'done' | undefined;
/** The names that rows on different machines share: only these rows say their machine. */
export const twinNames = (rows: { name: string; machine: string }[]): ReadonlySet<string> => new Set(rows.filter((r) => rows.some((o) => o.name === r.name && o.machine !== r.machine)).map((r) => r.name));
/** The state a Lead's or a bot's row shows, its children read too: orange (own or a child's ask) > red (own or a child's failure) > blue (own work) > green (own recent end) > none. */
export function ringOf(own: Session, kids: Session[], now: number): Ring {
  const mine = sessionSlot(own, now).mark;
  const kidMarks = kids.map((k) => sessionSlot(k, now).mark);
  if (mine === 'need' || (own.children?.needs_you ?? 0) > 0 || kidMarks.includes('need')) return 'need';
  if (mine === 'fail' || (own.children?.failed ?? 0) > 0 || kidMarks.includes('fail')) return 'fail';
  if (mine === 'work') return 'work';
  if (mine === 'done') return 'done';
  return undefined;
}
/** The count pill's colour: a waiting child, then a failed one; else quiet. */
export const pillTone = (kids: Session[], now: number, counts?: ChildCounts): 'need' | 'fail' | undefined => {
  const m = kids.map((k) => sessionSlot(k, now).mark);
  return (counts?.needs_you ?? 0) > 0 || m.includes('need') ? 'need' : (counts?.failed ?? 0) > 0 || m.includes('fail') ? 'fail' : undefined;
};

export type BarTone = 'work' | 'need' | 'fail' | 'done';
export const BAR_TONES: readonly BarTone[] = ['work', 'need', 'fail', 'done'];
/** The tone a live session adds to its header's bars (hidden children count too); none for idle or finished. */
export function barTone(s: Session): BarTone | undefined {
  const st = status({ ...s, pending: asks(s.pending) });
  if (st === 'waiting' || st === 'limited') return 'need';
  if (st === 'failed') return 'fail';
  if (agentState(s) === 'running' && shownStatus(s) === 'working') return 'work';
  return undefined;
}

/** A popover's order: needs you oldest first, failed newest first, working longest first. */
export function barOrder(tone: BarTone, list: Session[]): Session[] {
  const waitAt = (s: Session) => Math.min(...asks(s.pending).map((d) => d.observed_at), s.attention.last_activity || Infinity);
  if (tone === 'need') return [...list].sort((a, b) => waitAt(a) - waitAt(b));
  if (tone === 'fail') return [...list].sort((a, b) => b.attention.last_activity - a.attention.last_activity);
  return [...list].sort((a, b) => (a.attention.working_since || a.started_at || 0) - (b.attention.working_since || b.started_at || 0));
}

/** The machine a session runs on: its alias, or '' for This Mac. */
export const machineOf = (s: Pick<Session, 'machine'>) => s.machine ?? '';

/** What tells a block from every other one: its path, and its machine when only the path is that of a project here. */
export const blockId = (g: Pick<Group, 'project' | 'apart'>) => (g.apart ? `${g.project}\n${g.apart}` : g.project);

/** `Group by: Project`: one block per project across machines (`id`: what makes two blocks one). Projects keep This Mac's order, then each machine's new ones. */
export function byProject(machines: Machine[], id: (g: Group) => string = blockId): Group[] {
  const out = new Map<string, Group>();
  for (const m of machines)
    for (const g of m.groups) {
      const at = out.get(id(g));
      if (!at) {
        out.set(id(g), { ...g, main: [...g.main], worktrees: [...g.worktrees], items: [...g.items], counts: { ...g.counts } });
        continue;
      }
      at.main.push(...g.main);
      at.worktrees.push(...g.worktrees);
      at.items.push(...g.items);
      at.counts = { working: at.counts.working + g.counts.working, waiting: at.counts.waiting + g.counts.waiting, attention: at.counts.attention + g.counts.attention };
    }
  return [...out.values()];
}

/** A group's rows on one machine only ('' This Mac), for a filter or a machine band. The group's other fields stay. */
export function onMachine(g: Group, machine: string, keep: (s: Session) => boolean = () => false, live: (s: Session) => Session = (s) => s): Group {
  const mine = (s: Session) => machineOf(live(s)) === machine || keep(s);
  return { ...g, main: g.main.filter(mine), worktrees: g.worktrees.filter((w) => (w.sessions.length ? w.sessions.some(mine) : machine === '')).map((w) => ({ ...w, sessions: w.sessions.filter(mine) })) };
}
