import path from 'node:path';
import { expect, openWindow, test } from './fixtures';
import { busyShell } from './fixtures/board/coord';

test('bots_shows_home_assistant_next_run_and_last_report: Bots roster and bot page show next scheduled run and last Home room report', async ({ app, core }) => {
  const home = core.project('home');
  const now = Date.now();
  const nextMs = now + 3_600_000;
  const scoutSession = core.shell(home, 'Scout').id;

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg !== 'string') return server.send(msg);
      const frame = JSON.parse(msg);
      const req = frame.request;
      if (req?.op === 'team_list') {
        return void ws.send(
          JSON.stringify({
            id: frame.id,
            response: {
              Ok: {
                home,
                teammates: [{ id: 'scout', name: 'Scout', job: 'Watch news', kind: 'claude', project: null }],
                bots: [{ id: 'scout', name: 'Scout', job: 'Watch news', face: { shape: 'cat', tile: 'mint' }, seat: { kind: 'none' }, agent: 'claude', model: { rule: 'follow' } }],
              },
            },
          }),
        );
      }
      if (req?.op === 'schedule_list') {
        return void ws.send(
          JSON.stringify({
            id: frame.id,
            response: {
              Ok: {
                schedules: [{ id: 's-scout', run: { kind: 'claude', project: home, label: 'Morning check', teammate: 'scout', task: 'Check morning news' }, at: '09:00', daily: true, next_ms: nextMs }],
              },
            },
          }),
        );
      }
      if (req?.op === 'room_read' && req?.project === home) {
        return void ws.send(
          JSON.stringify({
            id: frame.id,
            response: {
              Ok: {
                messages: [{ id: 'm1', kind: 'message', from: scoutSession, to: 'person', thread: 'm1', body: 'Morning check: all green\nSecond line', created_by: 'agent', ts: now - 120_000 }],
                log: 1,
                pins: [],
                names: {},
                delivery: {},
              },
            },
          }),
        );
      }
      server.send(msg);
    });
    server.onMessage((msg) => {
      if (typeof msg !== 'string') return ws.send(msg);
      const frame = JSON.parse(msg);
      if (frame.event === 'snapshot' && Array.isArray(frame.sessions)) {
        for (const session of frame.sessions) if (session.id === scoutSession) session.teammate = 'scout';
        return void ws.send(JSON.stringify(frame));
      }
      ws.send(msg);
    });
  });

  await openWindow(app, {}, core);
  await app.locator('.home-grp .row.head').first().hover();
  await app.locator('.home-grp .botsgo').click();
  const row = app.locator('.bot-row[data-bot="scout"]');
  await expect(row).toBeVisible();
  await expect(row.locator('[data-bot-next]')).toContainText(/^next /);
  await expect(row.locator('[data-bot-report]')).toHaveText('Morning check: all green');

  await row.click();
  const page = app.locator('[data-bot-page="scout"]');
  await expect(page).toBeVisible();
  await expect(page.locator('[data-bot-next]')).toContainText(/^next /);
  await expect(page.locator('[data-bot-report]')).toHaveText('Morning check: all green');
});

test('tree_shows_failed_scheduled_run_and_broken_lead: Tree lists a failed run opening Schedules and a lead whose project folder is missing', async ({ app, core }) => {
  const dir = core.project('orchard');
  busyShell(core, dir, 'orchard work');
  const now = Date.now();

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg !== 'string') return server.send(msg);
      const frame = JSON.parse(msg);
      const req = frame.request;
      if (req?.op === 'team_list') {
        return void ws.send(
          JSON.stringify({
            id: frame.id,
            response: {
              Ok: {
                home: path.join(core.home, 'home'),
                teammates: [{ id: 'lead-1', name: 'Lead', job: 'Coordinate', kind: 'claude', project: dir, lead: true }],
                bots: [{ id: 'lead-1', name: 'Lead', job: 'Coordinate', face: { shape: 'bot', tile: 'slate' }, seat: { kind: 'lead', project: dir }, agent: 'claude', model: { rule: 'follow' } }],
              },
            },
          }),
        );
      }
      if (req?.op === 'project_folders') {
        return void ws.send(JSON.stringify({ id: frame.id, response: { Ok: { folders: { [dir]: 'missing' }, no_git: [] } } }));
      }
      if (req?.op === 'schedule_list') {
        return void ws.send(
          JSON.stringify({
            id: frame.id,
            response: {
              Ok: {
                schedules: [{ id: 's1', run: { kind: 'claude', project: dir, label: 'Nightly check' }, at: '03:00', daily: true, next_ms: now + 3_600_000, last: { at: now - 60_000, result: 'failed', reason: 'no network' } }],
              },
            },
          }),
        );
      }
      if (req?.op === 'task' && req?.operation === 'digest') {
        return void ws.send(JSON.stringify({ id: frame.id, response: { Ok: { failed_runs: [{ schedule: 's1' }] } } }));
      }
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });

  await openWindow(app, {}, core);
  const tree = app.locator('nav.tree');
  const broken = tree.locator('[data-tree-broken-lead="lead-1"]');
  await expect(broken).toBeVisible();
  await expect(broken).toContainText('Lead');

  const runRow = tree.locator('[data-tree-failed-run="s1"]');
  await expect(runRow).toBeVisible();
  await expect(runRow).toContainText('Nightly check');
  await expect(runRow).toContainText('no network');
  await runRow.click();
  await expect(app.locator('[data-widget="schedules"], [data-sched-tab]')).toBeVisible();
});
