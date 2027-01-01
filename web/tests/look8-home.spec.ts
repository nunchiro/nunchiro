// Eighth real-app look (2026-11-18), Home: a failed scheduled run is an owner card (S2-B, against the real core), a
// Once schedule that fired reads "ran" (S2-C: the list is the spec's own, in the core's shape, since a spec cannot wait
// for a clock time), the Team icon is on the bar with no session in front (S3), and the window reads the schedule list
// when the core says it changed. schedule/schedules.ts `failedRunCard` and `ranOnce` are the one place the window reads
// the two shapes.
import { expect, openWindow, test } from './fixtures';
import { mates, openSeat, owner, tokenClaude } from './leader-990';
import { add, openWidget, row } from './schedules-seed';
import { cardsInThisFile } from './digest-cards';

cardsInThisFile(test);

test('failed_run_card (v8 Home S2-B): a failed scheduled run records as a Digest receipt (not a Decisions card) and marks Schedules', async ({ app, core }) => {
  tokenClaude(core);
  const demo = core.project('demo');
  core.shell(demo, 'main');
  const team = [{ id: 'mate-chief', name: 'Chief', lead: true }];
  mates(core, [...team, { id: 'mate-lister', name: 'Lister' }]);
  const lister = add(core, { teammate: 'mate-lister', task: 'List the files.', level: 'light' }, '21:00');
  // The run cannot start (its teammate is gone): the core keeps the failure on the entry and records a Digest receipt.
  mates(core, team);
  expect(owner(core, { op: 'schedule_run_now', id: lister.id }).Err).toContain('Lister is no longer a teammate');
  await app.addInitScript(() => localStorage.setItem('nunchiro.digest.opened', new Date().toDateString()));
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Chief');

  // Receipt kinds are not counted as interactive "needs you" cards on the lead's chip, Team icon, or Decisions.
  const chip = app.locator('.shead [data-team-chip]');
  await expect(chip).toHaveAccessibleName('1 project');
  await expect(app.locator('[data-icon="team"]')).toHaveCount(0);
  await expect(app.locator('#icon-schedules .wdot[data-failed]')).toBeVisible();
  await app.locator('#icon-decisions').click();
  await expect(app.locator('.dw')).toContainText('Nothing waiting');
  // Open Digest and verify the failed-schedule receipt row and its two actions (Run again / Pause schedule).
  await app.keyboard.press('Meta+KeyK');
  await app.locator('#palette-list [data-command="digest.open"]').click();
  const receipt = app.locator('.dgv [data-receipts-section] [data-kind="schedule_failed"]');
  await expect(receipt).toBeVisible();
  await expect(receipt).toContainText('Lister is no longer a teammate');
  const runAgain = receipt.locator('button[type="button"][data-act="run-again"]');
  const pauseBtn = receipt.locator('button[type="button"][data-act="pause"]');
  await expect(runAgain).toHaveText('Run again');
  await expect(pauseBtn).toHaveText('Pause schedule');
  // Run again re-invokes schedule_run_now against the core and surfaces the refusal error.
  await runAgain.click();
  await expect(app.locator('.dgv .dc-hint.err')).toContainText('Lister is no longer a teammate');
  // Pause schedule pauses the entry via schedule_pause and clears the receipt row.
  await pauseBtn.click();
  await expect(receipt).toHaveCount(0);
  await app.locator('.ovl-head .ovl-x').click();
  await openWidget(app);
  await expect(row(app, lister.id)).toBeVisible();
  await expect(row(app, lister.id).locator('.sched-next')).toHaveText('paused');
  await row(app, lister.id).locator('.sched-go').click();
  await expect(row(app, lister.id).locator('.sched-last')).toContainText('failed: Lister is no longer a teammate');
});

// The core says when the schedule list changed ({"event":"schedules"} on the window's socket), so the window reads then,
// not on a timer (it polled every 60 s with the widget open, every 3 s while a run went).
test('schedules_event: a schedule added outside the window shows in the open widget at once', async ({ app, core }) => {
  const demo = core.project('demo');
  core.shell(demo, 'main');
  await openWindow(app, {}, core);
  const widget = await openWidget(app);
  await expect(widget.locator('.sched-item')).toHaveCount(0);
  const s = add(core, { project: demo, label: 'nightly' }, '03:30'); // the owner socket, as the CLI: not this window's request
  await expect(row(app, s.id)).toBeVisible();
  owner(core, { op: 'schedule_pause', id: s.id, paused: true });
  await expect(row(app, s.id).locator('.sched-next')).toHaveText('paused');
  owner(core, { op: 'schedule_remove', id: s.id });
  await expect(widget.locator('.sched-item')).toHaveCount(0);
});

test('once_ran_row (v8 Home S2-C): a Once schedule that fired reads "ran" with its last result, switched off; one the user paused reads "paused"; a later time is armed again', async ({ app, core }) => {
  const demo = core.project('demo');
  const main = core.shell(demo, 'main');
  const day = (ms: number) => ((d) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`)(new Date(ms));
  const now = Date.now();
  const run = (label: string) => ({ kind: 'shell', project: demo, label });
  const yesterday = new Date(`${day(now - 86_400_000)}T09:00`).getTime();
  const list = [
    // Fired yesterday at 9:00: kept by the core, switched off, with its run.
    { id: 'ran', run: run('fired'), at: `${day(now - 86_400_000)} 09:00`, daily: false, next_ms: yesterday, paused: true, last: { session: main.id, at: yesterday + 2000, result: 'finished' } },
    // Look v10 Home S2-2: the same with a bare time (the core's request takes one; the form always sends a date).
    { id: 'bare', run: run('bare'), at: '09:00', daily: false, next_ms: yesterday, paused: true, last: { session: main.id, at: yesterday + 2000, result: 'finished' } },
    // Switched off by the user before its time.
    { id: 'off', run: run('held'), at: `${day(now + 3 * 86_400_000)} 09:00`, daily: false, next_ms: now + 3 * 86_400_000, paused: true },
    // Ran once, then edited to a later time: armed again, with the old run's dot.
    { id: 'again', run: run('again'), at: `${day(now + 2 * 86_400_000)} 09:00`, daily: false, next_ms: now + 2 * 86_400_000, last: { session: main.id, at: yesterday, result: 'finished' } },
  ];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op !== 'schedule_list') return server.send(m);
      ws.send(JSON.stringify({ id: msg.id, response: { Ok: { schedules: list } } }));
    });
    server.onMessage((m) => ws.send(m));
  });
  await openWindow(app, {}, core);
  const widget = await openWidget(app);
  await expect(widget.locator('.sched-item')).toHaveCount(4);
  const ran = row(app, 'ran');
  await expect(ran.locator('.sched-next')).toHaveText('ran');
  await expect(row(app, 'bare').locator('.sched-next')).toHaveText('ran');
  await expect(ran.getByRole('switch')).not.toBeChecked();
  await expect(ran).toHaveAttribute('data-last', 'done'); // the last result's dot, as for any run
  await expect(ran.locator('.sched-go')).toHaveAttribute('data-tip', /^Last run · yesterday 9:00\sAM$/);
  await expect(ran.locator('.sched-go')).toHaveAccessibleDescription(/Last run · yesterday 9:00\sAM$/);
  await expect(row(app, 'off').locator('.sched-next')).toHaveText('paused');
  await expect(row(app, 'again').locator('.sched-next')).toHaveText(/^in \d+ (hours?|days?)$/);
  await expect(row(app, 'again').getByRole('switch')).toBeChecked();
  // Armed ones first; the ones that are off (paused, ran) after them.
  expect((await widget.locator('.sched-item').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.schedule)))[0]).toBe('again');
  // Its switch cannot turn a passed time on: it opens Edit, where a later time arms it again.
  await ran.getByRole('switch').click();
  await expect(widget.getByRole('form')).toBeVisible();
});

test('the Board lists a project with no session in front', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  expect(core.windowAsk({ op: 'tree_edit', edit: { op: 'add', project: core.project('demo'), added: true } }).Ok).toBeTruthy();
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }]);
  await openWindow(app, {}, core);
  if (await app.locator('.ovl .ovl-x, .ovl .sclose').first().isVisible()) await app.locator('.ovl .ovl-x, .ovl .sclose').first().click(); // a first run opens Settings
  await expect(app.locator('.tab[data-tab]')).toHaveCount(0);
  await app.locator('#icon-board').click();
  await expect(app.locator('[data-add-leader]')).toBeVisible();
});
