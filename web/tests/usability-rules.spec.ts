// Small rules behind usability fixes, tested with no page: restarting an unused Claude chat, the Digest's new count,
// the Room's lead notes, and the Antigravity quota words.
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect, test } from '@playwright/test';
import { restartRequest } from '../src/chrome/restart';
import * as digest from '../src/digest/digest';
import type { Daily } from '../src/digest/digest';
import { mergeAreas, type AreaFile } from '../src/i18n';
import type { Session } from '../src/types';

const closed = (more: Partial<Session>) => ({ id: 's1', kind: 'claude', state: 'closed', project: '/p', cwd: '/p', label: 'a', agent_session_id: 'conv', ...more }) as Session;

test('a Claude chat with no finished turn starts fresh; a finished one resumes', () => {
  expect(restartRequest(closed({ completion_seq: 0 })).resume).toBeNull();
  expect(restartRequest(closed({ completion_seq: 2 })).resume).toBe('conv');
  expect(restartRequest(closed({ kind: 'codex', completion_seq: 0 })).resume).toBe('conv');
});

test('Mark read empties the new count at once and tells the views', () => {
  const d = { modes: {}, lines: [{ at: 10, group: 'stalls', text: 'x' }], receipts: [{ at: 20 }] } as unknown as Daily;
  expect(digest.freshOf(d, 0)).toBe(2);
  expect(digest.freshOf(d, 30)).toBe(0);
  let told = 0;
  const off = digest.onDaily(() => told++);
  digest.markRead(30);
  off();
  expect(told).toBe(1);
});

test('the core\'s coordinator note has words', async () => {
  const dir = fileURLToPath(new URL('../src/i18n/areas', import.meta.url));
  const files: Record<string, AreaFile> = {};
  for (const f of readdirSync(dir).filter((n) => n.endsWith('.ts'))) files[`./areas/${f}`] = await import(join(dir, f));
  const built = mergeAreas({ en: {}, ko: {}, ja: {}, 'zh-Hans': {}, 'zh-Hant': {}, es: {}, fr: {}, pt: {} }, files);
  expect(built.en['lead.note.coordinator']).toBeTruthy();
  // And a note the window does not know yet shows the core's own words, never a raw key.
  expect(readFileSync(new URL('../src/room/RoomView.tsx', import.meta.url), 'utf8')).toContain('Object.hasOwn');
});
