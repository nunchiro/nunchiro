import { useEffect, useRef, useState, type RefObject } from 'react';
import type { CoreClient } from '../api';
import { rawError } from '../errors';
import { push as pushUndo } from '../undo/store';
import { idle, locate, readPlan, useWriting, writeCount, writePlan, writing, type Plan } from './road';

/** `error`, `refused`: why the last read or the last step failed, in the core's words. `plain`: the cards show no relations. */
type State = { plan?: Plan | null; error?: string; refused?: string; selected?: string; expanded?: boolean; deferred?: boolean; plain?: boolean };

const REFRESH_MS = 5000;

/** The plan of the chosen project and what this Board shows of it. `held`: the Board keeps still under the pointer, and so does its plan. */
export function useRoad(core: CoreClient, project: string | null, root: RefObject<HTMLElement | null>, held: boolean) {
  const [state, set] = useState<State>({});
  const [scope, change] = useState({ core, project });
  if (scope.core !== core || scope.project !== project) {
    change({ core, project });
    set({});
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

  const stages = state.plan?.stages ?? NONE;
  const stage = stages.find((s) => s.name === state.selected);
  const latest = useRef(scope);
  latest.current = scope;
  const show = (next: Partial<State>) => latest.current.core === core && latest.current.project === project && update(next);
  /** Sends one change; the answer is shown when this project still is. A refusal is thrown, and the plan is shown as it is now. */
  async function send(words: string[], patch: Partial<State> = {}): Promise<Plan> {
    try {
      const plan = await writePlan(core, project!, words);
      show({ plan, ...patch });
      return plan;
    } catch (e) {
      const at = writeCount();
      void readPlan(core, project!).then((plan) => plan && at === writeCount() && show({ plan }), () => {});
      throw e;
    }
  }
  /** A press. Null: refused, or another write runs. */
  async function write(words: string[], patch: Partial<State> = {}): Promise<Plan | null> {
    if (!project || writing()) return null;
    show({ refused: undefined });
    return send(words, patch).catch((e) => (show({ refused: rawError(e) }), null));
  }
  /** Names the chosen stage, or adds a stage when none is chosen. */
  async function save(name: string, label: string) {
    const plan = await write(stage ? ['stage', 'rename', stage.name, name] : ['stage', 'add', name], { selected: name });
    const rev = plan?.stages.find((s) => s.name === name)?.rev;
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
    const from = locate(stages, id);
    const plan = await write(from ? ['--expect', from.entry.rev, ...step] : step);
    const now = plan && locate(plan.stages, id);
    if (!now) return false;
    const former = from && { stage: from.stage.name, before: from.next, former: { by: from.entry.card.by, not_now: from.entry.card.not_now } };
    pushUndo({
      label,
      undo: async () => {
        await idle();
        await send(['--expect', now.entry.rev, ...(former ? ['place', id, JSON.stringify(former)] : ['unlink', id])]);
      },
    });
    return true;
  }
  const select = (selected?: string) => update({ selected, refused: undefined });
  return { ...state, saving, stages, stage, update, select, save, place };
}

const NONE: Plan['stages'] = [];
export type Road = ReturnType<typeof useRoad>;
