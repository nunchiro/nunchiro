// A bot's memory as a bot's seat would leave it, and the way to its Memory tab (bot-memory.spec.ts, and the themes sweep).
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect } from './fixtures';
import { mates } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const MARK = '<!-- One fact per line: date, fact, (from: source). Change it with `nunchiro memory add` and `nunchiro memory forget`. -->';
export const dir = (core: Core) => path.join(core.home, 'team', 'bot-bom');

export function bom(core: Core) {
  mates(core, [{ id: 'bot-bom', name: 'Bom', job: 'Keeps your mail and calendar in order.' }]);
  fs.mkdirSync(path.join(dir(core), 'memory'), { recursive: true });
  const lines = [
    '- 2026-11-27 Never send a mail without an Outbox card. (from: you)',
    '- 2026-11-26 Weekly review is on Friday at 10:00. (from: a conversation)',
    '- 2026-11-25 Dana at Acme prefers meetings on Thursday. (from: mail)',
    '- 2026-11-24 Mail rules: see mail-rules.md (from: you)',
    '- 2026-11-20 Keep Monday mornings free for focus work. (from: a conversation)',
    '- 2026-11-19 Invoices go out on the first of the month. (from: you)',
    '- 2026-11-18 Sign mails as Kim. (from: you)',
  ];
  fs.writeFileSync(path.join(dir(core), 'MEMORY.md'), `# Memory\n${MARK}\n\n${lines.join('\n')}\n`);
  fs.writeFileSync(path.join(dir(core), 'SOUL.md'), 'I keep your mail tidy.\nI never send without your yes.\n');
  fs.writeFileSync(path.join(dir(core), 'memory', 'mail-rules.md'), '# mail-rules\n\n- 2026-11-24 Reply within a day. (from: you)\n');
  // The core's record of the lines it wrote (team/memory.rs `write_kept`); a line missing from it reads `(from: unknown)`.
  const record = (file: string, kept: string[]) => fs.writeFileSync(path.join(core.home, 'memory-state', 'bot-bom', file), JSON.stringify(kept.map((l) => crypto.createHash('sha256').update(l).digest('hex'))));
  fs.mkdirSync(path.join(core.home, 'memory-state', 'bot-bom'), { recursive: true });
  record('MEMORY.md.json', lines.filter((l) => !l.includes('Sign mails as Kim')));
  record('memory_mail-rules.md.json', ['- 2026-11-24 Reply within a day. (from: you)']);
}

export async function memoryTab(app: Page) {
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  const view = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots]');
  await view.locator('[data-bot="bot-bom"]').click();
  await expect(view.getByRole('tab', { name: 'Profile' })).toHaveAttribute('aria-selected', 'true');
  await view.getByRole('tab', { name: 'Memory' }).click();
  return view.locator('[data-bot-memory="bot-bom"]');
}
