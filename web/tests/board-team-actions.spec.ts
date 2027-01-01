import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { busyShell, openBoard, overlay, seed } from './fixtures/board/coord';

import { mates, openSeat } from './leader-990';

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

test('Board navigation: Home is not leaderless, remote card never reads local room, stale room tab clears, Home room opens, and unlaned broken/no-Lead projects show compact rows', async ({ app, core }) => {
  const alpha = core.project('alpha');
  const beta = core.project('beta');
  const quiet = core.project('quiet');
  const homeDir = path.join(core.home, 'team', 'home');
  fs.mkdirSync(homeDir, { recursive: true });
  const realHome = fs.realpathSync(homeDir);
  const aShell = core.shell(alpha, 'a1');
  const remote = core.shell(alpha, 'RemoteWork');
  for (const project of [beta, quiet]) core.windowAsk({ op: 'tree_edit', edit: { op: 'add', project, added: true } });
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'lead-alpha', name: 'AlphaLead', project: alpha, lead: true },
    { id: 'lead-quiet', name: 'QuietLead', project: quiet, lead: true },
  ]);
  await app.addInitScript((other) => {
    localStorage.setItem('nunchiro.window.v1', JSON.stringify({ tabs: [], active: `room:${other}`, project: null }));
  }, beta);
  const roomReads: string[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'room_read') roomReads.push(String(f.request.project ?? ''));
      if (f?.request?.op === 'task' && f.request.operation === 'digest') {
        return ws.send(JSON.stringify({ id: f.id, response: { Ok: { type: 'digest', projects: [
          { project: alpha, lead: 'lead-alpha', lead_state: 'missing', open: 0, needs: 0, working: 0, at: Date.now(), line: '', merged: 0, decisions: 0 },
          { project: beta, open: 0, needs: 0, working: 0, at: Date.now(), line: '', merged: 0, decisions: 0 },
          { project: quiet, lead: 'lead-quiet', open: 0, needs: 0, working: 0, at: Date.now(), line: '', merged: 0, decisions: 0 },
        ] } } }));
      }
      server.send(m);
    });
    server.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.event === 'snapshot') {
        for (const s of f.sessions) if (s.id === remote.id) s.machine = 'mac-mini';
      }
      if (f?.response?.Ok?.type === 'board_snapshot' && Array.isArray(f.response.Ok.board?.cards)) {
        for (const c of f.response.Ok.board.cards) if (c.id === 'm-rem') c.project = alpha;
      }
      ws.send(f ? JSON.stringify(f) : m);
    });
  });
  seed(core, [{ id: 'm-rem', title: 'Remote card', column: 'working', session_id: remote.id }]);
  await openWindow(app, {}, core);
  await expect(app.locator(`.tab[data-tab="${aShell.id}"]`)).toHaveAttribute('aria-selected', 'true');

  await openSeat(app, core, 'Chief');
  await app.locator('.shead [data-team-chip]').click();
  const board = app.locator('.board');
  await expect(board).toBeVisible();
  await expect(board.locator(`[data-add-leader="${realHome}"]`)).toHaveCount(0);
  await expect(board.locator(`[data-lead-row="${alpha}"] [data-broken-lead="${alpha}"]`)).toBeVisible();
  await expect(board.locator(`[data-lead-row="${beta}"] [data-add-leader="${beta}"]`)).toBeVisible();
  await expect(board.locator(`[data-lead-row="${quiet}"]`)).toHaveCount(0);
  await board.locator('.road-tool', { hasText: /^Conversation/ }).click();
  await expect(board.locator('.road-panel[data-panel-kind="conv"] .room')).toBeVisible();
  await expect.poll(() => roomReads).toContain(realHome);
  roomReads.length = 0;
  await card(app, 'Remote card').click();
  await detail(app).getByRole('tab', { name: 'Conversation' }).click();
  await expect(detail(app).getByRole('tabpanel', { name: 'Conversation' })).toContainText('No messages yet');
  expect(roomReads).not.toContain(alpha);
});

test('Board navigation: cardless ask count opens Decisions, TeamChip clears search and Columns keeps lead strip, WaitFor shows Gate and locks while saving, roadmap PR click skips drag, Esc over PrDialog keeps detail open', async ({ app, core }) => {
  const alpha = core.project('alpha');
  const beta = core.project('beta');
  const w = core.shell(alpha, 'alice');
  core.shell(beta, 'b1');
  mates(core, [
    { id: 'lead-a', name: 'LeadA', project: alpha, lead: true },
    { id: 'lead-b', name: 'LeadB', project: beta, lead: true },
  ]);
  const now = Date.now();
  writeTasks(core, alpha, [
    { id: 't1', title: 'Merge gated', created: now - 30_000, seats: [{ session: w.id, name: 'alice', role: 'builder', writes: true, at: now }], links: [{ kind: 'pr', repo: 'o/r', number: 77, seen: 'open', seen_at: now }] },
    { id: 't3', title: 'Another blocker', created: now - 50_000 },
    { id: 't2', title: 'Waits on merge', created: now - 20_000, after: ['t1'] },
  ]);
  const road = (...args: string[]) => core.cli('task', 'road', '--project', alpha, '--json', ...args);
  road('stage', 'add', 'Now');
  for (const id of ['t1', 't2']) road('link', id, 'Now');
  let holdAfter: (() => void) | null = null;
  let afterCount = 0;
  let boardSnaps = 0;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'board_snapshot') boardSnaps++;
      if (f?.request?.op === 'pr_view') {
        return ws.send(JSON.stringify({ id: f.id, response: { Ok: { type: 'pr_view', view: { number: 77, title: 'PR 77', body: '', url: 'https://github.com/o/r/pull/77', state: 'OPEN', draft: false, author: 'alice', head: 'abc', head_ref: 'f', base_ref: 'main', checks: 'pass', mergeable: 'MERGEABLE', review: '', additions: 1, deletions: 0, labels: [], reviewers: [], timeline: [], files: [], diff: '', diff_cut: false, failed: [] } } } }));
      }
      if (f?.request?.op === 'task' && f.request.operation === 'after') {
        afterCount++;
        if (afterCount === 1) { holdAfter = () => server.send(m); return; }
      }
      server.send(m);
    });
    server.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.event === 'snapshot') {
        f.owner_decisions = [
          ...(f.owner_decisions ?? []),
          { id: 'o-merge', session_id: '', scope: '', kind: 'owner', text: 'merge t1', choices: [], observed_at: now - 5_000, actionable: true, owner: { type: 'merge', task: 't1', title: 'Merge gated', place: alpha, revision: 'abc' } },
          { id: 'o-goal', session_id: '', scope: '', kind: 'owner', text: 'goal for alpha', choices: [], observed_at: now - 4_000, actionable: true, owner: { type: 'goal', from: 'Chief', place: alpha, lead: 'lead-a', text: 'Ship beta' } },
        ];
      }
      ws.send(f ? JSON.stringify(f) : m);
    });
  });
  await openWindow(app, {}, core);
  await openSeat(app, core, 'LeadA');
  await app.locator('.shead [data-team-chip]').click();
  const board = app.locator('.board');
  const asksBtn = board.locator('[data-board-asks]');
  await expect(asksBtn).toHaveText('1 needs you');
  await asksBtn.click();
  await expect(app.locator('.dw [data-goal]')).toBeVisible();
  await app.locator('.shead [data-team-chip]').click();
  await card(app, 'Waits on merge').click();
  const d = detail(app);
  await d.getByRole('button', { name: 'Wait for…' }).click();
  const menu = d.getByRole('menu');
  const t1Row = menu.getByRole('menuitemcheckbox', { name: /Merge gated/ });
  await expect(t1Row).toContainText('Gate');
  const other = menu.getByRole('menuitemcheckbox', { name: /Another blocker/ });
  await other.click();
  await expect(t1Row).toBeDisabled();
  (holdAfter as (() => void) | null)?.();
  await expect(t1Row).toBeEnabled();
  await app.keyboard.press('Escape');
  const snapsBefore = boardSnaps;
  await d.getByRole('button', { name: 'Start anyway' }).click();
  await expect.poll(() => boardSnaps).toBeGreaterThan(snapsBefore);
  await card(app, 'Merge gated').click();
  const prBtn = card(app, 'Merge gated').locator('button.wpr');
  await expect(board).toHaveAttribute('data-road', /expanded|small/);
  await prBtn.hover();
  const box = (await prBtn.boundingBox())!;
  await app.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await app.mouse.down();
  await app.mouse.move(box.x + box.width / 2 + 8, box.y + box.height / 2);
  await expect(board.locator('[data-road-dragging="true"]')).toHaveCount(0);
  await app.mouse.up();
  const prDlg = app.getByRole('dialog', { name: 'Pull request' });
  await expect(prDlg).toBeVisible();
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await app.keyboard.press('Escape');
  await expect(prDlg).toHaveCount(0);
  await expect(detail(app)).toBeVisible();
  await board.getByRole('textbox', { name: 'Search cards' }).fill('nonexistent-xyz');
  await app.getByRole('button', { name: 'Close Board' }).click();
  await openSeat(app, core, 'LeadB');
  await app.locator('.shead [data-team-chip]').click();
  await expect(board.getByRole('textbox', { name: 'Search cards' })).toHaveValue('');
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemradio', { name: 'View: columns' }).click();
  await expect(board.locator(`[data-lead-strip="${beta}"] [data-project-menu="${beta}"]`)).toBeVisible();
});
