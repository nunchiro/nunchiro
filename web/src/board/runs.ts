// A failed scheduled run as a card of the watch view. The core keeps one notice per failed schedule until the user runs it
// again, pauses, edits or removes it (the digest's `failed_runs`); the card stands for that notice, wherever it is
// answered. Its words come from the window's copy of the schedules (schedule/schedules.ts).
import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import type { CoreClient } from '../api';
import { useDigestReader } from '../lead/homeDigest';
import { nameOf, useScheduleList, type Schedule } from '../schedule/schedules';
import { agentState, type Decision, type Session } from '../types';
import type { Card, Snapshot } from './model';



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

/** The rail keeps failed runs and project rows current from the same answer. */
export function useFailedRuns(core: CoreClient, sessions: Session[], owner: Decision[]) {
  const list = useScheduleList();
  const answer = useDigestReader(core, sessions, owner);
  const [waiting, setWaiting] = useState<Map<string, string>>(new Map());
  useEffect(() => {
    const same = new Set((list ?? []).map(stateOf));
    const ids = answer && answer.list === list ? new Set(answer.digest.failed.map((f) => f.schedule)) : null;
    setWaiting((w) => {
      if (!ids) {
        const kept = [...w].filter(([, was]) => same.has(was));
        return kept.length === w.size ? w : new Map(kept);
      }
      return new Map((list ?? []).filter((s) => ids.has(s.id) || (isHeldRun(s) && w.get(s.id) === stateOf(s))).map((s) => [s.id, stateOf(s)]));
    });
  }, [list, answer]);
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
