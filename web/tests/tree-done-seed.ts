// Sessions that ended before the window opened, for the done bars and their popover (tree-done-1022.spec.ts, and the
// themes sweep).
import { expect } from './fixtures';

export type Snap = { id: string; label: string; state: string; agent_ended?: boolean };
export const snap = (core: { cli: (...a: string[]) => { sessions?: unknown } }) => core.cli('snapshot', '--json').sessions as Snap[];
/** Shells that end at once; returns when the core has seen them end, so the window counts them as finished before it opened. */
export async function ended(core: { shell: (p: string, l: string, prog?: string) => { id: string }; cli: (...a: string[]) => { sessions?: unknown } }, dir: string, ...labels: string[]) {
  const ids = labels.map((l) => core.shell(dir, l, '/usr/bin/true').id);
  await expect.poll(() => snap(core).filter((s) => ids.includes(s.id) && s.state === 'exited').length).toBe(ids.length);
}
