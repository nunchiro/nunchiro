// The week of lessons of each project, as the core pushes it to its own window (`lesson_weeks`, ledger/lessons.rs `WeekCard`).
import { useSyncExternalStore } from 'react';
import { basename } from '../tree';
import type { Decision } from '../types';

export interface WeekLesson {
  id: string;
  /** Each press names this number; the core gives a new one with each answer. */
  no: number;
  state: 'waits' | 'kept' | 'not_kept';
  text: string;
  task: string;
  title: string | null;
  role: string;
  /** The kind of agent that proposed it. None: not known, or no agent. */
  agent: 'claude' | 'codex' | 'antigravity' | 'other' | null;
  at: number;
  evidence: string | null;
  /** The agent's own words for the user, whole or not there; then "Why?" shows them and not the evidence. */
  explain?: { happened: string; keep: string; leave: string };
  outside: 'none' | 'tool' | 'web' | 'mail' | 'not_known';
  cites: string | null;
  /** The cited file was not there at the core's last look. */
  missing: boolean;
  /** Undo leaves the note. */
  note_stays: boolean;
}
export interface Week {
  project: string;
  made: number;
  lessons: WeekLesson[];
  /** All that wait in the project, those of the week too. */
  waiting: number;
  full: boolean;
}

let weeks: Week[] = [];
const subs = new Set<() => void>();
/** Keeps the weeks, and answers one owner item for each week that waits: a finished week is no item, so nothing counts it.
 *  `owner` is no session, as on the core's own cards; an empty one would put the dot on the Board's icon too. */
export function setWeeks(next: Week[]): Decision[] {
  if (JSON.stringify(next) !== JSON.stringify(weeks)) (weeks = next), subs.forEach((f) => f());
  return weeks.flatMap(({ project, made, lessons }) => {
    const n = lessons.filter((l) => l.state === 'waits').length;
    const text = `${n} ${n === 1 ? 'lesson waits' : 'lessons wait'} for ${basename(project)}`;
    return n ? [{ id: `lessons:${project}`, session_id: 'owner', scope: 'owner', kind: 'owner', text, choices: [], observed_at: made, actionable: true, owner: { type: 'lessons', place: project } }] : [];
  });
}
export const useWeeks = () => useSyncExternalStore((f) => (subs.add(f), () => void subs.delete(f)), () => weeks);
