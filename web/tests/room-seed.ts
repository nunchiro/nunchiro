// A project's room with three shell seats that act through the CLI with their own token (room-panel-571c.spec.ts, and
// the themes sweep).
import { expect, nunchiro, type Core } from './fixtures';

/** A shell session that prints its token, started by the session with `token` (its parent), or by the owner. */
async function seat(core: Core, project: string, label: string, token?: string) {
  const env = token ? { ...core.env, NUNCHIRO_TOKEN: token } : core.env;
  const args = ['session', 'start', '--kind', 'shell', '--project', project, '--label', label, '--', '/bin/sh', '-c', 'printf "TOKEN:%s\\n" "$NUNCHIRO_TOKEN"; exec cat'];
  const id = (JSON.parse(nunchiro(env, args)).session as { id: string }).id;
  let own = '';
  await expect.poll(() => (own = /TOKEN:(\S+)/.exec(core.read(id))?.[1] ?? '')).not.toBe('');
  return { id, token: own };
}
export const as = (core: Core, who: { token: string }, ...args: string[]) => nunchiro({ ...core.env, NUNCHIRO_TOKEN: who.token }, ['agent', ...args]);

export async function room(core: Core) {
  const project = core.project('room');
  const lead = await seat(core, project, 'lead');
  const worker = await seat(core, project, 'worker', lead.token);
  const rev = await seat(core, project, 'rev', lead.token);
  return { project, lead, worker, rev };
}
