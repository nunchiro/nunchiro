// Ticket 259: a new worktree's agent starts only once its setup scripts let it. One wait for every create-then-start path
// (the tree's create card and +, the New session window, the PR dialog's issue start).
import { CoreRefusal, type CoreClient } from '../api';
import type { SetupStatus } from '../approval/types';

const SETUP_POLL_MS = 1000;
const SETUP_WAIT_MS = 30 * 60_000;

/** True once the setup scripts of `path` let an agent start; false after `left()` when they wait on the owner or run past
 *  30 minutes, or false at once when `cancelled`. */
export async function setupGate(core: Pick<CoreClient, 'request'>, path: string, left: () => void, cancelled?: () => boolean): Promise<boolean> {
  const until = Date.now() + SETUP_WAIT_MS;
  for (;;) {
    if (cancelled?.()) return false;
    // An older core or a folder it does not know: nothing to wait for.
    const agent = await core.request({ op: 'setup_status', path }).then((r) => (r as { status: SetupStatus }).status.agent, () => 'start' as const);
    if (agent === 'start') return true;
    if (agent === 'user' || Date.now() > until) return (left(), false);
    await new Promise((r) => window.setTimeout(r, SETUP_POLL_MS));
  }
}

/** A new worktree of `project` with the core's own name and base: its path. */
export async function makeWorktree(core: CoreClient, project: string) {
  const r = await core.worktree({ operation: 'create', project, from: '', branch: null, base: '' });
  const at = r.worktrees?.at(-1)?.path;
  if (!at) throw new CoreRefusal('worktree create returned no worktree');
  return at;
}
