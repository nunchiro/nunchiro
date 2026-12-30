// A failed scheduled run as a card of the watch view. The core keeps one notice per failed schedule until the user runs it
// again, pauses, edits or removes it (the digest's `failed_runs`); the card stands for that notice, wherever it is
// answered. Its words come from the window's copy of the schedules (schedule/schedules.ts).
import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import type { CoreClient } from '../api';
import { failedRunIds } from '../digest/digest';
import { nameOf, useScheduleList, type Schedule } from '../schedule/schedules';
import { agentState, type Session } from '../types';
import type { Card, Snapshot } from './model';

/** A notice can come a moment after the change of the list that announces it, and a read can be lost. */
const AGAIN_MS = 15_000;
/** So long a question may take; then the next one may go. */
const ANSWER_MS = 10_000;

// One collection for the window: the Board and the count on its icon read it, and the icon is there without a Board.
let open: Card[] = [];
const subs = new Set<() => void>();
const publish = (runs: Card[]) => ((open = runs), subs.forEach((f) => f()));
export const openRuns = () => open;
/** The cards of the failed runs that wait for the user. */
export const useOpenRuns = () => useSyncExternalStore((f) => (subs.add(f), () => void subs.delete(f)), openRuns);

/** The core's word for a run that waits for memory and then starts by itself (pressure.rs WAITING_SCHEDULE). */
const WAITS = 'waiting for memory';
/** Held for low memory. The core calls that no failure and leaves it out of the digest, but the run did not happen. */
const isHeldRun = (s: Schedule) => s.last?.result === 'held' && s.last.reason !== WAITS;
const unrun = (s: Schedule) => s.last?.result === 'failed' || isHeldRun(s);
/** Everything of a schedule that an answer changes: a run, a pause, an edit. A newer failure is no answer: when the core
 *  refuses "Run again", the card stays, and the open detail keeps the reason. */
const stateOf = (s: Schedule) => JSON.stringify(unrun(s) ? { ...s, last: undefined, earlier: undefined, next_ms: undefined } : s);

/** Keeps the collection, once in a window. The digest is read only while a schedule's last run failed. */
export function useFailedRuns(core: CoreClient) {
  const list = useScheduleList();
  const now = useRef(list);
  now.current = list;
  /** The schedules whose notice waits, each as it was then. */
  const [waiting, setWaiting] = useState<Map<string, string>>(new Map());
  const failed = !!list?.some((s) => s.last?.result === 'failed');
  /** One question at a time. `again`: the list changed meanwhile, so another one follows. */
  const asking = useRef<{ on: symbol | null; again: boolean }>({ on: null, again: false });
  const read = useCallback(() => {
    const q = asking.current;
    if (q.on || document.visibilityState !== 'visible') return;
    const mine = Symbol();
    Object.assign(q, { on: mine, again: false });
    const about = now.current;
    /** No `ids`: refused or without an answer in time, and the next read tries again. */
    const end = (ids?: string[]) => {
      if (q.on !== mine) return; // too late: this question ended already
      clearTimeout(timer);
      q.on = null;
      // An answer says nothing about a list that came after its question.
      if (ids && about === now.current) setWaiting((w) => new Map((about ?? []).filter((s) => ids.includes(s.id) || (isHeldRun(s) && w.get(s.id) === stateOf(s))).map((s) => [s.id, stateOf(s)])));
      if (q.again) read();
    };
    const timer = setTimeout(() => end(), ANSWER_MS);
    void failedRunIds(core).then(end, () => end());
  }, [core]);
  useEffect(() => {
    // A schedule that changed was answered, also when it is later again as it was: only a new answer brings its run back.
    const same = new Set((list ?? []).map(stateOf));
    setWaiting((w) => {
      const kept = [...w].filter(([, was]) => same.has(was));
      return kept.length === w.size ? w : new Map(kept);
    });
    if (!failed) return;
    asking.current.again = asking.current.on !== null;
    read();
    const timer = setInterval(read, AGAIN_MS);
    return () => clearInterval(timer);
  }, [read, failed, list]);
  const runs = useMemo(
    () =>
      (list ?? []).flatMap((s): Card[] =>
        s.last && unrun(s) && waiting.get(s.id) === stateOf(s)
          ? [{ id: s.id, source: 'run', title: nameOf(s), note: s.last.reason ?? '', session_id: s.last.session ?? null, project: s.run.project, column: '', state: 'needs_decision', stale: false, updated_at: s.last.at }]
          : [],
      ),
    [list, waiting],
  );
  useEffect(() => publish(runs), [runs]);
  useEffect(() => () => publish([]), []);
}

/** The board with these runs on it. The ended session of a run is the same run, so its own card stays away meanwhile; a
 *  session that still lives (a teammate's seat) has other work to show. */
export function withRuns(snap: Snapshot, runs: Card[], sessionOf: (c: Card) => Session | undefined): Snapshot {
  if (!runs.length) return snap;
  const same = (c: Card) => {
    const s = c.source === 'session' && runs.some((r) => r.session_id === c.session_id) ? sessionOf(c) : undefined;
    return !!s && agentState(s) !== 'running';
  };
  return { ...snap, cards: [...snap.cards.filter((c) => !same(c)), ...runs] };
}
