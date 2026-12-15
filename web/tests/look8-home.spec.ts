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
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Chief');

  // Receipt kinds are not counted as interactive "needs you" cards on the lead's chip, Team icon, or Decisions.
  const chip = app.locator('.shead [data-team-chip]');
  await expect(chip).toHaveAccessibleName('1 project');
  const icon = app.locator('nav[data-bar="right"] [data-icon="team"] .ai');
  await expect(icon.locator('.rcount')).toHaveCount(0);
  await expect(icon).toHaveAccessibleName('Team');
  await expect(app.locator('#icon-schedules .wdot[data-failed]')).toBeVisible();
  await app.locator('#icon-decisions').click();
  await expect(app.locator('.dw')).toContainText('Nothing waiting');
  // Open Digest and verify the failed-schedule receipt row and its two actions (Run again / Pause schedule).
  await app.locator('[data-digest-row]').click();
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
  // The Schedules widget reflects the paused state and keeps the failure reason.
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

// Home S3: after a relaunch with the Schedules tab in front no session was current, so the bar had no Team icon and
// Home's "Needs you" could not be reached while the lead was "resumable". The icon is there for a lead teammate,
// running or not, and with no session in front it is the shown project's lead, else the Home lead.
test('team_icon_without_a_session (v8 Home S3): with no session in front and the lead not running, the Team icon is on the bar and opens the Home lead\'s view', async ({ app, core }) => {
  core.project('demo');
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }]);
  await openWindow(app, {}, core);
  if (await app.locator('.ovl .ovl-x, .ovl .sclose').first().isVisible()) await app.locator('.ovl .ovl-x, .ovl .sclose').first().click(); // a first run opens Settings
  await expect(app.locator('.tab[data-tab]')).toHaveCount(0);
  const icon = app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Team', exact: true });
  await expect(icon).toBeVisible();
  await icon.click();
  await expect(app.locator('.sbar[data-widget="team"] .teamv [data-part="projects"]')).toBeVisible();
});

// Look 1117 v13 (A NEW-S3-D, Home S3-3): the icon and the view follow one rule, the place's lead, else the Home lead. A
// tab of a project with no lead hid the icon; with no tab left, a project gone from the tree (still the selected one)
// showed its lead's "Tell … what you want" view.
test('team_icon_one_rule (v13 A NEW-S3-D, Home S3-3): a project with no lead shows the Home lead; a project gone from the tree is no place', async ({ app, core }) => {
  const demo = core.project('demo');
  const harbor = core.project('harbor');
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }, { id: 'mate-hal', name: 'Hal', lead: true, project: harbor }]);
  const plain = core.shell(demo, 'plain');
  await openWindow(app, {}, core);
  if (await app.locator('.ovl .ovl-x, .ovl .sclose').first().isVisible()) await app.locator('.ovl .ovl-x, .ovl .sclose').first().click(); // a first run opens Settings
  await expect(app.locator(`.tab[data-tab="${plain.id}"]`)).toHaveAttribute('aria-selected', 'true');
  const icon = app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Team', exact: true });
  const view = app.locator('.sbar[data-widget="team"] .teamv');
  await icon.click();
  await expect(view.locator('[data-part="projects"]')).toBeVisible();
  // harbor's tab in front: its lead's view.
  const h = core.shell(harbor, 'h');
  await app.keyboard.press('Meta+KeyK');
  await app.locator('.palette input').fill('h');
  await app.locator(`#palette-list [data-command="session.open.${h.id}"]`).click();
  await expect(app.locator(`.tab[data-tab="${h.id}"]`)).toHaveAttribute('aria-selected', 'true');
  await icon.click();
  await expect(view).toContainText('Tell Hal what you want');
  // harbor removed from the tree as the look did: no tab is left in the strip, and harbor stays the selected project.
  await app.locator('.grp[data-project="harbor"] .head .n').click({ button: 'right' });
  await app.locator('[data-command="project.remove"]').click();
  await app.getByRole('alertdialog').getByRole('button', { name: 'Stop 1 session and remove' }).click();
  await expect(app.locator('.tab[data-tab]:not([data-tab="settings"]):visible')).toHaveCount(0);
  await expect(app.locator('.tree .grp[data-project="harbor"]')).toHaveCount(0);
  await expect(icon).toBeVisible();
  await expect(view.locator('[data-part="projects"]')).toBeVisible();
  await expect(view).not.toContainText('Tell Hal');
});
