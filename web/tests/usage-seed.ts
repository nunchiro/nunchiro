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

/** `pct` % of a window used, resetting in `secs` seconds (two minutes more, so a unit boundary is not crossed). */
export const used = (pct: number, secs: number) => ({ left_pct: 100 - pct, resets_at: now() + secs + 120 });

/** A Claude record with the windows a test names (`extra`: the model windows), made `ago` seconds back. */
export function told(core: Core, windows: { session?: object; weekly?: object; extra?: Record<string, object> }, ago = 30) {
  fs.writeFileSync(path.join(core.home, 'claude-limits.json'), JSON.stringify({ own: { at: now() - ago, ...windows } }), { mode: 0o600 });
}

/** One Antigravity bucket as the core keeps it: `pct` % used. */
export const bucket = (window: '5h' | 'weekly', pct: number, secs: number, disabled = false) => ({ id: window, window, left_pct: 100 - pct, resets_at: now() + secs + 120, ...(disabled ? { disabled } : {}) });
export const GEMINI = 'Gemini Models';
export const THIRD = 'Claude and GPT models';

/** The Antigravity snapshot the core kept, made `ago` seconds back: group name to buckets. */
export function agyKept(core: Core, groups: Record<string, object[]>, ago = 30) {
  const limits = { updated_at: now() - ago, groups: Object.entries(groups).map(([name, buckets]) => ({ name, buckets })) };
  fs.writeFileSync(path.join(core.home, 'antigravity-limits.json'), JSON.stringify(limits), { mode: 0o600 });
}

/** One Codex record: `session` % of the 5 h window used (resets in 3 h), `weekly` % of the week (resets in 2 days). */
export function codexRecord(core: Core, session: number, weekly?: number) {
  const day = new Date();
  const dir = path.join(core.home, 'codex-home/sessions', String(day.getUTCFullYear()), String(day.getUTCMonth() + 1).padStart(2, '0'), String(day.getUTCDate()).padStart(2, '0'));
  fs.mkdirSync(dir, { recursive: true });
  const at = new Date(Date.now() - 3_600_000).toISOString().replace(/\.\d+Z$/, '.000Z');
  const rate = { primary: { used_percent: session, window_minutes: 300, resets_at: now() + 3 * 3600 }, ...(weekly === undefined ? {} : { secondary: { used_percent: weekly, window_minutes: 10080, resets_at: now() + 2 * 86_400 } }) };
  const rows = [
    { timestamp: at, type: 'session_meta', payload: { id: 'cx-1', cwd: core.project('demo') } },
    { timestamp: at, type: 'event_msg', payload: { type: 'token_count', info: { total_token_usage: { total_tokens: 10 }, last_token_usage: { input_tokens: 5, cached_input_tokens: 0, output_tokens: 5 } }, rate_limits: rate } },
  ];
  fs.writeFileSync(path.join(dir, 'r.jsonl'), rows.map((r) => JSON.stringify(r)).join('\n') + '\n');
}
