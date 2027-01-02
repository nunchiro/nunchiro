// Ticket 990 slice g (mockup docs/design/leader-room/team-j.html ②): the core's job ledger as the window reads it. A place
// is a project root, or the Home folder for a Home lead; with no place nothing is asked.
import { useEffect, useMemo, useRef, useState } from 'react';
import { hasRefusalCode, type CoreClient } from '../api';
import { agentState, shownStatus, type Decision, type Session } from '../types';

export type Seat = { session: string; name: string; role: string; writes: boolean; worktree?: string; at: number };
export type Told = { at: number; session: string; name: string; text: string };
export type Review = { revision: string; pass: boolean; note?: string; by: string; name: string; at: number };
/** crates/nunchiro-core/src/ledger.rs `View`: the task record flattened, plus what the core worked out now. */
export type TaskView = {
  id: string;
  place: string;
  title: string;
  accept?: string[];
  lead?: string;
  auto?: boolean;
  worktrees?: string[];
  seats?: Seat[];
  told?: Told[];
  review?: Review;
  closed?: { at: number; how: string; open_work?: boolean };
  created: number;
  updated: number;
  state: string;
  stale?: boolean;
  live?: string[];
  asks?: string[];
  /** The seats with an open ask (ledger.rs `View::asking`): they wait for its answer, also while their turn runs the wait. */
  asking?: string[];
  /** The window's own: the id of the open merge card the lead asked the person to answer (`withMerges`). */
  merge?: string;
  /** Ticket 1081: each seat's last activity (ms), what waits on the lead, and the seats the core saw stalled. */
  seen?: Record<string, number>;
  waits?: 'review' | 'merge';
  /** Part B: `review` is `waits` (its Reviewer waits for a free seat) or `started` (the core started it). */
  advance?: { stalled?: { session: string; name: string; why: string }[]; review?: 'waits' | 'started' };
  /** Task dependencies (ledger.rs `View`): the ids it waits for; those not landed yet, with their stage; how many open tasks
   *  wait for it; the core's ask when one it waited for was dropped; set when a writer sat on it before it waited. */
  after?: string[];
  blockers?: { id: string; title: string; stage: string; dropped?: boolean }[];
  waiters?: number;
  stuck?: string;
  early?: string;
};

/** crates/nunchiro-core/src/ledger.rs `Place`: the place's way of working and what its writing seats may do unasked. */
/** `auto` (ticket 1081): the core leaves it out while on. */
// Ticket 1120: `account` is the label of the agent account the place's seats start on; absent: the lead's own.
/** ledger.rs `Place`: a field left out is its default (`ask_main`, `small_fixes`, `reviewer_family` true; `unattended` card). */
export type Place = { way: 'auto' | 'team' | 'solo' | 'strict'; seats: 'ask' | 'edits' | 'auto'; auto?: boolean; account?: string; ask_merge?: boolean; ask_main?: boolean; default_branch?: string | null; default_machine?: string | null; runs_on?: string | null; needs?: string[]; coordinator?: string; handed?: { from: string[] }; judge?: string; judge_found?: string; review_paths?: string[]; unattended?: 'card' | 'act'; small_fixes?: boolean; one_heavy?: boolean; reviewer_family?: boolean; direction?: Direction };
/** ledger/goal.rs `Direction`: a goal run's direction; `started` absent: the card waits for the user's Start. */
export type Direction = { goal: string; done?: string[]; judge?: string; stop?: string; by: string; at: number; started?: number; report?: boolean; ended?: number; stop_at?: number; stopped?: number; judged?: string; shown?: string; unreviewed?: string[]; unreviewed_count?: number; untrusted?: boolean };
/** The place ops the user's window sends (ledger/ops.rs); the core refuses each from an agent. */
export type PlaceOp = 'way' | 'grant' | 'auto' | 'account' | 'merge-rule' | 'default-branch' | 'coordinator' | 'judge' | 'review-paths' | 'unattended' | 'small-fixes' | 'reviewer-family' | 'heavy' | 'direction-judge' | 'direction-start' | 'direction-drop';
export type Role = { name: string; job: string; kind: string; model?: string; effort?: string; writes: boolean; coordinates?: boolean };

/** `unread`: no list came yet, the core refused it. An empty `tasks` says nothing then. */
type Snapshot = { tasks: TaskView[]; place: Place | null; unread?: boolean };
type Store = { got: Snapshot; seats: string; subs: Set<(s: Snapshot) => void>; inFlight: boolean; dirty: boolean; again?: ReturnType<typeof setTimeout>; refresh: () => void; stop: () => void };

// Shared per-(core, place) store: several mounted views call useTasks for the same place, so one in-flight `task list`
// serves all of them instead of bursting past core MAX_JOBS on room events or setPlace.
const stores = new WeakMap<CoreClient, Map<string, Store>>();
const active = new Set<Store>();
export const tasksChanged = () => active.forEach((s) => s.refresh());

// The window hears no `tasks` event (the core sends it only `room`), so the list is read again on a room change, on a
// seat's state change, on coming back to the window, and on a slow poll as the last fallback.
const POLL_MS = 15_000;
function openStore(core: CoreClient, place: string, seats: string): Store {
  let byPlace = stores.get(core);
  if (!byPlace) stores.set(core, (byPlace = new Map()));
  const existing = byPlace.get(place);
  if (existing) return existing;
  const store: Store = {
    got: NONE,
    seats,
    subs: new Set(),
    inFlight: false,
    dirty: false,
    refresh() {
      if (!store.subs.size) return;
      if (store.inFlight) return void (store.dirty = true);
      store.inFlight = true;
      store.dirty = false;
      clearTimeout(store.again);
      store.again = undefined;
      core.request({ op: 'task', operation: 'list', project: place, all: true }).then(
        (r) => {
          store.inFlight = false;
          if (!store.subs.size) return;
          const reply = r as { tasks?: TaskView[]; place?: Place };
          store.got = { tasks: reply.tasks ?? [], place: reply.place ?? null };
          store.subs.forEach((f) => f(store.got));
          if (store.dirty) store.refresh();
        },
        // Q4 lead-row-team (v9-Home-S3-7): a press on the lead's row starts a burst of off-loop reads, and the core refuses
        // one past its in-flight cap (MAX_JOBS); the Team view then kept no rows until the 15 s tick. That refusal reads
        // again shortly, as useDigest does; any other (a core without the ledger has no tasks) shows none.
        (e: unknown) => {
          store.inFlight = false;
          if (!store.subs.size) return;
          if (hasRefusalCode(e, 'too_many_requests')) return void (store.again = setTimeout(() => ((store.again = undefined), store.refresh()), 100));
          if (store.got.place || store.got.unread) return;
          store.got = { ...NONE, unread: true };
          store.subs.forEach((f) => f(store.got));
        },
      );
    },
    stop: () => {},
  };
  const tick = () => document.visibilityState === 'visible' && store.refresh();
  const timer = setInterval(tick, POLL_MS);
  const off = core.onRoom(tick);
  const offTasks = core.onTasks(tick);
  document.addEventListener('visibilitychange', tick);
  window.addEventListener('focus', tick);
  store.stop = () => {
    clearInterval(timer);
    clearTimeout(store.again);
    off();
    offTasks();
    document.removeEventListener('visibilitychange', tick);
    window.removeEventListener('focus', tick);
    active.delete(store);
    byPlace!.delete(place);
  };
  byPlace.set(place, store);
  active.add(store);
  return store;
}

export function useTasks(core: CoreClient, place: string | null, connected: boolean, sessions: Session[]): Snapshot {
  const [got, setGot] = useState<Snapshot>(NONE);
  // Only what a task's state reads from a session: which runs and whether it works or waits.
  const seats = sessions.map((s) => `${s.id}:${s.state}:${shownStatus(s)}`).join(',');
  const seatsRef = useRef(seats);
  seatsRef.current = seats;
  useEffect(() => {
    if (!place || !connected) return void setGot(NONE);
    const store = openStore(core, place, seatsRef.current);
    const first = store.subs.size === 0;
    store.subs.add(setGot);
    setGot(store.got);
    if (first) store.refresh();
    return () => {
      store.subs.delete(setGot);
      if (store.subs.size === 0) store.stop();
    };
  }, [core, place, connected]);
  useEffect(() => {
    if (!place || !connected) return;
    const store = stores.get(core)?.get(place);
    if (store && store.seats !== seats) {
      store.seats = seats;
      store.refresh();
    }
  }, [core, place, connected, seats]);
  return useMemo(() => {
    const byId = new Map(sessions.map((s) => [s.id, s]));
    return { ...got, tasks: got.tasks.map((x) => nowState(x, byId)) };
  }, [got, seats]); // eslint-disable-line react-hooks/exhaustive-deps
}
const NONE = { tasks: [] as TaskView[], place: null };

/** The core's state word brought up to the seats as the window sees them now, by the core's own rule (ledger.rs `view`: a
 *  working seat that does not write is a review, one that writes is work). The list is read again only after a seat
 *  changes, and for that moment a task read "idle" while its Reviewer worked (q67 look L10-2). A closed task and one
 *  that needs the person keep the core's word. */
export function nowState(x: TaskView, byId: Map<string, Session>): TaskView {
  if (x.closed || x.state === 'needs') return x;
  // Look 1117 v11 (B N11-S2-3): a seat in `agent ask --wait` runs a command but waits for its answer, as the core's rule says.
  const busy = (writes: boolean) => (x.seats ?? []).some((seat) => seat.writes === writes && !!x.live?.includes(seat.session) && !x.asking?.includes(seat.session) && ((s) => !!s && agentState(s) === 'running' && shownStatus(s) === 'working')(byId.get(seat.session)));
  const state = busy(false) ? 'review' : busy(true) ? 'working' : x.state;
  return state === x.state ? x : { ...x, state };
}

/** A task whose merge the lead asked for (an open `merge` card in the owner decisions) waits for the person: it reads
 *  "needs you", and its card is the answer (real app 11-17: it read "ready to merge" while the lead waited). */
export function withMerges(tasks: TaskView[], owner: Decision[]): TaskView[] {
  const card = (x: TaskView) => owner.find((d) => d.owner?.type === 'merge' && d.owner.task === x.id && d.owner.place === x.place)?.id;
  return tasks.map((x) => (x.closed ? x : ((m) => (m ? { ...x, state: 'needs', merge: m } : x))(card(x))));
}

export const readRoles = (core: CoreClient) => core.request({ op: 'role', operation: 'list' }).then((r) => (r as { roles?: Role[] }).roles ?? []);

/** The user's roles (`role list`; Builder and Reviewer always exist), read once per mount. */
export function useRoles(core: CoreClient, on: boolean): Role[] {
  const [roles, setRoles] = useState<Role[]>([]);
  useEffect(() => {
    if (!on) return;
    let live = true;
    readRoles(core).then(
      (r) => live && setRoles(r),
      () => {}, // a core without roles: the card lists none
    );
    return () => void (live = false);
  }, [core, on]);
  return roles;
}

/** The user sets the place's way or what its seats may do; every list is read again after. */
export async function setPlace(core: CoreClient, project: string, operation: PlaceOp, text: string) {
  const r = (await core.request({ op: 'task', operation, project, text })) as { place?: Place };
  tasksChanged();
  return r.place ?? null;
}
