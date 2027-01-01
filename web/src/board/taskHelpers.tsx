// Shared task stage, dependency, Mac-queue, and worktree-custody helpers and controls moved from Team into the Board.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import { rawError } from '../errors';
import type { T } from '../i18n';
import type { WindowCtx } from '../layout/windows';
import { tasksChanged, type TaskView } from '../lead/tasks';
import { askTitle, whatWhy, type Item } from '../tree/decisions';
import type { Session } from '../types';

export const STAGES = ['plan', 'build', 'review', 'gate', 'landed'] as const;

const closedWord = (t: T, how: string) =>
  t(how === 'merged' ? 'lead.state.merged' : how === 'removed' ? 'lead.state.removed' : how === 'dropped' ? 'lead.task.closed.dropped' : 'lead.task.closed.done');

/** The task's stage as an index of STAGES; `role` is the role of the seat that waits for the person, if one does. */
export function stageOf(x: TaskView, role?: string): number {
  if (x.closed) return 4;
  if (x.merge || x.state === 'approved' || x.state === 'merge') return 3;
  if (x.state === 'review' || role === 'reviewer') return 2;
  return x.seats?.some((s) => s.writes) ? 1 : 0;
}

/** It waits for another task that has not landed (unless a writer already sat on it or a blocker was dropped). */
export const waitsTask = (x: TaskView) => !x.closed && !!x.blockers?.length && !x.early && !x.stuck;

/** A blocker's stage as the board says it: its own card's, or "waits" when it waits too. */
export function blockerStage(t: T, id: string, stage: string, tasks: TaskView[]) {
  const view = tasks.find((x) => x.id === id);
  if (view && waitsTask(view)) return t('tboard.waitsStage');
  const at = view ? STAGES[stageOf(view)] : stage;
  return (STAGES as readonly string[]).includes(at) ? t(`tboard.stage.${at as (typeof STAGES)[number]}`) : closedWord(t, at);
}

/** Open blockers a task still waits for (landed ones are dropped from the list; dropped ones are cleared by Stop waiting). */
export const pending = (x: TaskView) => (x.blockers ?? []).filter((b) => !b.dropped).map((b) => b.id);

/** Sets what `task` waits for, as a whole; the core's refusal comes back as the error. */
export const setAfter = (core: CoreClient, task: TaskView, after: string[]) =>
  core.request({ op: 'task', operation: 'after', id: task.id, project: task.place, after }).then(() => tasksChanged());
export const runNow = (core: CoreClient, id: string) => core.request({ op: 'mac_run_now', id });
export const dropTask = (core: CoreClient, task: TaskView) =>
  core.request({ op: 'task', operation: 'drop', id: task.id, project: task.place }).then(() => tasksChanged());

/** An ask in one line: what a permission asks to do, else the first line of the question that has words. */
export const sayOfAsk = (d: Item, t: T) =>
  (d.kind === 'permission' && askTitle(d, t)) ||
  (d.text.trimStart().startsWith('{') ? whatWhy(d, t).what : (d.text.split('\n').find((l) => /[\p{L}\p{N}]/u.test(l)) ?? '').trim());

/** A seat's terminal to read, on the Board card's Terminal tab and Team's drawer. */
export const SeatTerm = ({ t, s, name, term }: { t: T; s?: Session; name: string; term: (id: string) => ReactNode }) => (
  <div className="pane tdrawer-term">{s?.state === 'running' ? term(s.id) : <div className="empty">{t('tboard.notRunning', { name })}</div>}</div>
);

/** "Wait for…" menu: the place's open tasks to tick, this task greyed, and "Wait for nothing". */
export function WaitFor({
  t,
  core,
  task,
  tasks,
  close,
  onChanged,
}: {
  t: T;
  core: CoreClient;
  task: TaskView;
  tasks: TaskView[];
  close?: () => void;
  onChanged?: () => Promise<void>;
}) {
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [up, setUp] = useState(false);
  const [right, setRight] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  const now = pending(task);
  const set = (after: string[]) => {
    if (busy) return;
    // Disabling the selected row drops focus to the document. Keep Escape inside this menu.
    box.current?.focus({ preventScroll: true });
    setBusy(true);
    void setAfter(core, task, after)
      .then(
        () => (setError(''), void onChanged?.()),
        (e: unknown) => setError(rawError(e)),
      )
      .finally(() => setBusy(false));
  };
  useLayoutEffect(() => {
    const r = box.current?.getBoundingClientRect();
    if (!r) return;
    setUp(r.bottom > window.innerHeight);
    setRight(r.right > window.innerWidth);
  }, []);
  useEffect(() => box.current?.querySelector<HTMLElement>('button:not(:disabled)')?.focus(), []);
  return (
    <div
      ref={box}
      className="lead-menu"
      role="menu"
      tabIndex={-1}
      data-wait-menu={task.id}
      data-up={up || undefined}
      data-right={right || undefined}
      onKeyDown={(e) => e.key === 'Escape' && close && (e.preventDefault(), e.stopPropagation(), close())}
    >
      {tasks
        .filter((x) => !x.closed && x.place === task.place)
        .map((x) =>
          x.id === task.id ? (
            <button key={x.id} type="button" role="menuitemcheckbox" aria-checked={false} disabled>
              {x.title} <span className="room-meta">{t('tboard.thisTask')}</span>
            </button>
          ) : (
            <button key={x.id} type="button" role="menuitemcheckbox" aria-checked={now.includes(x.id)} disabled={busy} onClick={() => set(now.includes(x.id) ? now.filter((id) => id !== x.id) : [...now, x.id])}>
              {now.includes(x.id) ? '✓ ' : ''}
              {x.title} <span className="room-meta">{blockerStage(t, x.id, '', tasks)}</span>
            </button>
          ),
        )}
      <button type="button" role="menuitem" disabled={busy} onClick={() => set([])}>
        {t('tboard.waitNothing')}
      </button>
      {error && (
        <p className="place-err" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

/** Footer "Wait for…" button + anchored WaitFor menu with outside-click close and Escape focus restore. */
export function WaitForButton({ t, core, task, tasks, onRefresh }: { t: T; core: CoreClient; task: TaskView; tasks: TaskView[]; onRefresh?: () => Promise<void> }) {
  const [open, setOpen] = useState(false);
  const wrap = useRef<HTMLSpanElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => !wrap.current?.contains(e.target as Node) && setOpen(false);
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [open]);
  const close = () => {
    setOpen(false);
    requestAnimationFrame(() => btn.current?.focus());
  };
  return (
    <span ref={wrap} className="wd-wait-wrap">
      <button ref={btn} type="button" className="bdbtn" aria-haspopup="menu" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        {t('tboard.waitFor')}
      </button>
      {open && <WaitFor t={t} core={core} task={task} tasks={tasks} close={close} onChanged={onRefresh} />}
    </span>
  );
}

export type TaskActionState = {
  dropped?: NonNullable<TaskView['blockers']>[number];
  mac?: Session;
};

/** Computes whether an open task has a dropped-blocker prompt or a Mac-queued seat for the Now block. */
export function taskActionState(task: TaskView | undefined, sessions: ReadonlyMap<string, Session>, asking: boolean): TaskActionState | null {
  if (!task || task.closed) return null;
  const dropped = task.stuck ? task.blockers?.find((b) => b.dropped) : undefined;
  const seats = (task.seats ?? []).map((s) => sessions.get(s.session)).filter((s): s is Session => !!s && s.state !== 'closed');
  const mac = !asking ? seats.find((s) => s.attention.mac_wait) : undefined;
  return dropped || mac ? { dropped, mac } : null;
}

/** Inline Now-block actions moved from Team: Mac-queue "Run now" and dropped-blocker "Stop waiting" / "Drop task". */
export function TaskActions({
  t,
  core,
  task,
  state,
  onRefresh,
}: {
  t: T;
  core: CoreClient;
  task: TaskView;
  state: TaskActionState;
  onRefresh?: () => Promise<void>;
}) {
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const { dropped, mac } = state;
  const run = (p: Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    setError('');
    void p
      .then(() => void onRefresh?.(), (e: unknown) => setError(rawError(e)))
      .finally(() => setBusy(false));
  };
  const macLine = mac && (mac.attention.mac_wait === 1 ? t('tboard.macNext') : t('tboard.macAhead', { n: mac.attention.mac_wait! - 1 }));
  return (
    <>
      {mac && macLine && (
        <div className="wd-now-act" data-mac-wait={mac.id}>
          <p>{macLine}</p>
          <button type="button" className="bdbtn" disabled={busy} onClick={() => run(runNow(core, mac.id))}>
            {t('tboard.macRunNow')}
          </button>
        </div>
      )}
      {dropped && (
        <div className="wd-now-act" data-dropped-wait={dropped.id}>
          <p>{t('tboard.stuck', { title: dropped.title })}</p>
          <button type="button" className="bdbtn" disabled={busy} onClick={() => run(setAfter(core, task, pending(task)))}>
            {t('tboard.stopWaiting')}
          </button>
          <button
            type="button"
            className="bdbtn"
            data-kind="bad"
            disabled={busy}
            onClick={() => run(dropTask(core, task))}
          >
            {t('tboard.dropTask')}
          </button>
        </div>
      )}
      {error && (
        <p className="wd-start-err" role="alert">
          {error}
        </p>
      )}
    </>
  );
}

/** Worktree custody "Take back" action inside the Runtime fold when a lead holds any of the task's worktrees. */
export function TakeBackRow({ t, task, wt, onRefresh }: { t: T; task: TaskView; onRefresh?: () => Promise<void>; wt: NonNullable<WindowCtx['wt']> }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const held = (task.worktrees ?? []).filter((path) =>
    wt.list.some((l) => l.path === path && l.project === task.place && !l.missing && !!l.team && (!task.lead || l.team === task.lead)),
  );
  if (!held.length) return null;
  const take = async () => {
    if (busy) return;
    setBusy(true);
    setError('');
    try {
      // Each reply carries the entire worktree list. Keep the last reply current.
      for (const path of held) await wt.team(path, '');
    } catch (e) {
      wt.refresh();
      setError(rawError(e));
    }
    // A later failure leaves any earlier returns in effect.
    tasksChanged();
    try {
      await onRefresh?.();
    } catch (e) {
      setError((prior) => prior || rawError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="wd-takeback">
      <button type="button" className="bdbtn" disabled={busy} onClick={take}>
        {t('lead.band.takeBack')}
      </button>
      {error && (
        <p className="wd-start-err" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
