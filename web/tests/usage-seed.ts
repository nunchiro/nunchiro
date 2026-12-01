// The record Claude's status line leaves for the usage block (usage-block-1036.spec.ts, and the themes sweep).
import fs from 'node:fs';
import path from 'node:path';
import type { Core } from './fixtures';

export const now = () => Math.floor(Date.now() / 1000);

/** The record a status line left: 37 % of the 5 h window used, 82 % of the week, made `ago` seconds back. */
export function record(core: Core, ago: number) {
  const told = { at: now() - ago, session: { left_pct: 63, resets_at: now() + 3 * 3600 }, weekly: { left_pct: 18, resets_at: now() + 2 * 86_400 } };
  fs.writeFileSync(path.join(core.home, 'claude-limits.json'), JSON.stringify({ own: told }), { mode: 0o600 });
}
