// V2.5-37 (ticket 185, draft B): what the task board derives from 184's snapshot fields: swimlanes, the stale badge,
// your turn / broken, receipt missing, filters and the coordinator. Pure, so the lane and badge rules test without a page.
import { agentName } from '../chat/conversation';
import { sessionKids, type Linked } from '../tree/state';
import type { TaskView } from '../lead/tasks';
import { asks, status, type Session } from '../types';
import type { Card, Column, Filters, LaneKey } from './model';
import { daysBack, limits, type Period } from './period';

/** needs 154: the stale badge shows after this many minutes without a column change; board.toml `[settings]` sets it (186). */
export const STALE_MIN = 10;

export const base = (p: string) => p.replace(/\/+$/, '').split('/').pop() || p;
/** A card's `#id`: store ids are UUIDs, so the first seven characters, like a short commit. */
export const shortId = (id: string) => (id.length > 8 ? id.slice(0, 7) : id);

export type LaneKind = 'group' | 'project' | 'fallback' | 'role' | 'none' | 'all';
export interface Lane {
  key: string;
  name: string;
  kind: LaneKind;
  cards: Card[];
}

const PROJECT_LANE = { group: 'fallback', project: 'project' } as const;

function laneOf(card: Card, key: LaneKey): Omit<Lane, 'cards'> {
  if (key === 'none') return { key: 'all', name: '', kind: 'all' };
  if (key === 'group' && card.group) return { key: `g:${card.group}`, name: card.group, kind: 'group' };
  if (key === 'role') {
    const role = card.attachments?.find((a) => a.role)?.role;
    return role ? { key: `r:${role}`, name: role, kind: 'role' } : { key: '-', name: '', kind: 'none' };
  }
  // `group` falls back to the project lane (needs 154); `project` is that lane on purpose.
  if (card.project) return { key: `p:${card.project}`, name: base(card.project), kind: PROJECT_LANE[key] };
  return { key: '-', name: '', kind: 'none' };
}

const RANK: Record<LaneKind, number> = { group: 0, role: 0, project: 1, fallback: 1, all: 1, none: 2 };

/**
 * The lanes for the cards shown: named lanes first, newest name first (numeric-aware, so V2.5-35 before V2.5-34 as
 * in draft B), project fallbacks after them, "no group" last.
 */
export function lanes(cards: Card[], key: LaneKey): Lane[] {
  const out = new Map<string, Lane>();
  for (const card of cards) {
    const lane = laneOf(card, key);
    const have = out.get(lane.key) ?? out.set(lane.key, { ...lane, cards: [] }).get(lane.key)!;
    have.cards.push(card);
  }
  return [...out.values()].sort((a, b) => RANK[a.kind] - RANK[b.kind] || b.name.localeCompare(a.name, undefined, { numeric: true }));
}

/** Columns a card counts as done in: the ones that take the done state or need proof. */
export const isDone = (c: Column) => c.states.includes('done') || !!c.proof;

/** When a card arrived in Done, as the core knows it; null: not known. A task: its last move, else its last change. */
export const doneAt = (c: Card) => c.done_at ?? (c.source === 'item' ? (c.last_moved_at ?? c.updated_at) : null);

/** Work that waits for a look before it is finished, whatever its dates are. A task or a session says it itself; else a column for review does, unless it is one for finished work too. */
export function inReview(c: Card, columns: Column[]) {
  if ((c.source === 'item' ? c.item_status : c.state) === 'review') return true;
  const states = columns.find((x) => x.id === c.column)?.states ?? [];
  return states.includes('review') && !states.includes('done') && !(c.source === 'item' ? finished(c) : c.state === 'done');
}

/** Ticket 1090: a done card outside the period; the columns view asks it of a done column, the watch view of its Done bucket. A card without a date is in every period, and so is one that waits for the user. */
export function aged(period: Period, now: number, columns: Column[]) {
  const { start, end } = limits(period, now);
  return (c: Card) => {
    const at = doneAt(c);
    return at !== null && !inReview(c, columns) && !yourTurn(c) && (at < start || at >= end);
  };
}

/** The Archive's test: a card in a done column whose date is outside the period. */
export function archivedIn(columns: Column[], period: Period, now: number) {
  const done = new Set(columns.filter(isDone).map((c) => c.id));
  const old = aged(period, now, columns);
  return (c: Card) => done.has(c.column) && old(c);
}

const HEADS = ['today', 'yesterday', 'week', 'earlier'] as const;
export type DoneHead = (typeof HEADS)[number] | 'review' | 'unknown';

/** The group head of a done card, by calendar day: today, yesterday, the last 7 days, earlier, or a date nobody knows. */
export function doneHead(at: number | null, now: number): DoneHead {
  if (at === null) return 'unknown';
  return HEADS[[1, 2, 7].filter((days) => at < daysBack(days, now)).length];
}

/** The cards of a Done cell in runs under their heads: work in review, then the finished cards, newest first, and last the ones whose date nobody knows. */
export function doneGroups(cards: Card[], now: number, columns: Column[] = []): { head: DoneHead; cards: Card[] }[] {
  const out: { head: DoneHead; cards: Card[] }[] = [];
  const at = (c: Card) => (inReview(c, columns) ? Infinity : (doneAt(c) ?? 0));
  for (const card of [...cards].sort((a, b) => (at(a) === at(b) ? 0 : at(b) - at(a)))) {
    let head: DoneHead = 'review';
    if (!inReview(card, columns)) head = doneHead(doneAt(card), now);
    (out.at(-1)?.head === head ? out.at(-1)! : out[out.push({ head, cards: [] }) - 1]).cards.push(card);
  }
  return out;
}

/** Minutes since the card last changed column, when that is past the threshold; null otherwise or where it cannot go stale. */
export function staleMinutes(card: Card, column: Column | undefined, now: number, threshold = STALE_MIN): number | null {
  if (card.source === 'integration' || !column || !column.states.length || isDone(column)) return null;
  const at = card.last_moved_at ?? card.updated_at;
  const min = Math.floor((now - at) / 60_000);
  return at > 0 && min >= threshold ? min : null;
}

export const yourTurn = (card: Card, session?: Session) =>
  card.source === 'run' ||
  (card.source === 'item'
    ? card.item_status === 'needs_you'
    : (session ? status(session) === 'waiting' : card.state === 'needs_decision') || !!card.attachments?.some((a) => a.state === 'needs_decision'));

/** A task says it itself: an open one can stand in a done column too (a pin). */
export const finished = (card: Card) => (card.item_status ? card.item_status === 'done' || card.item_status === 'dropped' : !!card.done_at);

/** The open question that surely belongs to this card. A session's question does not name its task, so a task shows it only
 *  when each other task of the session (`tasks`: the ledger's) closed before the question began, and only a question asked
 *  after the session took its seat here. */
export function askOf(card: Card, cards: Card[], sessions: ReadonlyMap<string, Session>, tasks: TaskView[], task?: TaskView) {
  if (finished(card)) return undefined;
  for (const id of new Set([card.session_id, ...(card.attachments ?? []).map((a) => a.session_id)])) {
    const s = id ? sessions.get(id) : undefined;
    const own = card.source === 'session';
    const seat = task?.seats?.find((x) => x.session === id);
    if (!s || (card.source === 'item' && !seat)) continue;
    const item = asks(s.pending).find((d) => own || d.observed_at >= (seat?.at ?? 0));
    if (!item) continue;
    const over = (x?: TaskView) => !!x?.closed && x.closed.at < item.observed_at;
    // A manual card and the ledger's task it stands for (`task`) are one task.
    if (!own && cards.some((c) => c.source !== 'session' && c.id !== card.id && c.id !== card.task && c.task !== card.id && !(finished(c) && over(tasks.find((x) => x.id === c.id || x.id === c.task))) && (c.session_id === id || c.attachments?.some((a) => a.session_id === id)))) continue;
    // A dropped task has no card.
    if (!own && tasks.some((x) => x.id !== card.id && x.id !== card.task && !over(x) && x.seats?.some((a) => a.session === id))) continue;
    return { item, session: s };
  }
  return undefined;
}

/** A result that starts with a failure word, or counts a non-zero failure ("ok. 12 passed; 0 failed" is a pass). */
const failed = (result: string) => /^\s*(fail|failed|failure|error)\b/i.test(result) || /\b[1-9]\d*\s+(failed|failures?|errors?)\b/i.test(result);
export const broken = (card: Card, session?: Session) => card.source === 'run' || (session ? status(session) === 'failed' : false) || (!!card.receipt && failed(card.receipt.result));

const TODO_DOT = 'todo'; // a data token: the To do column claims no state
const WAIT_DOT = 'wait'; // a data token: external wait (never orange/needs_you)

/**
 * Ticket 1090: the one rule for "working" on a card that is not a session's own (a task, an integration card): one of
 * its attached seats is in a turn (the core's seat state, board/mod.rs `session_state`). Its column alone never says it:
 * a card left in Working after its seat stopped, closed or never started is waiting.
 */
export const seatWorking = (card: Card) => !!card.attachments?.some((a) => a.state === 'working');

/** The task card's dot (draft B + O2-07): red broken, orange your turn, muted wait, else its state colour (To do: grey). */
export function taskDot(card: Card, session: Session | undefined, column: Column | undefined) {
  if (broken(card, session)) return 'bad';
  if (yourTurn(card, session)) return 'you';
  if (card.source === 'item') {
    if (card.item_status === 'waiting') return WAIT_DOT;
    if (card.is_code_item !== false) {
      if (card.item_status === 'working') return 'working';
      if (card.item_status === 'review') return 'review';
      if (card.item_status === 'done') return 'done';
      if (card.item_status === 'planned') return TODO_DOT;
    }
  }
  const state = column?.states[0] ?? TODO_DOT;
  return state === 'working' && !seatWorking(card) ? TODO_DOT : state;
}

/**
 * The proof column an agent's move was refused into for want of a receipt, when that is the card's last change. Only a
 * refusal whose reason names the receipt counts: a rights refusal ("not your card") into Done is not this (ticket 183).
 */
export function receiptMissing(card: Card, columns: Column[]): Column | null {
  const last = card.history?.at(-1);
  if (!last || last.kind !== 'refused' || last.actor === 'owner' || card.receipt || !/receipt/i.test(last.reason ?? '')) return null;
  return columns.find((c) => c.id === last.to && c.proof) ?? null;
}

/** The card sits in a proof column and the owner put it there: no receipt is asked of the owner (draft B #19). */
export function ownerMoved(card: Card, column: Column | undefined) {
  if (!column?.proof || card.receipt) return false;
  const move = card.history?.findLast((h) => h.kind === 'move' || h.kind === 'create');
  return move?.actor === 'owner' && move.to === column.id;
}

export function passes(card: Card, f: Filters, column: Column | undefined, columns: Column[], session: Session | undefined, now: number, threshold = STALE_MIN) {
  if (f.you && !yourTurn(card, session)) return false;
  if (f.role.length && !card.attachments?.some((a) => f.role.includes(a.role))) return false;
  const idle = staleMinutes(card, column, now, threshold) !== null;
  if (f.stale && !idle) return false;
  if (f.hideIdle && idle) return false;
  if (f.missing && !receiptMissing(card, columns)) return false;
  return true;
}

/** C7b: the board search. Case-insensitive substring over the title, note, ref, group, wait note and the project's folder name. */
export function matchesQuery(card: Card, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [card.title, card.note, card.ref, card.group, card.wait_note, card.project && base(card.project)].some((f) => !!f && f.toLowerCase().includes(q));
}

export function cardAgent(session?: Session) {
  if (!session || session.kind === 'shell') return session?.kind;
  return agentName(session.kind, session.acp_agent).replace(/^[a-z]/, (c) => c.toUpperCase());
}

/** Rank the current Leads by child count. Only infer a coordinator when none is recorded. */
export function coordinator(sessions: Session[], project: string | null, recorded?: Session[]): { session: Session; children: number } | null {
  const kids = sessionKids(sessions as Linked[]);
  let best: { session: Session; children: number } | null = null;
  for (const s of recorded ?? sessions) {
    const n = kids.get(s.id)?.length ?? 0;
    if ((recorded || n) && (project === null || s.project === project) && (!best || n > best.children)) best = { session: s, children: n };
  }
  return best;
}

/** How much of one line the markdown patterns below look at; the rest of a longer line stays as it is (plain text,
 *  nothing dropped). An agent writes the note, so its length must never set how long the patterns run: per line they
 *  are bounded, so the whole note is linear (security looks on c1c4f8719 and 47f32f5b8). */
const LINE_MARKS_MAX = 200;
const unmarkLine = (line: string) =>
  line
    .replace(/!?\[([^[\]\n]{0,200})\]\([^()\s]{0,500}\)/g, '$1')
    .replace(/(\*\*|__)(.+?)\1/g, '$2')
    .replace(/`([^`]*)`/g, '$1')
    .replace(/(^|\s)[*_]([^*_\s][^*_]*?)[*_](?=\s|[.,;:!?)]|$)/g, '$1$2');

/** Light markdown marks taken off (bold, italics, code, a heading's #, a link's target), line by line, the words kept:
 *  the Board and History show plain text. The whole note comes back (a card's tooltip and the detail show all of it). */
export const unmark = (text: string) =>
  text
    .replace(/^#{1,6}\s+/gm, '')
    .split('\n')
    .map((l) => (l.length > LINE_MARKS_MAX ? unmarkLine(l.slice(0, LINE_MARKS_MAX)) + l.slice(LINE_MARKS_MAX) : unmarkLine(l)))
    .join('\n');
