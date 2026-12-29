// Which Mac holds a session, and with it the session's artifact folder. App.tsx tells it each list of sessions; a card or
// a chat image that asks through `useMac` draws again when the answer changes.
import { useSyncExternalStore } from 'react';
import type { Session } from '../types';

/** Session id to its Mac: '' is this one. A session that left the list keeps its last answer. */
const macs = new Map<string, string>();
const subs = new Set<() => void>();

export function noteMacs(sessions: Session[]) {
  const changed = sessions.filter((s) => macOf(s.id) !== (s.machine ?? ''));
  for (const s of changed) macs.set(s.id, s.machine ?? '');
  if (changed.length) subs.forEach((f) => f());
}

/** '' for this Mac, the name of another one, or undefined while no list named the session. Without a session (a file tab, an
 *  imported chat): this Mac. */
export const macOf = (session?: string): string | undefined => (session ? macs.get(session) : '');
export const useMac = (session?: string) => useSyncExternalStore((f) => (subs.add(f), () => void subs.delete(f)), () => macOf(session));
