// The line "No session · N": the worktree folders of this Mac that show no session, each in one group. Pure.
import { within, type ListedWorktree, type Worktree, type WorktreeFact } from '../tree';
import type { Session } from '../types';
import { ended } from './finished';

const DAY = 24 * 60 * 60_000;
export type Place = 'finished' | 'dirty' | 'unmerged' | 'same';

/** The folder's group; `row`: it has a row of its own; nothing: gone from the disk. Without a count (`ahead`: an
 *  older core, or git could not say) a folder with no session keeps its row, and one whose sessions ended is not proved merged. */
export function placeOf(l: ListedWorktree, fact: WorktreeFact | undefined, hadSession: boolean, now: number): Place | 'row' | undefined {
  if (l.missing) return undefined;
  if (!l.facts) return 'row'; // it cannot be read: never out of sight
  const { ahead, uncommitted, made_at } = l.facts;
  if (fact?.pr?.state === 'checks_fail' || (!hadSession && made_at !== undefined && now - made_at < DAY)) return 'row';
  if (fact?.merged) return 'finished';
  if (!hadSession && ahead === undefined) return 'row';
  return uncommitted ? 'dirty' : ahead === 0 ? 'same' : 'unmerged';
}

/** A project's folders for the line, and those that keep a row though their sessions ended (`over`). `just`: a session
 *  of the folder still shows as just finished. */
export function noSession(listed: ListedWorktree[], facts: ReadonlyMap<string, WorktreeFact>, worktrees: Worktree[], sessions: Session[], over: ReadonlySet<Worktree>, just: (s: Session) => boolean, now: number) {
  const line = new Map<string, Place>();
  const rows = new Set<Worktree>();
  for (const l of listed) {
    const w = worktrees.find((x) => x.path === l.path && !x.sessions[0]?.machine);
    const place = placeOf(l, facts.get(l.path), !!w?.sessions.length, now);
    if (place === 'row') w && rows.add(w);
    else if (place === 'finished') line.set(l.path, place);
    else if (place && !w?.sessions.some(just) && (w?.sessions.length ? over.has(w) : !sessions.some((s) => !s.machine && within(s.cwd, l.path) && !ended(s)))) line.set(l.path, place);
  }
  return { line, rows };
}
