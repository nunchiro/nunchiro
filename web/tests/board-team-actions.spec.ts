import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test, type Core } from './fixtures';
import { busyShell, openBoard, overlay } from './fixtures/board/coord';

const card = (app: Page, title: string) => app.locator('.board .wcard').filter({ has: app.locator('.wtt', { hasText: new RegExp(`^${title}$`) }) });
const detail = (app: Page) => app.getByRole('complementary', { name: 'Card detail' });

function writeTasks(core: Core, place: string, tasks: object[]) {
  fs.writeFileSync(path.join(core.home, 'ledger.json'), JSON.stringify({ version: 1, next: 9, tasks: tasks.map((t) => ({ place, updated: Date.now(), ...t })) }));
}

test.beforeEach(async ({ app }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
});

test('wait_for_menu_in_board_detail: sets dependency and Escape closes menu only', async ({ app, core }) => {
  const dir = core.project('demo');
  const now = Date.now();
  writeTasks(core, dir, [
    { id: 't1', title: 'Base schema', created: now - 20_000 },
    { id: 't2', title: 'Build endpoint', created: now - 10_000 },
  ]);
  await openBoard(app, core);
  await card(app, 'Build endpoint').click();
  const d = detail(app);
  const waitBtn = d.getByRole('button', { name: 'Wait for…' });
  await expect(waitBtn).toBeVisible();
  await waitBtn.click();
  const menu = d.getByRole('menu');
  await expect(menu).toBeVisible();
  await expect(menu.getByRole('menuitemcheckbox', { name: /Build endpoint/ })).toBeDisabled();
  const baseItem = menu.getByRole('menuitemcheckbox', { name: /Base schema/ });
  await expect(baseItem).toHaveAttribute('aria-checked', 'false');
  await baseItem.click();
  await expect(baseItem).toHaveAttribute('aria-checked', 'true');
  // Escape closes only the Wait for menu and restores focus to the trigger button.
  await app.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(d).toBeVisible();
  await expect(waitBtn).toBeFocused();
  await expect(d.getByRole('button', { name: 'Start anyway' })).toBeVisible();
});

test('mac_queue_run_now_in_board_detail: shows queue line and sends mac_run_now', async ({ app, core }) => {
  const dir = core.project('demo');
  const w = busyShell(core, dir, 'worker');
  const now = Date.now();
  writeTasks(core, dir, [
    { id: 't1', title: 'Heavy build', created: now - 10_000, seats: [{ session: w.id, name: 'worker', role: 'builder', writes: true, at: now }] },
  ]);
  const ran: string[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg !== 'string') return server.send(msg);
      const r = JSON.parse(msg);
      if (r.request?.op === 'mac_run_now') {
        ran.push(String(r.request.id));
        return ws.send(JSON.stringify({ id: r.id, response: { Ok: { type: 'ok' } } }));
      }
      server.send(msg);
    });
    server.onMessage((msg) => {
      if (typeof msg !== 'string') return ws.send(msg);
      const data = JSON.parse(msg);
      const patch = (s: { id?: string; attention?: Record<string, unknown> }) => (s.id === w.id && s.attention ? { ...s, attention: { ...s.attention, mac_wait: 2 } } : s);
      if (data.event === 'snapshot') data.sessions = data.sessions.map(patch);
      ws.send(JSON.stringify(data));
    });
  });
  await openBoard(app, core);
  await card(app, 'Heavy build').click();
  const d = detail(app);
  await expect(d.locator('.wd-now')).toContainText('Waiting for the Mac · 1 ahead');
  await d.getByRole('button', { name: 'Run now' }).click();
  await expect.poll(() => ran).toEqual([w.id]);
});

test('dropped_blocker_actions_in_board_detail: Stop waiting and Drop this task both work', async ({ app, core }) => {
  const dir = core.project('demo');
  const now = Date.now();
  writeTasks(core, dir, [
    { id: 't1', title: 'Old spike', created: now - 30_000, closed: { at: now - 5_000, how: 'dropped' } },
    { id: 't2', title: 'Keep going', created: now - 20_000, after: ['t1'] },
    { id: 't3', title: 'Drop me too', created: now - 10_000, after: ['t1'] },
  ]);
  await openBoard(app, core);
  await card(app, 'Keep going').click();
  const d = detail(app);
  await expect(d.locator('.wd-now')).toContainText('Old spike');
  await d.getByRole('button', { name: 'Stop waiting' }).click();
  await expect(d.getByRole('button', { name: 'Stop waiting' })).toHaveCount(0);

  await card(app, 'Drop me too').click();
  await d.getByRole('button', { name: 'Drop this task' }).click();
  await expect(d.getByRole('button', { name: 'Drop this task' })).toHaveCount(0);
});

test('worktree_take_back_in_runtime_fold: calls worktree team with empty lead', async ({ app, core }) => {
  const dir = core.project('demo');
  const paths = ['a', 'b', 'gone', 'other'].map(p => path.join(dir, p));
  const now = Date.now();
  writeTasks(core, dir, [{ id: 't1', title: 'Held folder', created: now - 10_000, lead: 'lead-1', worktrees: paths }]);
  const calls: string[] = [];
  const rows = paths.map((p, i) => ({ project: i === 3 ? '/elsewhere' : dir, path: p, branch: 'feat', missing: i === 2, team: 'lead-1' }));
  let busy = false;
  let refreshed = false;
  await overlay(app, {
    forward: { task: r => (refreshed ||= r.operation === 'list' && calls.length === 2, r) },
    ops: {
      worktree: async r => {
        if (r.operation === 'team') {
          calls.push(busy || r.label !== '' ? 'invalid' : String(r.path));
          busy = true;
          await new Promise(resolve => setTimeout(resolve, 50));
          rows.find(row => row.path === r.path)!.team = '';
          busy = false;
        }
        return { type: 'worktree', worktrees: rows };
      },
    },
  });
  await openBoard(app, core);
  await card(app, 'Held folder').click();
  const d = detail(app);
  await d.locator('.wd-runtime > summary').click();
  const takeBack = d.getByRole('button', { name: 'Take back' });
  await expect(takeBack).toBeVisible();
  await takeBack.click();
  await expect.poll(() => refreshed || calls.length > 2).toBe(true);
  expect(calls).toEqual(paths.slice(0, 2));
  await expect(takeBack).toHaveCount(0);
});
