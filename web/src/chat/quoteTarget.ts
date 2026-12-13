// Which session a quote from `root`'s files goes to. Pure, so the rule is tested without a window.
import { agentState, type Session } from '../types';

/** The session in front, else (a file tab is in front, which has no composer) `root` itself. Null when that one takes no
 *  words (`composes`, a shell, an ended agent), or works in another folder or on another machine: there the relative path
 *  would name a different file. */
export function quoteTarget(sessions: Session[], current: Session | null, root: string, composes: (s: Session) => boolean): string | null {
  const from = sessions.find((s) => s.id === root);
  const to = current ?? from;
  if (!from || !to || to.kind === 'shell' || agentState(to) !== 'running' || !composes(to)) return null;
  return to.cwd === from.cwd && to.machine === from.machine ? to.id : null;
}
