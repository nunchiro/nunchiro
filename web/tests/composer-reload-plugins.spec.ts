// `/reload-plugins` in the composer's `/` menu: a Claude seat that is neither Home-locked nor read-only has it; no other
// seat does, not even through a project file of the same name.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import type { Session } from '../src/types';
import { expect, openChat, test } from './fixtures/chat/harness';

/** Changes the one session in each snapshot, as a core would send another kind of seat. */
async function as(page: Page, patch: Partial<Session>) {
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      const frame = typeof m === 'string' ? (JSON.parse(m) as { event?: string; sessions?: Session[] }) : null;
      if (frame?.event === 'snapshot' && frame.sessions?.length) return ws.send(JSON.stringify({ ...frame, sessions: frame.sessions.map((s) => ({ ...s, ...patch })) }));
      ws.send(m);
    });
  });
}

const box = (page: Page) => page.locator('.cbox textarea:not(.hoff-edit)').first();
const menu = (page: Page) => page.getByRole('listbox', { name: 'Commands and skills' });
const reload = (page: Page) => menu(page).getByRole('option', { name: /^\/reload-plugins/ });

const SEATS: [string, Partial<Session>, boolean][] = [
  ['claude', {}, true],
  ['claude Home-locked', { home_lock: true }, false],
  ['claude read-only', { read_only: true }, false],
  ['codex', { kind: 'codex' }, false],
];
for (const [seat, patch, offered] of SEATS) {
  test(`reload_plugins: ${seat} ${offered ? 'is offered it' : 'is not offered it'}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('alpha');
    // A project command of the same name must not bring it back where it is not offered.
    if (!offered) {
      const commands = path.join(chatCore.project('alpha'), '.claude/commands');
      fs.mkdirSync(commands, { recursive: true });
      fs.writeFileSync(path.join(commands, 'reload-plugins.md'), '# mine\n');
    }
    await as(page, patch);
    await openChat(page, s.id);
    await box(page).click();
    await box(page).pressSequentially('/re');
    await expect(menu(page).getByRole('option', { name: /^\/review/ })).toBeVisible();
    await expect(reload(page)).toHaveCount(offered ? 1 : 0);
    if (offered) {
      await expect(reload(page)).toContainText('Load plugin changes');
      await box(page).pressSequentially('load-p');
      await box(page).press('Enter');
      await expect(box(page)).toHaveValue('/reload-plugins ');
    }
  });
}

// An ACP seat (Antigravity is one) has no `/` menu at all, and a shell has no composer menu.
test('reload_plugins: an Antigravity seat has no slash menu to offer it', async ({ page, chatCore }) => {
  const s = chatCore.chat('alpha');
  await as(page, { kind: 'acp', acp_agent: 'antigravity' });
  await openChat(page, s.id);
  await expect(page.getByRole('button', { name: 'Mention a file' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Commands and skills', exact: true })).toHaveCount(0);
  await box(page).click();
  await box(page).pressSequentially('/reload');
  await expect(menu(page)).toHaveCount(0);
});
