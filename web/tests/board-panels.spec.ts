import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { defaultBars } from '../src/layout/bars';
import { KEY as SETTINGS_KEY } from '../src/settings';
import { expect, openWindow, test, type Core } from './fixtures';
import { busyShell, openBoard } from './fixtures/board/coord';

test.beforeEach(async ({ app }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
});

function daily(lines: object[], cards = 0) {
  const counts = { merged: lines.length, reviews: 0, passed: 0, schedules: 0, wrong: 0 };
  return { digest: { since: 0, modes: {}, shows: 'off', counts, lines, cards } };
}

async function intercept(app: Page, handle: (req: Record<string, unknown>) => Record<string, unknown> | undefined) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg !== 'string') return server.send(msg);
      const frame = JSON.parse(msg);
      const ok = frame.request && handle(frame.request);
      if (ok) return void ws.send(JSON.stringify({ id: frame.id, response: { Ok: ok } }));
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });
}

function setupStage(core: Core, name: string, stage: string, cardTitle: string) {
  const dir = core.project(name);
  expect(core.windowAsk({ op: 'tree_edit', edit: { op: 'add', project: dir, added: true } }).Ok).toBeTruthy();
  core.cli('task', 'road', '--project', dir, '--json', 'stage', 'add', stage);
  core.cli('task', 'road', '--project', dir, '--json', 'idea', 'add', cardTitle, stage);
  return dir;
}

test('draft_pinned_to_opened_project: half-written message stays pinned to its room when clicking another project card in All projects', async ({ app, core }) => {
  const orchard = setupStage(core, 'orchard', 'Harvest', 'Pick pears');
  const meadow = setupStage(core, 'meadow', 'Spring', 'Sow oats');
  const orchardLead = core.agent(orchard, 'Orchard Lead', 'never-trigger');
  const meadowLead = core.agent(meadow, 'Meadow Lead', 'never-trigger');
  expect(core.windowAsk({ op: 'tree_edit', edit: { op: 'pin', project: orchard, pinned: true } }).Ok).toBeTruthy();

  const sent: { project: string; to: string; body: string }[] = [];
  await intercept(app, (req) => {
    if (req.op === 'team_list') {
      return { teammates: [], home: path.join(core.home, 'home'), coordinators: { [orchard]: orchardLead.id, [meadow]: meadowLead.id } };
    }
    if (req.op === 'room_read') {
      return { messages: [], log: 1, pins: [], names: {}, delivery: {} };
    }
    if (req.op === 'room_send') {
      sent.push({ project: String(req.project ?? ''), to: String(req.to ?? ''), body: String(req.body ?? '') });
      return { ok: true };
    }
  });

  const board = await openBoard(app, core);
  await board.getByRole('button', { name: /^Conversation\b/ }).click();
  const panel = board.getByRole('region', { name: 'Conversation' });
  await expect(panel).toContainText('Conversation · orchard');

  const input = panel.getByRole('textbox', { name: 'Message' });
  await input.fill('Orchard draft note');

  await board.locator(`.wcol[data-lane="p:${meadow}"]`).getByRole('button', { name: 'Sow oats', exact: true }).click();
  await expect(panel).toContainText('Conversation · orchard');
  await expect(input).toHaveValue('Orchard draft note');

  await panel.getByRole('button', { name: 'Send', exact: true }).click();
  await expect.poll(() => sent).toEqual([{ project: orchard, to: orchardLead.id, body: 'Orchard draft note' }]);
});

for (const manual of [false, true]) test(`due_today_waits_for_free_moment_and_keeps_saved_project: ${manual ? "manual Board counts as shown" : "wait for Settings to close"}`, async ({ app, core }) => {
  const orchard = core.project('orchard');
  busyShell(core, orchard, 'Orchard work');
  const now = Date.now();

  const bars = { ...defaultBars(), active: { left: null, right: null } };
  await app.addInitScript(({ key, bars, dir }) => {
    localStorage.setItem(key, JSON.stringify({ version: 4, bars }));
    localStorage.setItem('nunchiro.board.v1', JSON.stringify({ project: dir, order: [] }));
  }, { key: SETTINGS_KEY, bars, dir: orchard });

  const pendingDaily: (() => void)[] = [];
  let release = false;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg !== 'string') return server.send(msg);
      const frame = JSON.parse(msg);
      if (frame.request?.op === 'task' && frame.request?.operation === 'daily') {
        const digest = {
          since: 0, modes: {}, shows: 'first', cards: 0,
          counts: { merged: 1, reviews: 0, passed: 0, schedules: 0, wrong: 0 },
          lines: [{ at: now - 60_000, group: 'merged', text: 'Waiting morning merge', place: orchard }],
        };
        const reply = () => ws.send(JSON.stringify({ id: frame.id, response: { Ok: { digest } } }));
        if (release) reply();
        else pendingDaily.push(reply);
        return;
      }
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });

  if (manual) await openBoard(app, core);
  else {
    await openWindow(app, {}, core);
    await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
    await expect(app.getByRole('dialog', { name: 'Settings' })).toBeVisible();
  }
  await expect(app.locator('[data-home]')).toHaveCount(0);
  await expect.poll(() => pendingDaily.length).toBeGreaterThan(0);
  release = true;
  for (const send of pendingDaily.splice(0)) send();
  if (manual) {
    await expect.poll(() => app.evaluate(() => localStorage.getItem('nunchiro.digest.opened') === new Date().toDateString())).toBe(true);
    await app.keyboard.press('Escape');
    await expect(app.locator('.board')).toHaveCount(0);
    return;
  }
  await expect(app.getByRole('dialog', { name: 'Settings' })).toBeVisible();
  await expect(app.locator('.board')).toHaveCount(0);

  await app.keyboard.press('Escape');
  const activity = app.locator('.board').getByRole('region', { name: 'Activity' });
  await expect(activity).toBeVisible();
  await expect(activity).toContainText('Waiting morning merge');

  const saved = await app.evaluate(() => JSON.parse(localStorage.getItem('nunchiro.board.v1') ?? '{}'));
  expect(saved.project).toBe(orchard);
  await app.getByRole('button', { name: 'Close Board' }).click();
  await expect(app.locator('.board')).toHaveCount(0);
  await app.reload();
  await expect(app.locator('header.title button.cmd')).toBeVisible();
  await expect(app.locator('.board')).toHaveCount(0);
});

test('remote_project_room_open_disabled: room.open is disabled for a remote Mac session', async ({ app, core }) => {
  const orchard = core.project('orchard');
  const local = busyShell(core, orchard, 'Orchard work');
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => server.send(msg));
    server.onMessage((msg) => {
      if (typeof msg !== 'string') return ws.send(msg);
      const frame = JSON.parse(msg);
      if (frame.event === 'snapshot' && Array.isArray(frame.sessions)) {
        const base = frame.sessions.find((s: { id: string }) => s.id === local.id);
        if (base) {
          frame.sessions = [
            ...frame.sessions,
            { ...base, id: 'far-s1', machine: 'peer', project: '/srv/far/barn', cwd: '/srv/far/barn', label: 'Remote work' },
          ];
          return void ws.send(JSON.stringify(frame));
        }
      }
      ws.send(msg);
    });
  });

  await openWindow(app, {}, core);
  await app.locator('.row.head[data-project-path="/srv/far/barn"] button.n').click();
  await expect(app.locator('.tab[data-tab="far-s1"]')).toBeVisible();
  await app.locator('.tab[data-tab="far-s1"]').click();

  await app.locator('header.title button.cmd').click();
  await app.locator('.palette input').fill('room');
  const opt = app.locator('.palette [data-command="room.open"]');
  await expect(opt).toHaveAttribute('aria-disabled', 'true');
  await opt.click({ force: true });
  await expect(app.locator('.board')).toHaveCount(0);
});

test('per_project_mark_read_honours_legacy_single_value: legacy read timestamp filters old lines and single-project Mark read leaves other projects unread', async ({ app, core }) => {
  const orchard = core.project('orchard');
  const meadow = core.project('meadow');
  busyShell(core, orchard, 'Orchard work');
  busyShell(core, meadow, 'Meadow work');
  const now = Date.now();
  const legacyCutoff = now - 90_000;

  await app.addInitScript((cutoff) => {
    localStorage.removeItem('nunchiro.test.board-mode');
    localStorage.setItem('nunchiro.digest.read', String(cutoff));
    localStorage.removeItem('nunchiro.digest.readBy');
  }, legacyCutoff);

  await intercept(app, (req) => {
    if (req.op === 'task' && req.operation === 'daily') return daily([
      { at: now - 120_000, group: 'merged', text: 'Old orchard line', place: orchard },
      { at: now - 30_000, group: 'merged', text: 'Fresh orchard line', place: orchard },
      { at: now - 40_000, group: 'merged', text: 'Meadow fresh 1', place: meadow },
      { at: now - 20_000, group: 'merged', text: 'Meadow fresh 2', place: meadow },
    ]);
  });

  const board = await openBoard(app, core);
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'orchard' }).click();

  const actBtn = board.getByRole('button', { name: /^Activity\b/ });
  await expect(actBtn).toHaveText('Activity 1');
  await actBtn.click();
  const panel = board.getByRole('region', { name: 'Activity' });
  await expect(panel).toContainText('Fresh orchard line');
  await expect(panel).not.toContainText('Old orchard line');

  await panel.locator('[data-act="mark-read"]').click();
  await expect(actBtn).toHaveText('Activity');

  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'meadow' }).click();
  await expect(actBtn).toHaveText('Activity 2');
  await actBtn.click();
  await expect(panel).toContainText('Meadow fresh 1');
  await expect(panel).toContainText('Meadow fresh 2');
});

test('unread_conv_and_scoped_activity_figures: Conversation clears unread count on read and single-project Activity scopes badge and figures', async ({ app, core }) => {
  const orchard = core.project('orchard');
  const meadow = core.project('meadow');
  busyShell(core, orchard, 'Orchard work');
  busyShell(core, meadow, 'Meadow work');
  const now = Date.now();

  await intercept(app, (req) => {
    if (req.op === 'room_read' && req.project === orchard) {
      return {
        messages: [
          { id: 'm1', kind: 'message', from: 'lead', to: 'coder', thread: 't1', body: 'Agent note', created_by: 'agent', ts: now - 90_000 },
          { id: 'm2', kind: 'message', from: 'coder', to: 'person', thread: 't1', body: 'Need owner check', created_by: 'agent', ts: now - 30_000 },
        ],
        log: 1,
        pins: [],
        names: { lead: 'Lead', coder: 'Coder' },
        delivery: {},
      };
    }
    if (req.op === 'task' && req.operation === 'daily') return daily([
      { at: now - 40_000, group: 'merged', text: 'Meadow merge 1', place: meadow },
      { at: now - 20_000, group: 'merged', text: 'Meadow merge 2', place: meadow },
    ], 3);
  });

  const board = await openBoard(app, core);
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'orchard' }).click();

  const convBtn = board.getByRole('button', { name: /^Conversation\b/ });
  await expect(convBtn).toHaveText('Conversation 1');
  await convBtn.click();
  await expect(board.getByRole('region', { name: 'Conversation' })).toContainText('Need owner check');
  await app.keyboard.press('Escape');
  await expect(convBtn).toHaveText('Conversation');

  const actBtn = board.getByRole('button', { name: /^Activity\b/ });
  await expect(actBtn).toHaveText('Activity');
  await actBtn.click();
  const act = board.getByRole('region', { name: 'Activity' });
  await expect(act.locator('.dg-fig').first().locator('b')).toHaveText('0');
  await expect(act.locator('.dg-cards')).toHaveCount(0);

  await act.locator('[data-act-scope]').click();
  await expect(act.locator('.dg-fig').first().locator('b')).toHaveText('2');
  await expect(act.locator('.dg-cards')).toContainText('3 cards wait for you');
});

test('all_projects_activity_and_open_task_targets: All projects Activity shows all projects, Open focuses task card and never persists Home', async ({ app, core }) => {
  const orchard = setupStage(core, 'orchard', 'Harvest', 'Pick pears');
  const meadow = core.project('meadow');
  const homeDir = path.join(core.home, 'home');
  busyShell(core, orchard, 'Orchard work');
  busyShell(core, meadow, 'Meadow work');
  fs.writeFileSync(
    path.join(core.home, 'ledger.json'),
    JSON.stringify({ version: 1, next: 20, tasks: [{ id: 't9', title: 'Fix meadow pump', place: meadow, created: 2, updated: Date.now() }] }),
  );
  const now = Date.now();

  await intercept(app, (req) => {
    if (req.op === 'team_list') {
      return {
        teammates: [
          { id: 'l1', name: 'Orchard Lead', job: 'Lead', kind: 'claude', project: orchard, lead: true },
          { id: 'l2', name: 'Meadow Lead', job: 'Lead', kind: 'claude', project: meadow, lead: true },
        ],
        home: homeDir,
      };
    }
    if (req.op === 'room_read') return { messages: [], log: 1, pins: [], names: {}, delivery: {} };
    if (req.op === 'task' && req.operation === 'daily') return daily([
      { at: now - 60_000, group: 'merged', text: 'Orchard daily line', place: orchard },
      { at: now - 40_000, group: 'merged', text: 'Home task line', place: homeDir, task: 't9' },
      { at: now - 20_000, group: 'merged', text: 'Meadow task line', place: meadow, task: 't9' },
    ]);
  });

  const board = await openBoard(app, core);

  await board.locator(`.wcol[data-lane="p:${meadow}"] .wcard`).filter({ hasText: 'Fix meadow pump' }).first().click();
  await board.getByRole('button', { name: /^Conversation\b/ }).click();
  await expect(board.getByRole('region', { name: 'Conversation' })).toContainText('Conversation · meadow');

  await board.getByRole('button', { name: /^Activity\b/ }).click();
  const act = board.getByRole('region', { name: 'Activity' });
  await expect(act).toContainText('Orchard daily line');
  await expect(act).toContainText('Meadow task line');

  await act.locator('.dg-line').filter({ hasText: 'Home task line' }).getByRole('button', { name: 'Open', exact: true }).click();
  await expect(board.locator('.bproj')).toContainText('All projects');
  const afterHome = await app.evaluate(() => JSON.parse(localStorage.getItem('nunchiro.board.v1') ?? '{}'));
  expect(afterHome.project).not.toBe(homeDir);
  await expect(board.getByRole('complementary', { name: 'Card detail' })).toHaveCount(0);

  await board.getByRole('button', { name: /^Activity\b/ }).click();
  await act.locator('.dg-line').filter({ hasText: 'Meadow task line' }).getByRole('button', { name: 'Open', exact: true }).click();
  await expect(board.locator('.bproj')).toContainText('meadow');
  await expect(board.getByRole('complementary', { name: 'Card detail' }).locator('h2')).toContainText('Fix meadow pump');
});
