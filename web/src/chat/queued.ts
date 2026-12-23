// Ticket 371 item 15: messages sent while the agent works wait here, one list per session, until the turn ends.
// localStorage is the only copy, so a reload keeps the list and a second window sees the same rows. Every change re-reads
// it first, and a row leaves storage before it is sent, so only one window can send it. Shape after held.ts (store and
// subscribe); the pause rule (a paused list makes no promise and does not drain) is Orca's; no peer code is copied.
import { useSyncExternalStore } from 'react';
import { agentState, type Session } from '../types';
import { asks } from './held';

const KEY = 'nunchiro.composer.queue.v1';
/** A release the core counts no completion for (another agent's local command, a `!` shell row) must not stall the list: a
 *  session at rest frees it after this. Claude's normal turns have no such bound. */
const SOFT_MS = 15_000;
/** A window that died during a send-now must not hold its row for good. */
const BUSY_MS = 30_000;

/** Ticket 1056: a row sent into Claude's running turn stays, marked, until the transcript shows it (`send` is the core's row). */
/** `base`: how many user messages with this text the transcript held before the send (an older "yes" is not this one). */
export type Sent = { send: string; seq: number; at: number; base?: number };
/** `kept`: a deleted message that Undo brought back. Only a press sends it; the list goes on past it. */
export type Row = { id: string; text: string; sent?: Sent; kept?: true };
/** A row just went in, so the next waits for that turn to finish: `seq` is the session's completion count at the send.
 *  A Claude local command ends in the core too (its answer counts as a completion), so no timer frees the list.
 *  `soft` (the time of the send) marks a release the core may count no completion for: it is also freed by rest. */
type Gate = { seq: number; soft?: number };
export type Queue = { rows: Row[]; paused?: boolean; gate?: Gate; busy?: { row: string; at: number } };
type Store = Record<string, Queue>;

function parse(raw: string | null): Store {
  const out: Store = {};
  try {
    const all = JSON.parse(raw ?? '{}') as Record<string, Queue>;
    for (const [id, q] of Object.entries(all)) {
      const rows = Array.isArray(q?.rows) ? q.rows.filter((r) => typeof r?.id === 'string' && typeof r?.text === 'string' && r.text && (r.sent === undefined || typeof r.sent?.send === 'string')) : [];
      if (rows.length) out[id] = { ...q, rows };
      learn(rows);
    }
  } catch {
    /* not JSON: start empty */
  }
  return out;
}

/** Every row this window has seen, in list order. A row that left keeps its place here, so it can come back to it. In memory
 *  only: a row that left before the window opened is not known. */
const order: string[] = [];
const at = (r: Row) => order.indexOf(r.id);
function learn(rows: Row[]) {
  rows.forEach((r, i) => {
    if (at(r) < 0) order.splice(rows.slice(i + 1).map(at).find((n) => n >= 0) ?? order.length, 0, r.id);
    else if (i && at(r) < at(rows[i - 1])) {
      order.splice(at(r), 1); // two lists became one (`moveQueue`): the list shown is right
      order.splice(at(rows[i - 1]) + 1, 0, r.id);
    }
  });
}
/** `rows` with `row` where it stood; one this window never saw goes on top. A row that is there already stays the only one. */
const placed = (rows: Row[], row: Row) => {
  if (rows.some((r) => r.id === row.id)) return rows;
  const i = rows.findLastIndex((r) => at(r) < at(row)) + 1;
  return [...rows.slice(0, i), row, ...rows.slice(i)];
};

const listeners = new Set<() => void>();
const emit = () => listeners.forEach((l) => l());
const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));
// A spec that imports the app's modules in Node has no window, or a stub one another spec of its worker left
// (flow-ack.spec.ts sets window = globalThis): nothing to listen to there.
if (typeof window !== 'undefined' && typeof window.addEventListener === 'function')
  window.addEventListener('storage', (e) => {
    if (e.key === KEY || e.key === null) emit();
  });

let seenRaw: string | null = null;
let seen: Store = {};
/** Always storage's current value; the same object while it has not changed, as useSyncExternalStore needs. */
function read(): Store {
  let raw: string | null;
  try {
    raw = localStorage.getItem(KEY);
  } catch {
    return seen;
  }
  if (raw !== seenRaw) {
    seenRaw = raw;
    seen = parse(raw);
  }
  return seen;
}

/** Applies `fn` to the current list. False when storage refused, and then nothing changed. */
function change(id: string, fn: (q: Queue) => Queue): boolean {
  const all = { ...read() };
  const next = fn(all[id] ?? { rows: [] });
  if (next.rows.some((r) => !r.kept)) all[id] = next;
  else if (next.rows.length) all[id] = { rows: next.rows, ...(next.busy ? { busy: next.busy } : {}) };
  else delete all[id]; // with its last row that waits a list also loses its pause and gate
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    return false;
  }
  emit();
  return true;
}

const without = (q: Queue, rowId: string) => q.rows.filter((r) => r.id !== rowId);
/** A `!` row runs a shell command and a non-Claude agent's local command is its own: neither raises `completion_seq`. */
const gateFor = (s: Session, text: string): Gate => ({ seq: seqOf(s), ...(s.kind !== 'claude' || text.startsWith('!') ? { soft: Date.now() } : {}) });
const seqOf = (s: Session) => (s as Session & { completion_seq?: number }).completion_seq ?? 0;
export const busyRow = (q: Queue | undefined, rowId: string) => q?.busy?.row === rowId && Date.now() - q.busy.at < BUSY_MS;

/** A row that goes in by itself in its turn: not the agent's already, and not one that Undo brought back. */
export const waits = (r: Row) => !r.sent && !r.kept;
export const queueOf = (id: string): Queue | undefined => read()[id];
export const queueIds = () => Object.keys(read());
export const useQueue = (id: string | undefined) => useSyncExternalStore(subscribe, () => (id ? read()[id] : undefined));
export const useQueues = () => useSyncExternalStore(subscribe, read);

// Stop with no rows has no list to pause, so the session's completion count at the Stop is kept on its own, one number per
// session. Bounded like the drafts: the oldest goes first, so closed sessions' records cannot pile up.
const STOPS_KEY = 'nunchiro.composer.queue.stops.v1';
const MAX_STOPS = 50;
function readStops(): Record<string, number> {
  try {
    const all = JSON.parse(localStorage.getItem(STOPS_KEY) ?? '{}') as unknown;
    return all && typeof all === 'object' && !Array.isArray(all) ? Object.fromEntries(Object.entries(all).filter(([, n]) => typeof n === 'number')) : {};
  } catch {
    return {};
  }
}
function writeStops(all: Record<string, number>) {
  try {
    localStorage.setItem(STOPS_KEY, JSON.stringify(all));
  } catch {
    /* the worst case is a row in the stop gap going in by itself; the Stop must not fail over it */
  }
}
/** Holds the list, and whatever joins it before the stopped turn ends. Returns the undo for an Esc that did not go out. */
export function recordStop(s: Session): () => void {
  const paused = !!read()[s.id]?.paused;
  const before = readStops();
  const { [s.id]: _, ...rest } = before; // re-added last, so the newest stays when the map is trimmed
  writeStops(Object.fromEntries(Object.entries({ ...rest, [s.id]: seqOf(s) }).slice(-MAX_STOPS)));
  setPaused(s.id, true);
  return () => {
    writeStops(before);
    setPaused(s.id, paused);
  };
}
/** The turn that was stopped has not finished yet: a finished turn raises the count past the record. */
const inStoppedTurn = (s: Session) => {
  const at = readStops()[s.id];
  return at !== undefined && seqOf(s) <= at;
};

export const enqueue = (s: Session, text: string) => change(s.id, (q) => ({ ...q, ...(inStoppedTurn(s) ? { paused: true } : {}), rows: [...q.rows, { id: crypto.randomUUID(), text }] }));

/** What a Send changed in its list, by the row it took: `putBack` and `unclaimSteer` set it back. */
const gates = new WeakMap<Row, { own: Gate; was?: Gate }>();
const claims = new WeakMap<Row, Queue['busy']>();
/** Removes one row and returns it; undefined when another window already took it or storage refused. With `sentAt`, it is going in. */
export function takeRow(id: string, rowId: string, sentAt?: Session): Row | undefined {
  const row = read()[id]?.rows.find((r) => r.id === rowId);
  if (!row) return undefined;
  const own = sentAt && gateFor(sentAt, row.text);
  if (own) gates.set(row, { own, was: read()[id].gate });
  const done = change(id, (q) => ({ ...q, rows: without(q, rowId), ...(own ? { gate: own } : {}) }));
  return done ? row : undefined;
}

/** Core rows this window is taking back, or took: a second press asks nothing, also before the next snapshot, and the list's
 *  own copy waits for the answer (useComposerSend `watchSent`). `line`: that copy's row id, as the press or the answer found it. */
export const taking = new Map<string, { took?: true; line?: string }>();
const find = (is: (r: Row, q: Queue) => boolean) => {
  for (const id of queueIds()) for (const r of read()[id].rows) if (is(r, read()[id])) return { id, row: r.id };
};
/** The list's copy of a message sent into a running turn, in whichever list it is now. */
export const copyOf = (send: string) => find((r) => r.sent?.send === send);
/** The core gave `send` back, so its copy goes too: the marked one, which can be marked after the press, else the line the
 *  press found, whose mark another window took away (not when it is on its way again). */
export function dropCopy(send: string) {
  const { line } = taking.get(send) ?? {};
  const copy = copyOf(send) ?? find((r, q) => r.id === line && !r.sent && !busyRow(q, r.id));
  if (copy) takeRow(copy.id, copy.row);
  taking.set(send, { took: true, line: copy?.row ?? line });
}

/** Empties a list, returning its text in order, or '' when storage refused (the rows then stay for the next look). */
export function takeAll(id: string): string {
  const text = (read()[id]?.rows ?? []).map((r) => r.text).join('\n');
  return change(id, () => ({ rows: [] })) ? text : '';
}

/** Where a replaced session's list went, for an Undo pressed after the move. This window only, as the Undo is. */
const moved = new Map<string, string>();
const listNow = (id: string): string => (moved.has(id) ? listNow(moved.get(id)!) : id);
/** Undo of a Delete: the same line again, in its place, marked `kept`. `from`: its row id, or the core's row, whose copy it
 *  then is (a message with no copy in the list goes on top). False when storage refused. */
export const keepRow = (id: string, text: string, from: string) =>
  change(listNow(id), (q) => ({ ...q, rows: placed(q.rows, { id: taking.get(from)?.line ?? from, text, kept: true }) }));

/** Moves a session's local queue to its replacement id (e.g. delayed Codex switch) before ended-session cleanup runs.
 *  Strips stale turn gate and busy lock that belonged to `oldId`, keeping `sent` markers so restarts never double-send. */
export function moveQueue(oldId: string, newId: string): void {
  if (oldId === newId) return;
  moved.delete(newId); // never a circle
  moved.set(oldId, newId);
  const source = read()[oldId];
  if (!source?.rows.length) return;
  const all = { ...read() };
  const movedRows: Row[] = source.rows.map((r) => ({ ...r }));
  const existing = all[newId];
  all[newId] = existing
    ? { ...existing, rows: [...movedRows, ...existing.rows] }
    : { rows: movedRows, ...(source.paused ? { paused: true } : {}) };
  delete all[oldId];
  try {
    localStorage.setItem(KEY, JSON.stringify(all));
  } catch {
    return;
  }
  emit();
}

/** A Send that was not taken: the list is what it was, with the row in its place, the wait for the turn that runs and the row on
 *  its way; its own wait goes, unless a later send has set another. A plain row also pauses the list, as a refusal that
 *  repeats must not be retried on every snapshot; a `kept` row is never retried, so it holds no other row.
 *  shortcut: two sends at the same completion count set the same gate, so of two pressed within one round trip the first
 *  one's refusal also ends the wait for the second. Upgrade: an id in the gate. */
export const putBack = (id: string, row: Row) =>
  change(id, (q) => {
    const { own, was } = gates.get(row) ?? {};
    const mine = !q.gate || (q.gate.seq === own?.seq && q.gate.soft === own?.soft);
    return { ...q, rows: placed(q.rows, row), gate: mine ? was : q.gate, paused: !row.kept || q.paused };
  });

export const setPaused = (id: string, paused: boolean) => {
  if (read()[id]) change(id, (q) => ({ ...q, paused }));
};

/** Marks a row as being sent now, or says no if it is gone or already on its way. */
export function claimSteer(id: string, rowId: string): Row | undefined {
  const q = read()[id];
  const row = q?.rows.find((r) => r.id === rowId);
  if (!row || row.sent || busyRow(q, rowId)) return undefined;
  claims.set(row, q?.busy);
  return change(id, (cur) => ({ ...cur, busy: { row: rowId, at: Date.now() } })) ? row : undefined;
}
/** A send-now that was not taken: a row that was on its way before it still is (until its own answer, or BUSY_MS). */
export const unclaimSteer = (id: string, row: Row) =>
  void (read()[id] && change(id, ({ busy, ...q }) => {
    const was = claims.get(row);
    const next = busy?.row !== row.id ? busy : was && q.rows.some((r) => r.id === was.row && !r.sent) ? was : undefined;
    return { ...q, ...(next ? { busy: next } : {}) };
  }));
/** The core accepted a send-now: the row goes, and the next waits for the turn it started. */
export const finishSteer = (id: string, rowId: string, s: Session) =>
  void change(id, ({ busy: _, ...q }) => ({ ...q, rows: without(q, rowId), gate: gateFor(s, q.rows.find((r) => r.id === rowId)?.text ?? '') }));

/** Ticket 1056: Claude took the send-now into its running turn: the row stays, marked as sent, until the transcript shows it. */
export const markSent = (id: string, rowId: string, sent: Sent) =>
  void change(id, ({ busy: _, ...q }) => ({ ...q, rows: q.rows.map((r) => (r.id === rowId ? { ...r, sent } : r)) }));
/** The send did not reach the agent (canceled, stopped, never shown): the row is what it was before, once, and the list waits
 *  (not for a `kept` row, which never goes in by itself). A row that left meanwhile (its Edit or Delete) changes nothing. */
export const unsend = (id: string, rowId: string) => {
  const row = read()[id]?.rows.find((r) => r.id === rowId);
  if (!row) return;
  const { sent: _, ...plain } = row;
  change(id, (q) => ({ ...q, paused: !row.kept || q.paused, rows: q.rows.map((r) => (r.id === rowId ? plain : r)) }));
};
/** A row may be typed now: never while starting, into a question (where text would be taken as the answer),
 *  while compacting, or ahead of rows the core's own send_queue still holds. */
const rested = (s: Session) => !s.attention.working && !s.attention.compacting;
const ready = (s: Session) =>
  agentState(s) === 'running' &&
  !s.starting &&
  !s.start_held &&
  rested(s) &&
  !asks(s) &&
  !s.send_queue?.some((r) => r.status === 'queued' || r.status === 'attempting');

/** The release decision for one session: the next row, already out of storage, or how long until it is worth asking again. */
export function nextRow(s: Session): { row?: Row; retryIn?: number } {
  let q = read()[s.id];
  if (!q) return {};
  if (q.gate) {
    // Not lifted by merely seeing "working": another window's snapshot can be older than the gate and still say so.
    // The next snapshot after the completion count passes the gate's runs this again, so no retry timer is needed.
    // A count below the gate's is a core that restarted and counts from 0 again: no turn will ever reach the gate, so a
    // session at rest frees the list. (Another window's snapshot is never older than a whole turn, so it is not mistaken for it.)
    // A soft gate is freed by rest as well, once its bound has passed.
    const left = q.gate.soft === undefined ? undefined : q.gate.soft + SOFT_MS - Date.now();
    const lifted = seqOf(s) > q.gate.seq || (rested(s) && (seqOf(s) < q.gate.seq || (left !== undefined && left <= 0)));
    if (!lifted) return rested(s) && left !== undefined ? { retryIn: Math.max(left, 50) } : {};
    change(s.id, ({ gate: _, ...rest }) => rest);
    q = read()[s.id];
    if (!q) return {};
  }
  if (q.paused || !ready(s)) return {};
  if (q.busy && busyRow(q, q.busy.row)) return { retryIn: q.busy.at + BUSY_MS - Date.now() };
  const top = q.rows.find(waits);
  return top ? { row: takeRow(s.id, top.id, s) } : {};
}

// Q7 point 16: texts that went in as a steer, so their bubble says so. Per session, the newest few, in this window's storage.
// shortcut: matched by text, so the same text sent again normally in that session is marked too; store the transcript key if that bites.
const STEERS_KEY = 'nunchiro.composer.steers.v1';
const MAX_STEERS = 20;
function readSteers(): Record<string, string[]> {
  try {
    const all = JSON.parse(localStorage.getItem(STEERS_KEY) ?? '{}') as unknown;
    return all && typeof all === 'object' && !Array.isArray(all) ? (all as Record<string, string[]>) : {};
  } catch {
    return {};
  }
}
export function noteSteer(id: string, text: string) {
  const { [id]: mine = [], ...rest } = readSteers();
  try {
    localStorage.setItem(STEERS_KEY, JSON.stringify(Object.fromEntries(Object.entries({ ...rest, [id]: [...mine, text.trim()].slice(-MAX_STEERS) }).slice(-MAX_STOPS))));
  } catch {
    return; // the label is a nicety; the steer itself went in
  }
  emit();
}
export const useSteered = (id: string, text: string) => useSyncExternalStore(subscribe, () => Array.isArray(readSteers()[id]) && readSteers()[id].includes(text.trim()));
