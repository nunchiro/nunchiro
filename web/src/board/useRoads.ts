import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from 'react';
import type { CoreClient } from '../api';
import { docT, rawError } from '../errors';
import { machineCall } from '../machines/wire';
import { push as pushUndo } from '../undo/store';
import { missionLanes } from './Missions';
import { keyOf, type Card, type Filters, type Snapshot } from './model';
import { CARD_CHANGED, counts, expectRev, idle, isRoadUnsupported, linkPart, locate, notifyPlan, onPlanUpdated, planId, readPlan, recoverPlan, roadCards, stepRev, undoPlace, useWriting, withWriteLock, WRITE_BUSY, writeCount, writePlan, writing, type Placement, type Plan, type Relation } from './road';
import { lanes as laneList, type Lane } from './tasks';
import type { Road, RoadLog } from './useRoad';
import type { WatchLanes } from './views';
import { watchLaneKey, type Bucket } from './watch';

const REFRESH_MS = 5000;
const CHUNK = 4;
const NONE: Plan['stages'] = [];
const NO_LOG: RoadLog[] = [];

/** Key of a synthetic road card (idea or ended task); in All projects, prefixed with its project so equal ids never collide. */
export const roadCardKey = (id: string, project?: string | null) => (project ? `integration:road:${project}:${id}` : `integration:road:${id}`);

/** Plans of every local project in All projects, read in bounded chunks. `held`: keeps still while the pointer or focus is inside. */
export function useRoads(core: CoreClient, projects: readonly string[], root: RefObject<HTMLElement | null>, held: boolean, active: boolean) {
  const [plans, setPlans] = useState<ReadonlyMap<string, Plan | null>>(() => new Map());
  const [errors, setErrors] = useState<ReadonlyMap<string, string>>(() => new Map());
  const [refused, setRefused] = useState<string | undefined>();
  const [notice, setNotice] = useState<string | undefined>();
  const [logs, setLogs] = useState<ReadonlyMap<string, RoadLog[]>>(() => new Map());
  const [deferred, setDeferred] = useState(false);
  const [plain, setPlain] = useState(false);
  const [scopeCore, setScopeCore] = useState(core);
  if (scopeCore !== core) {
    setScopeCore(core);
    setPlans(new Map());
    setErrors(new Map());
    setRefused(undefined);
    setNotice(undefined);
    setLogs(new Map());
  }
  useEffect(() => {
    if (!active) (setRefused(undefined), setNotice(undefined));
  }, [active]);
  const note = useCallback((project: string, text: string) => {
    setLogs((old) => {
      const next = new Map(old);
      next.set(project, [{ at: Date.now(), text }, ...(old.get(project) ?? NO_LOG)].slice(0, 6));
      return next;
    });
  }, []);
  const saving = useWriting();
  const plansRef = useRef(plans);
  plansRef.current = plans;
  const paused = useRef(false);
  paused.current = held && plans.size > 0;
  const listKey = projects.join('\n');

  useEffect(() => {
    const list = listKey ? listKey.split('\n') : [];
    if (!active || !list.length) return;
    let live = true, pending = false, due = true; // what was due before this start is not known here
    const apply = (results: { project: string; plan?: Plan | null; error?: string }[]) => {
      setPlans((old) => {
        let changed = false;
        const next = new Map(old);
        for (const r of results) {
          if (!('plan' in r)) continue;
          const prev = old.get(r.project);
          if (old.has(r.project) && JSON.stringify(prev) === JSON.stringify(r.plan)) continue;
          next.set(r.project, r.plan ?? null);
          changed = true;
        }
        return changed ? next : old;
      });
      setErrors((old) => {
        let changed = false;
        const next = new Map(old);
        for (const r of results) {
          if (r.error !== undefined) {
            if (old.get(r.project) !== r.error) (next.set(r.project, r.error), (changed = true));
          } else if (old.has(r.project)) {
            next.delete(r.project);
            changed = true;
          }
        }
        return changed ? next : old;
      });
    };
    const readOne = (project: string) =>
      readPlan(core, project).then(
        (plan) => ({ project, plan }),
        (e) => ({ project, error: rawError(e) }),
      );
    /** `all`: something changed or the user came back, so an empty project can have a plan now. Stays due until a read succeeds. */
    const tick = async (all?: unknown) => {
      if (all) due = true;
      if (pending || paused.current || document.hidden || !root.current?.offsetParent || isRoadUnsupported(core)) return;
      const targets = list.filter((p) => {
        const plan = plansRef.current.get(p);
        return due || plan === undefined || plan?.stages.length;
      });
      if (!targets.length) return;
      const was = due;
      (pending = true), (due = false);
      const at = writeCount();
      const got: { project: string; plan?: Plan | null; error?: string }[] = [];
      // Probe the first project alone so an older core stops after one request.
      got.push(await readOne(targets[0]));
      for (let i = 1; i < targets.length && live && !isRoadUnsupported(core); i += CHUNK) {
        got.push(...(await Promise.all(targets.slice(i, i + CHUNK).map(readOne))));
      }
      pending = false;
      const lost = paused.current || at !== writeCount();
      if (was && (lost || got.some((r) => r.error !== undefined))) due = true;
      if (!live || lost) return;
      apply(got);
    };
    void tick();
    const timer = setInterval(() => void tick(), REFRESH_MS);
    const off = core.onTasks(() => void tick(true));
    window.addEventListener('focus', tick);
    return () => {
      live = false;
      clearInterval(timer);
      off();
      window.removeEventListener('focus', tick);
    };
  }, [core, listKey, root, active]);

  const latestCore = useRef(core);
  latestCore.current = core;
  const setOne = useCallback((project: string, plan: Plan) => {
    if (latestCore.current !== core) return;
    setPlans((old) => (old.get(project) === plan ? old : new Map(old).set(project, plan)));
    setErrors((old) => {
      if (!old.has(project)) return old;
      const next = new Map(old);
      next.delete(project);
      return next;
    });
  }, [core]);

  useEffect(() => onPlanUpdated((c, p, plan) => {
    if (c === core) setOne(p, plan);
  }), [core, setOne]);

  const send = useCallback(async (project: string, words: string[]): Promise<Plan> => {
    try {
      const plan = await writePlan(core, project, words);
      setOne(project, plan);
      return plan;
    } catch (e) {
      recoverPlan(core, project);
      throw e;
    }
  }, [core, setOne]);

  /** Placement, add and drag actions scoped strictly to one local project's own plan, revision and Undo. */
  const placeFor = useCallback((project: string) => {
    const stages = plans.get(project)?.stages ?? NONE;
    async function place(id: string, step: string[], label: string) {
      if (writing()) {
        setRefused(undefined);
        setNotice(docT()('board.road.busy'));
        return false;
      }
      setRefused(undefined);
      setNotice(undefined);
      const current = plansRef.current.get(project)?.stages ?? NONE;
      const from = locate(current, id);
      const plan = await send(project, from ? ['--expect', stepRev(current, from, step), ...step] : step).catch((e) => (setRefused(rawError(e)), null));
      const now = plan && locate(plan.stages, id);
      if (!now) return false;
      note(project, label);
      const former = from && { stage: from.stage.name, before: from.next, after: from.prev, former: { by: from.entry.card.by, not_now: from.entry.card.not_now } };
      const undoRev = from ? expectRev(plan.stages, now, from.stage.name, true) : now.entry.rev;
      pushUndo({
        label,
        undo: async () => {
          await idle();
          if (former) await undoPlace(core, (w) => send(project, w), undoRev, id, former);
          else await send(project, ['--expect', now.entry.rev, 'unlink', id]);
        },
      });
      return true;
    }
    async function addIdea(title: string, stage: string, label: string): Promise<{ id: string | null } | null> {
      if (writing()) throw new Error(WRITE_BUSY);
      setRefused(undefined);
      setNotice(undefined);
      const plan = await send(project, ['idea', 'add', title, stage]);
      note(project, label);
      const created = plan.id ? locate(plan.stages, plan.id)?.entry : undefined;
      if (created) {
        pushUndo({
          label,
          undo: async () => {
            await idle();
            await send(project, ['--expect', created.rev, 'idea', 'delete', created.card.id]);
          },
        });
      } else {
        setNotice(label);
      }
      return { id: created?.card.id ?? null };
    }
    async function addPart(title: string, parent: string, stage: string, label: string, children: Map<string, string>) {
      if (writing()) throw new Error(WRITE_BUSY);
      setRefused(undefined);
      setNotice(undefined);
      await linkPart(core, project, title, parent, stage, children);
      note(project, label);
    }
    const notify = (text: string) => (setRefused(undefined), setNotice(text));
    return { saving, stages, stage: undefined, place, addIdea, addPart, notify };
  }, [core, plans, saving, send, note]);

  /** Turns an idea of `project` into a task using that project's own revision, then saves its first decision. */
  const convert = useCallback(async (project: string, id: string, decision: string, after: (task: string, noteError?: unknown) => Promise<void>, onMissingTask: () => void) => {
    if (writing()) throw new Error(WRITE_BUSY);
    const from = locate(plansRef.current.get(project)?.stages ?? NONE, id);
    if (!from) throw new Error(CARD_CHANGED);
    setRefused(undefined);
    setNotice(undefined);
    let converted = false;
    try {
      return await withWriteLock(async (token) => {
        const plan = await writePlan(core, project, ['--expect', from.entry.rev, 'idea', 'convert', id], token, false);
        converted = true;
        const task = plan.task;
        let noteError: unknown;
        try {
          if (!task) {
            if (!locate(plan.stages, id)) onMissingTask();
            throw new Error('the core created no task');
          }
          if (decision) {
            try {
              await machineCall(core, 'task', { operation: 'note', project, id: task, text: decision });
            } catch (e) {
              noteError = e;
              throw e;
            }
          }
          return task;
        } finally {
          if (task) await after(task, noteError).catch(() => {});
          notifyPlan(core, project, plan);
        }
      });
    } catch (e) {
      if (!converted) recoverPlan(core, project);
      throw e;
    }
  }, [core]);

  const logOf = useCallback((project: string) => logs.get(project) ?? NO_LOG, [logs]);
  const hasAny = useMemo(() => [...plans.values()].some((p) => !!p?.stages.length), [plans]);
  return { plans, errors, refused, notice, setNotice, deferred, setDeferred, plain, setPlain, hasAny, placeFor, convert, logOf };
}

export type Roads = ReturnType<typeof useRoads>;

/** Known projects: tree-pinned first (in pin order), then the rest alphabetically. */
export function orderProjects(roots: readonly string[] | undefined, cards: readonly Card[], selected: string | null, pins: readonly string[] | undefined, watching: boolean): string[] {
  const known = new Set<string>([
    ...((watching && roots) || []),
    ...cards.map((c) => c.project).filter((p): p is string => !!p),
    ...(selected ? [selected] : []),
  ]);
  const pinned = [...new Set((pins ?? []).filter((p) => known.has(p)))];
  const pinSet = new Set(pinned);
  return [...pinned, ...[...known].filter((p) => !pinSet.has(p)).sort()];
}

/** Keeps deferred cards visible while they are open or directly related to the open card, even with Not now off. */
export function revealDeferred<T extends { cards: Card[]; held: Card[]; positions: Map<Card, Placement> }>(result: T, detail: string | null, showDeferred: boolean): T {
  if (showDeferred || !detail || !result.held.length) return result;
  const open = [...result.positions].find(([c]) => keyOf(c) === detail);
  if (!open) return result;
  const [, openPlace] = open;
  const keep = new Set<string>([detail]);
  for (const r of openPlace.first) if (r.card && counts(openPlace)(r)) keep.add(r.card);
  for (const r of openPlace.then) if (r.card && counts(openPlace)(r)) keep.add(r.card);
  const extra = result.held.filter((c) => keep.has(keyOf(c)));
  if (!extra.length) return result;
  const positions = new Map(result.positions);
  const firstSeen = new Set<string | null>();
  for (const c of extra) {
    const p = positions.get(c)!;
    const isFirst = !firstSeen.has(c.project);
    firstSeen.add(c.project);
    positions.set(c, { ...p, firstDeferred: isFirst });
  }
  return { ...result, cards: result.cards.concat(extra), positions };
}

/** Combined roadmap placements across every local project that has stages in All projects. */
export function planAllProjects(
  allView: boolean,
  projects: readonly string[],
  plans: ReadonlyMap<string, Plan | null>,
  showDeferred: boolean,
  shown: Snapshot | null,
  recent: readonly Card[],
  byState: (c: Card) => Bucket,
  filters: Filters,
  query: string,
  detail: string | null = null,
  isFailed?: (c: Card) => boolean,
) {
  if (!allView || !shown) return null;
  const positions = new Map<Card, Placement>();
  const progressByProject = new Map<string, ReturnType<typeof roadCards>['progress']>();
  const cards: Card[] = [];
  const held: Card[] = [];
  let postponed = 0;
  let any = false;
  for (const p of projects) {
    const stages = plans.get(p)?.stages;
    if (!stages?.length) continue;
    any = true;
    const mine = recent.filter((c) => c.project === p);
    const r = roadCards(p, stages, undefined, showDeferred, shown.cards, mine, byState, filters, query, isFailed);
    const tag = `road:${p}`;
    const remapCard = (c: Card) => (c.source === 'integration' && c.source_name === 'road' ? { ...c, source_name: tag } : c);
    const remapRel = (rel: Relation): Relation => (rel.card?.startsWith('integration:road:') ? { ...rel, card: `integration:${tag}:${rel.card.slice('integration:road:'.length)}` } : rel);
    const cardMap = new Map<Card, Card>();
    for (const [c, place] of r.positions) {
      const next = remapCard(c);
      cardMap.set(c, next);
      positions.set(next, {
        ...place,
        first: place.first.map(remapRel),
        then: place.then.map(remapRel),
        parts: place.parts.map(remapRel),
        parent: place.parent && remapRel(place.parent),
      });
    }
    progressByProject.set(p, r.progress);
    cards.push(...r.cards.map((c) => cardMap.get(c) ?? c));
    held.push(...r.held.map((c) => cardMap.get(c) ?? c));
    postponed += r.postponed;
  }
  if (!any) return null;
  for (const c of recent) if (!c.project || !progressByProject.has(c.project)) cards.push(c);
  return revealDeferred({ cards, held, positions, progressByProject, postponed }, detail, showDeferred);
}

export type AllPlanned = NonNullable<ReturnType<typeof planAllProjects>>;

/** Swimlanes for WatchGrid: flat for one planned project, one lane per project (pinned first, including empty ones) when All projects has a roadmap, else main's lane rule. */
export function buildWatchLanes(
  cards: Card[],
  allCards: Card[],
  planned: ReturnType<typeof roadCards> | null,
  allPlanned: AllPlanned | null,
  projects: readonly string[],
  setting: WatchLanes,
  labelOf: (project: string) => string,
): Lane[] {
  if (planned) return laneList(cards, 'none');
  if (allPlanned) {
    const byProject = new Map<string, Card[]>(projects.map((p) => [p, []]));
    const unaffiliated: Card[] = [];
    for (const c of cards) {
      if (c.project) {
        const list = byProject.get(c.project);
        if (list) list.push(c);
        else byProject.set(c.project, [c]);
      } else {
        unaffiliated.push(c);
      }
    }
    const out: Lane[] = [...byProject].map(([p, list]) => ({ key: `p:${p}`, name: labelOf(p), kind: 'project', cards: list }));
    if (unaffiliated.length) out.push({ key: '-', name: '', kind: 'none', cards: unaffiliated });
    return out;
  }
  const count = new Set(cards.map((c) => c.project).filter(Boolean)).size;
  const fallback = watchLaneKey(setting, count);
  return setting === 'auto' ? missionLanes(cards, allCards, fallback) : laneList(cards, fallback);
}

/** Resolves the open detail card's roadmap placement and placement actions in single-project or All-projects view. */
export function findPlaced(
  detail: string | null,
  project: string | null,
  detailCard: Card | null,
  planned: ReturnType<typeof roadCards> | null,
  allPlanned: AllPlanned | null,
  road: Road,
  roads: Roads,
) {
  const positions = planned?.positions ?? allPlanned?.positions;
  const hit = detail && positions ? [...positions].find(([c]) => keyOf(c) === detail) : undefined;
  const placed = hit?.[1];
  const owner = planned ? project : (hit?.[0].project ?? detailCard?.project ?? null);
  const placeRoad: Pick<Road, 'saving' | 'stages' | 'place'> | null = planned ? road : owner && roads.plans.get(owner)?.stages.length ? roads.placeFor(owner) : null;
  const placeId = placed?.entry.card.id ?? (detailCard?.created != null && detailCard.project === owner && placeRoad ? planId(detailCard) : null);
  const ownerPlanned = !!owner && (planned ? owner === project : !!allPlanned?.progressByProject.has(owner));
  const waiting = placed && positions
    ? [...positions].filter(([c, p]) => c.project === owner && p.stage === placed.stage && p.bucket === 'next' && !p.deferred).map(([, p]) => p.entry.card.id)
    : [];
  return { owner, ownerPlanned, placed, placeId, placeRoad, waiting };
}
