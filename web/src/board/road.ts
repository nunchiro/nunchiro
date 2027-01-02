// The plan of a project as the core keeps it (ledger/road), joined with the cards of the Board.
import { createContext, useSyncExternalStore } from 'react';
import { hasRefusalCode, type CoreClient } from '../api';
import { rawError } from '../errors';
import { machineCall } from '../machines/wire';
import { keyOf, type Card, type Filters } from './model';
import { broken, matchesQuery } from './tasks';
import type { Bucket } from './watch';

type Entry = {
  /** `held`: "Not now" on another Mac. Its reason stays there. */
  card: { id: string; title: string; note?: string; by?: string; not_now?: string; held?: boolean; ended_at?: number; parent?: string };
  state: 'idea' | 'open' | 'unknown' | 'outstanding' | 'removed' | 'dropped' | 'done' | 'merged';
  /** Goes with the stored card and its stage: a step on the card names it, and the core refuses when the card changed. */
  rev: string;
  /** By the key of the other card: `needs` is advice of the plan, `after` a wait of the task itself, `missing` a wait for a task that is gone. */
  edges?: Record<string, { needs?: boolean; after?: boolean; missing?: boolean }>;
};
/** The core's words for that refusal (ledger/road/place.rs). */
export const CARD_CHANGED = 'Somebody changed this card. Look again.';
/** Refusal when another roadmap write holds this window's single-write lock. */
export const WRITE_BUSY = 'road: another write is running';
export type Stage = { name: string; goal: string | null; kind: 'safety' | 'later' | null; landed: number; cards: Entry[]; rev?: string; order_rev?: string };
/** `repair_error`: the core's own words when it could read the plan, but a file of it had a problem. `id`/`task`: set by `idea add` and `idea convert`. */
export type Plan = { stages: Stage[]; repair_error?: string; id?: string; task?: string };

/** By the connection that said it: after a reconnect, a newer core may answer. */
const unsupported = new WeakMap<CoreClient, number>();
const noPlaceAfter = new WeakSet<CoreClient>();
const UNKNOWN_AFTER = /^place: unknown field `after`/;
const inflight = new WeakMap<CoreClient, Map<string, Promise<Plan | null>>>();

/** True once this core said that it does not know the operation: an older core with no roadmaps. */
export const isRoadUnsupported = (core: CoreClient) => unsupported.get(core) === core.opened;

/** `accept`: the words of `nunchiro task road`; each answer is the whole plan. Null: the core here has no plan for this project (an older core, or a folder that it does not have as a project), or the window looks at a linked Mac, whose plan is not read yet. */
export function readPlan(core: CoreClient, project: string, accept = ['show']): Promise<Plan | null> {
  if (core.scopeMachine || isRoadUnsupported(core)) return Promise.resolve(null);
  const show = accept.length === 1 && accept[0] === 'show';
  if (show) {
    const existing = inflight.get(core)?.get(project);
    if (existing) return existing;
  }
  const run = (async () => {
    let plan: Plan;
    try {
      const reply = (await machineCall(core, 'task', { operation: 'road', project, accept })) as { text: string };
      plan = JSON.parse(reply.text);
    } catch (e) {
      const older = hasRefusalCode(e, 'unsupported_operation');
      if (older) unsupported.set(core, core.opened);
      if (older || hasRefusalCode(e, 'project_not_registered')) return null;
      throw e;
    }
    const good = Array.isArray(plan?.stages) && plan.stages.every((s) =>
      typeof s?.name === 'string' && Array.isArray(s.cards) && s.cards.every((e) => typeof e?.card?.id === 'string' && typeof e.card.title === 'string'));
    if (!good) throw new Error('road: the answer has another form');
    return plan;
  })();
  if (!show) return run;
  const map = inflight.get(core) ?? (inflight.set(core, new Map()), inflight.get(core)!);
  const tracked = run.finally(() => {
    if (map.get(project) === tracked) map.delete(project);
  });
  map.set(project, tracked);
  return tracked;
}

export type WriteToken = symbol;
/** The write that runs now. One at a time in this window, from the press itself: a second Board and an Undo count too. */
let running: Promise<unknown> | null = null;
/** Proof held only by the current `withWriteLock` call so nested `writePlan` calls cannot be forged by concurrent writers. */
let activeToken: WriteToken | null = null;
/** Goes up when a write starts and when it ends: a read that crosses one may show the plan from before it. */
let writes = 0;
const watchers = new Set<() => void>();
const turn = (next: Promise<unknown> | null) => {
  running = next;
  writes++;
  watchers.forEach((f) => f());
};
const watch = (f: () => void) => (watchers.add(f), () => void watchers.delete(f));
export const writing = () => running !== null;
export const writeCount = () => writes;
/** Resolves when no write runs. */
export async function idle() {
  while (running) await running.catch(() => {});
}
export const useWriting = () => useSyncExternalStore(watch, writing);

/** The core told of a changed task, or the window connected again (`back`: a core that had no plan may have one now). */
export function onRoadChange(core: CoreClient, read: (back: boolean) => unknown) {
  let seen = core.opened;
  return core.onTasks(() => {
    const back = seen !== core.opened;
    seen = core.opened;
    void read(back);
  });
}

type PlanListener = (core: CoreClient, project: string, plan: Plan) => void;
const planListeners = new Set<PlanListener>();
/** Subscribes to plan updates written by any hook (including Undo after switching views). */
export const onPlanUpdated = (fn: PlanListener) => (planListeners.add(fn), () => void planListeners.delete(fn));
export const notifyPlan = (core: CoreClient, project: string, plan: Plan) => planListeners.forEach((fn) => fn(core, project, plan));

/** Runs a multi-step plan write under the single-write lock; nested `writePlan` calls prove ownership with `token`. */
export async function withWriteLock<T>(work: (token: WriteToken) => Promise<T>): Promise<T> {
  if (running) throw new Error(WRITE_BUSY);
  let release!: () => void;
  const gate = new Promise<void>((r) => (release = r));
  const token: WriteToken = Symbol('road-write');
  activeToken = token;
  turn(gate);
  try {
    return await work(token);
  } finally {
    activeToken = null;
    turn(null);
    release();
  }
}

/** Changes the plan and answers the new one. Outside `withWriteLock`, refuses when another write runs; inside it, requires the holder's `token`. */
export async function writePlan(core: CoreClient, project: string, accept: string[], token?: WriteToken, notify = true): Promise<Plan> {
  if (token !== undefined && token !== activeToken) throw new Error('road: invalid write token');
  const nested = token !== undefined;
  if (!nested && running) throw new Error(WRITE_BUSY);
  const sent = readPlan(core, project, accept);
  if (!nested) turn(sent);
  try {
    const plan = await sent;
    if (!plan) throw new Error('road: this core has no plan for the project');
    if (notify) notifyPlan(core, project, plan);
    return plan;
  } finally {
    if (!nested) turn(null);
  }
}

/** A part spans two stores. Retry the link with the same dated task even if its stage was renamed. */
export async function linkPart(core: CoreClient, project: string, title: string, parent: string, stage: string, children: Map<string, string>) {
  const key = JSON.stringify([project, parent, title]);
  return withWriteLock(async (token) => {
    let id = children.get(key);
    if (!id) {
      const item = { parent: parent.split('@')[0] };
      const reply = await machineCall(core, 'task', { operation: 'new', project, text: title, item }) as { tasks?: { id: string; created: number }[] };
      const task = reply.tasks?.[0];
      if (!task) throw new Error('the core created no task');
      id = `${task.id}@${task.created}`;
      children.set(key, id);
    }
    const plan = await writePlan(core, project, ['link', id, stage], token);
    if (!locate(plan.stages, id)) throw new Error(CARD_CHANGED);
    children.delete(key);
  }).catch((error) => {
    recoverPlan(core, project);
    throw error;
  });
}

/** Refreshes the plan after a failed write, counting from the end of the own write so a newer write is never overwritten. */
export function recoverPlan(core: CoreClient, project: string) {
  if (running) return;
  const at = writeCount();
  void readPlan(core, project).then((plan) => plan && at === writeCount() && notifyPlan(core, project, plan), () => {});
}

/** A card on the plan, its stage, the cards after it (`next`), and the cards before it nearest-first (`prev`). */
export function locate(stages: Stage[], id: string) {
  for (const stage of stages) {
    const i = stage.cards.findIndex((e) => e.card.id === id);
    if (i >= 0) {
      return {
        stage,
        entry: stage.cards[i],
        next: stage.cards.slice(i + 1).map((e) => e.card.id),
        prev: stage.cards.slice(0, i).map((e) => e.card.id).reverse(),
      };
    }
  }
  return null;
}

export type UndoFormer = { stage: string; before: string[]; after: string[]; former: { by?: string; not_now?: string } };

/** Revision for `--expect`: adds the destination stage's order revision when `former` moves a card between stages. */
export function expectRev(stages: Stage[], from: { stage: Stage; entry: Entry }, targetStage?: string, hasFormer = false) {
  if (!hasFormer || !targetStage || targetStage === from.stage.name) return from.entry.rev;
  const back = stages.find((s) => s.name === targetStage)?.order_rev;
  return back ? `${from.entry.rev}:${back}` : from.entry.rev;
}

export function stepRev(stages: Stage[], from: { stage: Stage; entry: Entry }, step: string[]) {
  if (step[0] !== 'place' || typeof step[2] !== 'string') return from.entry.rev;
  try {
    const body = JSON.parse(step[2]) as { stage?: string; former?: unknown };
    return expectRev(stages, from, body.stage, body.former != null);
  } catch {
    return from.entry.rev;
  }
}

/** Sends an Undo `place` with `after`, falling back once without `after` on an older core whose `Place` denies unknown fields. */
export async function undoPlace(core: CoreClient, send: (words: string[]) => Promise<Plan>, rev: string, id: string, former: UndoFormer) {
  const bare = { stage: former.stage, before: former.before, former: former.former };
  if (noPlaceAfter.has(core)) return send(['--expect', rev, 'place', id, JSON.stringify(bare)]);
  try {
    return await send(['--expect', rev, 'place', id, JSON.stringify(former)]);
  } catch (e) {
    if (!UNKNOWN_AFTER.test(rawError(e))) throw e;
    noPlaceAfter.add(core);
    return send(['--expect', rev, 'place', id, JSON.stringify(bare)]);
  }
}

/** Where a card stands on the plan. `position`: its place in the chosen stage, or the number of its stage when all are shown. */
export type Placement = { stage: Stage; entry: Entry; live: boolean; bucket: Bucket; deferred: boolean; failed?: boolean; position?: number; firstDeferred?: boolean; first: Relation[]; then: Relation[]; parent?: Relation; parts: Relation[] };
/** Another card that this one needs (`first`) or that needs this one (`then`). `card`: its key on the Board; null when the task is gone. `wait`: the task itself waits, not only the plan. */
export type Relation = { id: string; title: string; bucket: Bucket; card: string | null; wait: boolean };
/** Carries a card's plan placement from `RoadCard` to its inner `WatchCard` without a circular import. */
export const RoadCardContext = createContext<{ place: Placement; showStage: boolean } | null>(null);

const ENDED = ['done', 'merged', 'dropped', 'removed'];
/** Task numbers are used again, so the plan names a task by its number and the time it was made. */
export const planId = (c: Card) => (c.source === 'item' ? c.id : c.task) + '@' + c.created;

/** An idea, or a task that is no longer in the ledger, as a row of the grid. It is only drawn: no menu, drag or detail finds it. */
function row(project: string, { card }: Entry): Card {
  return {
    source: 'integration', source_name: 'road', id: card.id, project,
    title: card.title, note: [card.note, card.not_now].filter(Boolean).join('\n'),
    column: '', session_id: null, state: null, stale: false,
    updated_at: card.ended_at ?? 0, done_at: card.ended_at,
  };
}

/** `visible`: the cards that the filters and the search leave of `all`. A task that they hide must not come back as a row of the plan. */
export function roadCards(project: string, stages: Stage[], selected: Stage | undefined, showDeferred: boolean,
  all: Card[], visible: Card[], bucketOf: (c: Card) => Bucket, filters: Filters, query: string, isFailed?: (c: Card) => boolean) {
  const tasks = new Map(all.filter((c) => c.created != null && c.project === project).map((c) => [planId(c), c]));
  const shown = new Set(visible);
  const positions = new Map<Card, Placement>();
  const progress = new Map<Stage, { working: number; attention: number }>();
  const cards: Card[] = [], held: Card[] = [];
  let stop = 0;
  for (const stage of stages) {
    if (!stage.kind) stop++;
    const counts = { working: 0, attention: 0 };
    progress.set(stage, counts);
    let next = 0;
    for (const entry of stage.cards) {
      const { card, state } = entry;
      const task = tasks.get(card.id);
      const c = task ?? row(project, entry);
      const own = task ? bucketOf(task) : ENDED.includes(state) ? 'done' : 'next';
      const baseBucket: Bucket = own === 'idle' ? 'next' : own; // a card of the plan is never hidden as idle
      const failed = !!task && ((isFailed ? isFailed(task) : broken(task)) || task.result?.outcome === 'failed' || !!task.workers?.some((w) => w.state === 'failed'));
      const deferred = !!(card.not_now || card.held) && (baseBucket === 'next' || (baseBucket === 'attention' && !failed)); // work that runs, failed or is done says so, whatever the plan says
      const bucket: Bucket = deferred ? 'next' : baseBucket;
      if (bucket === 'working' || bucket === 'attention') counts[bucket]++;
      const position = stage.kind ? undefined : !selected ? stop : bucket === 'next' && !deferred ? ++next : undefined;
      const place: Placement = { stage, entry, live: !!task, bucket, deferred, failed: failed || undefined, position, first: [], then: [], parts: [] };
      positions.set(c, place);
      if (selected && selected !== stage) continue;
      if (task ? !shown.has(task) : filters.you || filters.stale || filters.missing || filters.role.length || !matchesQuery(c, query)) continue;
      if (!deferred) {
        cards.push(c);
        continue;
      }
      held.push(c);
    }
  }
  const related = relate(positions, tasks, bucketOf);
  if (showDeferred && held.length) positions.get(held[0])!.firstDeferred = true;
  if (!selected) cards.push(...visible.filter((c) => !positions.has(c)));
  return { cards: showDeferred ? cards.concat(held) : cards, held: showDeferred ? [] : held, positions, postponed: held.length, progress, related };
}

/** A relation that still counts: neither card is done. The card shows only these; its detail shows all. */
export const counts = (place: Placement) => (r: Relation) => place.bucket !== 'done' && r.bucket !== 'done';
/** Task numbers whose wait is already told on the card (by `Relations` when on, or `after ...` when off). */
export const shownWaits = (place: Placement) => new Set(place.first.filter((r) => r.wait && counts(place)(r)).map((r) => r.id.split('@')[0]));

/** Fills `first` and `then` of every card. True: one of them still counts. */
function relate(positions: Map<Card, Placement>, tasks: Map<string, Card>, bucketOf: (c: Card) => Bucket) {
  const places = new Map([...positions].map(([c, p]) => [p.entry.card.id, { c, p }]));
  let any = false;
  for (const [id, { c, p }] of places) {
    // A task can be part of another without waiting for it.
    const parent = p.entry.card.parent;
    if (parent) {
      const up = places.get(parent);
      const card = up?.c ?? tasks.get(parent);
      if (card) p.parent = { id: parent, title: card.title, bucket: up?.p.bucket ?? bucketOf(card), card: keyOf(card), wait: false };
      up?.p.parts.push({ id, title: c.title, bucket: p.bucket, card: keyOf(c), wait: false });
    }
    for (const [other, edge] of Object.entries(p.entry.edges ?? {})) {
      const at = places.get(other);
      const card = at?.c ?? tasks.get(other);
      const bucket = at ? at.p.bucket : card ? bucketOf(card) : 'next';
      any ||= bucket !== 'done' && p.bucket !== 'done';
      p.first.push({ id: other, title: card?.title ?? other, bucket, card: card ? keyOf(card) : null, wait: !!edge.after });
      at?.p.then.push({ id, title: c.title, bucket: p.bucket, card: keyOf(c), wait: !!edge.after });
    }
  }
  return any;
}
