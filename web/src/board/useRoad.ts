import { useEffect, useRef, useState, type RefObject } from 'react';
import type { CoreClient } from '../api';
import { docT, rawError } from '../errors';
import { machineCall } from '../machines/wire';
import { push as pushUndo } from '../undo/store';
import { CARD_CHANGED, expectRev, idle, locate, notifyPlan, onPlanUpdated, readPlan, recoverPlan, stepRev, undoPlace, useWriting, withWriteLock, WRITE_BUSY, writeCount, writePlan, writing, type Plan } from './road';

export type RoadLog = { at: number; text: string };
/** `error`, `refused`: why the last read or the last step failed, in the core's words. `notice`: a drag refusal in plain words. `plain`: the cards show no relations. `log`: this window's own road edits. */
type State = { plan?: Plan | null; error?: string; refused?: string; notice?: string; selected?: string; expanded?: boolean; deferred?: boolean; plain?: boolean; log?: RoadLog[] };

const REFRESH_MS = 5000;

export type RoadStart = { plan?: Plan | null; error?: string; stage?: string };

const seed = (initial?: RoadStart): State => (initial ? { plan: initial.plan, error: initial.error, selected: initial.stage } : {});

/** The plan of the chosen project and what this Board shows of it. `held`: the Board keeps still under the pointer, and so does its plan. */
export function useRoad(core: CoreClient, project: string | null, root: RefObject<HTMLElement | null>, held: boolean, initial?: RoadStart) {
  const [state, set] = useState<State>(() => seed(initial));
  const [scope, change] = useState({ core, project });
  if (scope.core !== core || scope.project !== project) {
    change({ core, project });
    set(seed(initial));
  }
  const paused = useRef(false);
  paused.current = held && state.plan !== undefined;
  const none = useRef(false); // no plan can be here: asked again only when the user comes back to the window
  none.current = state.plan === null;
  const saving = useWriting();
  const update = (patch: Partial<State>) => set((old) => ({ ...old, ...patch }));

  useEffect(() => {
    if (!project) return;
    let live = true, pending = false;
    const tick = async (back?: Event) => {
      if ((none.current && !back) || pending || paused.current || document.hidden || !root.current?.offsetParent) return;
      pending = true;
      const at = writeCount();
      const next = await readPlan(core, project).then((plan) => ({ plan, error: undefined }), (e) => ({ error: rawError(e) }));
      pending = false;
      if (!live || paused.current || at !== writeCount()) return;
      // A failed read keeps the last plan, as the Board keeps its last cards. An equal plan keeps its objects: nothing is drawn again.
      set((old) => ('plan' in next && JSON.stringify(next.plan) === JSON.stringify(old.plan) ? { ...old, error: undefined } : { ...old, ...next }));
    };
    void tick();
    const timer = setInterval(() => void tick(), REFRESH_MS);
    window.addEventListener('focus', tick);
    return () => {
      live = false;
      clearInterval(timer);
      window.removeEventListener('focus', tick);
    };
  }, [core, project, root]);

  useEffect(() => onPlanUpdated((c, p, plan) => {
    if (c === core && p === project) set((old) => (old.plan === plan ? old : { ...old, plan, error: undefined }));
  }), [core, project]);

  const stages = state.plan?.stages ?? NONE;
  const stage = stages.find((s) => s.name === state.selected);
  const latest = useRef(scope);
  latest.current = scope;
  const show = (next: Partial<State>) => latest.current.core === core && latest.current.project === project && update(next);
  const note = (text: string) => set((old) => (latest.current.core === core && latest.current.project === project ? { ...old, log: [{ at: Date.now(), text }, ...(old.log ?? [])].slice(0, 6) } : old));
  /** Sends one change; the answer is shown when this project still is. A refusal is thrown, and the plan is shown as it is now. */
  async function send(words: string[], patch: Partial<State> = {}): Promise<Plan> {
    try {
      const plan = await writePlan(core, project!, words);
      show({ plan, ...patch });
      return plan;
    } catch (e) {
      recoverPlan(core, project!);
      throw e;
    }
  }
  /** A press. Null: refused, or another write runs. */
  async function write(words: string[], patch: Partial<State> = {}): Promise<Plan | null> {
    if (!project || writing()) return null;
    show({ refused: undefined, notice: undefined });
    return send(words, patch).catch((e) => (show({ refused: rawError(e) }), null));
  }
  /** Names the chosen stage, or adds a stage when none is chosen. */
  async function save(name: string, label: string) {
    const plan = await write(stage ? ['stage', 'rename', stage.name, name] : ['stage', 'add', name], { selected: name });
    const rev = plan?.stages.find((s) => s.name === name)?.rev;
    if (plan) note(label);
    if (rev) pushUndo({
      label,
      undo: async () => {
        await idle();
        const step = stage ? ['stage', 'rename', name, stage.name] : ['stage', 'delete', name];
        await send(['--expect', rev, ...step], { selected: stage?.name });
      },
    });
    return plan;
  }
  /** One step on a card, and its Undo in the status line. Both name the card as this window saw it; the Undo brings its whole
   *  former entry back, or takes a task out again that was on no stage. It works with the Board closed too. */
  async function place(id: string, step: string[], label: string) {
    if (writing()) {
      show({ notice: docT()('board.road.busy'), refused: undefined });
      return false;
    }
    const from = locate(stages, id);
    const plan = await write(from ? ['--expect', stepRev(stages, from, step), ...step] : step);
    const now = plan && locate(plan.stages, id);
    if (!now) return false;
    note(label);
    const former = from && { stage: from.stage.name, before: from.next, after: from.prev, former: { by: from.entry.card.by, not_now: from.entry.card.not_now } };
    const undoRev = from ? expectRev(plan.stages, now, from.stage.name, true) : now.entry.rev;
    pushUndo({
      label,
      undo: async () => {
        await idle();
        if (former) await undoPlace(core, (w) => send(w), undoRev, id, former);
        else await send(['--expect', now.entry.rev, 'unlink', id]);
      },
    });
    return true;
  }
  /** Adds an idea to `stage`, returning `{ id }` when stored (older cores omit `id`, so no Undo is pushed and a status notice confirms). */
  async function addIdea(title: string, stage: string, label: string): Promise<{ id: string | null } | null> {
    if (writing()) throw new Error(WRITE_BUSY);
    const plan = await write(['idea', 'add', title, stage]);
    if (!plan) return null;
    note(label);
    const created = plan.id ? locate(plan.stages, plan.id)?.entry : undefined;
    if (created) {
      pushUndo({
        label,
        undo: async () => {
          await idle();
          await send(['--expect', created.rev, 'idea', 'delete', created.card.id]);
        },
      });
    } else {
      show({ notice: label });
    }
    return { id: created?.card.id ?? null };
  }
  /** Creates a child ledger task under `parentTaskId` and links it into `parentStage` under the write lock (no Undo). */
  async function addPart(coreRef: CoreClient, proj: string, title: string, parentTaskId: string, parentStage: string, label: string) {
    if (writing()) throw new Error(WRITE_BUSY);
    if (!project) return null;
    show({ refused: undefined, notice: undefined });
    try {
      return await withWriteLock(async (token) => {
        const reply = (await machineCall(coreRef, 'task', { operation: 'new', project: proj, text: title, item: { parent: parentTaskId } })) as { tasks?: { id: string; created: number }[] };
        const task = reply.tasks?.[0];
        if (!task) throw new Error('the core created no task');
        const plan = await writePlan(coreRef, proj, ['link', task.id, parentStage], token);
        if (locate(plan.stages, `${task.id}@${task.created}`)) note(label);
        return { taskId: task.id, planId: `${task.id}@${task.created}` };
      });
    } catch (e) {
      recoverPlan(coreRef, proj);
      throw e;
    }
  }
  /** Turns an idea into a real task (`idea convert`), then saves its first decision via `task note` when given. */
  async function convert(id: string, decision: string, after?: (task: string, noteError?: unknown) => Promise<void>) {
    if (writing()) throw new Error(WRITE_BUSY);
    const from = locate(stages, id);
    if (!project || !from) throw new Error(CARD_CHANGED);
    show({ refused: undefined, notice: undefined });
    let converted = false;
    try {
      return await withWriteLock(async (token) => {
        const plan = await writePlan(core, project, ['--expect', from.entry.rev, 'idea', 'convert', id], token, false);
        converted = true;
        const task = plan.task;
        if (!task) throw new Error('the core created no task');
        let noteError: unknown;
        try {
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
          await after?.(task, noteError).catch(() => {});
          notifyPlan(core, project, plan);
        }
      });
    } catch (e) {
      if (!converted) recoverPlan(core, project);
      throw e;
    }
  }
  const select = (selected?: string) => update({ selected, refused: undefined, notice: undefined });
  return { ...state, log: state.log ?? NO_LOG, saving, stages, stage, update, select, save, place, addIdea, addPart, convert };
}

const NONE: Plan['stages'] = [];
const NO_LOG: RoadLog[] = [];
export type Road = ReturnType<typeof useRoad>;
