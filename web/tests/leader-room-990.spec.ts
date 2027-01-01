// Ticket 990 (leader and room, slice c; mockup docs/design/leader-room/index.html H2, screens ① and ②; owner 11-17
// team-widget-1117.html): the lead of a room, the leader's header chip and its Team view (tasks and room), and the one line a
// session of its team shows. A real core; teammates are written to team.json as the core keeps them, and their seats open through the
// window's own team_open (Settings > Team's Open).
import path from 'node:path';
import { expect, openSessionFromPalette, openWindow, REPO, test } from './fixtures';
import { asSeat, leaderScene, made, mates, openBoardConv, openSeat, openTeam, owner, repo, sessions, tokenClaude, tokenOf } from './leader-990';
import { rulesPanel } from './settings-nav';

test('room_lead (990 c2): a lone shell is no lead and the composer says so; the lead teammate\'s seat is the lead over an earlier root agent', async ({ app, core }) => {
  const project = core.project('demo');
  core.shell(project, 'alpha');
  await openWindow(app, {}, core);
  const conv = await openBoardConv(app);
  await expect(conv.getByRole('combobox', { name: 'To' })).toHaveValue('');
  await expect(conv.getByRole('combobox', { name: 'To' }).locator('option:checked')).toHaveText('No lead');
  await expect(conv.getByRole('textbox', { name: 'Message', exact: true })).toBeDisabled();
  await expect(conv.getByRole('textbox', { name: 'Message', exact: true })).toHaveAttribute('placeholder', /no lead to message/);
  await expect(conv.locator('.room-role')).toHaveCount(0);

  await app.getByRole('button', { name: 'Close Board' }).click();
  // An agent the user started first, then the place's lead teammate: the lead is the teammate's seat.
  const helper = core.agent(project, 'helper', 'none');
  mates(core, [{ id: 'lead-main', name: 'Main', project, lead: true }]);
  const seat = await openSeat(app, core, 'Main');
  await expect(app.locator('[data-room-tab]')).toHaveCount(0);
  const leadConv = await openBoardConv(app, true);
  await expect(leadConv.getByRole('combobox', { name: 'To' })).toHaveValue(seat);
  await expect(leadConv.locator(`.room-seat[data-seat="${seat}"] .room-role`)).toHaveText('lead');
  await expect(leadConv.locator(`.room-seat[data-seat="${helper.id}"] .room-role`)).toHaveCount(0);
  // Look v9 B N-S3-6: a seat started at a level shows its bars and what it runs, as its tree row does; another session its agent.
  await expect(leadConv.locator(`.room-seat[data-seat="${seat}"] .lvl`)).toHaveAttribute('data-level', 'standard');
  await expect(leadConv.locator(`.room-seat[data-seat="${helper.id}"] .lvl`)).toHaveCount(0);
});

test('room_lead_left: another choice of the Lead reads as two events, each in its own words', async ({ app, core }) => {
  const { project } = await leaderScene(app, core);
  const next = core.agent(project, 'Next', 'none');
  owner(core, { op: 'task', operation: 'coordinator', project, text: next.id });
  const panel = await openBoardConv(app, true);
  const note = (what: string) => panel.locator(`.room-log .room-tnote[data-team="${what}"]`);
  await expect(note('coordinator')).toContainText('You changed which session leads this project');
  await expect(note('lead_left')).toContainText('Main does not lead any more');
});

test('room_lead_threads: only named conversations appear on the Lead card', async ({ app, core, browserName }) => {
  const { lead, sshWorker } = await leaderScene(app, core);
  const send = (...args: string[]) => asSeat(core, sshWorker.token, 'agent', 'send', '--to', lead, ...args);
  send('first update');
  send('next update');
  const panel = await openBoardConv(app, true);
  const card = panel.locator(`.room-seat[data-seat="${lead}"]`);
  await expect(panel.locator('.room-msg')).toHaveCount(2);
  await expect(card).toBeVisible();
  await expect(card).not.toContainText('Threads:');
  send('--thread', 'plan', 'start');
  send('--thread', 'review', 'ready');
  await expect(card.locator('.room-meta').filter({ hasText: 'Threads:' })).toHaveText('Threads: plan, review');
  const shot = (width: number) => path.join(REPO, '.scratch/shots', `room-threads-${browserName}-${width}.png`);
  // The Board's margins leave less than 560 px for the room at 640 px. Check the actual chat view too.
  await app.setViewportSize({ width: 640, height: 900 });
  await expect(panel.locator('.room-chat')).toBeVisible();
  await expect(card).toBeHidden();
  await panel.screenshot({ path: path.join(REPO, '.scratch/shots', `room-chat-${browserName}-640.png`) });
  await app.setViewportSize({ width: 1440, height: 900 });
  for (const width of [1440, 640]) {
    if (width === 640) await panel.evaluate((e: HTMLElement) => (e.style.width = '640px'));
    await expect(card).toBeVisible();
    expect(await card.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
    await card.screenshot({ path: shot(width) });
  }
});

test('room_pane_narrow_chat: narrow Conversation reads as a chat in time order with colour bars and team notes; wide keeps thread groups and notes', async ({ app, core }) => {
  const { lead, sshWorker, ssh } = await leaderScene(app, core);
  asSeat(core, sshWorker.token, 'agent', 'send', '--to', lead, '--thread', 'plan', 'retry three times, doubling from 2 s');
  asSeat(core, sshWorker.token, 'agent', 'send', '--to', lead, 'done, PR next');
  // The standalone room layout widget is retired; Conversation lives on the Board.
  expect(() => core.cli('layout', 'split', 'right', 'room', '--zone', 'terminal', '--size', '420')).toThrow(/unknown widget "room"/);
  const panel = await openBoardConv(app, true);
  await panel.evaluate((e: HTMLElement) => (e.style.width = '420px'));
  // Narrow (<= 560 px container): no seats column and no thread groups; one log in time order.
  await expect(panel.locator('.room-side')).toBeHidden();
  await expect(panel.locator('.room-log')).toBeHidden();
  const chat = panel.locator('.room-chat');
  await expect(chat).toBeVisible();
  await expect(chat.locator('[data-msg]')).toHaveCount(4);
  await expect(chat.locator('.room-tnote').nth(0)).toHaveText(/^Nunchiro app · Worktree ssh-retry made for the team/);
  await expect(chat.locator('.room-tnote').nth(1)).toHaveText(/^Nunchiro app · Worktree palette made for the team/);
  const lines = chat.locator('.room-line');
  await expect(lines.nth(0)).toContainText('ssh-retry');
  await expect(lines.nth(0)).toContainText('shell');
  await expect(lines.nth(0).locator('.room-ttag')).toHaveText('plan'); // a named thread shows as a tag
  await expect(lines.nth(1).locator('.room-ttag')).toHaveCount(0); // a message that is its own thread has none
  await expect(lines.nth(0).locator('.room-rail')).toHaveAttribute('data-tone', /^(run|idle)$/); // the ssh-retry row's tone
  await expect(chat.locator('.room-tnote').first()).not.toContainText(ssh.path);

  // Wide Conversation panel in the Board: keeps thread groups and team notes.
  await panel.evaluate((e: HTMLElement) => (e.style.width = ''));
  await expect(panel.locator('.room-log')).toBeVisible();
  await expect(panel.locator('.room-log .room-tnote')).toHaveCount(2);
  await expect(panel.locator('.room-thread[data-thread="plan"] .room-msg')).toHaveCount(1);
});

test('lead_header_team_chip: a lead\'s seat wears a Lead tag and one chip with its task count; the chip opens the Board on that project with the day-one way card', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  mates(core, [{ id: 'lead-main', name: 'Main', project, lead: true }]);
  const alpha = core.shell(project, 'alpha');
  await openWindow(app, {}, core);
  const seat = await openSeat(app, core, 'Main');
  const head = app.locator('.shead');
  await expect(head.locator('.lead-tag')).toHaveText('Lead');
  const chip = head.locator('[data-team-chip]');
  await expect(chip).toHaveAccessibleName('0 tasks');
  await expect(app.locator('.teamv, .lead-band, .roompane')).toHaveCount(0);
  const board = await openTeam(app);
  await expect(board.locator('.bproj')).toContainText('nunchiro');
  // Day one (mockup J ①): no task yet, so the Board shows the way card: what to do, the way of working, the user's roles.
  const card = board.locator('[data-way-card]');
  await expect(card).toContainText('Tell Main what you want. It creates a task, assigns your roles to it and asks you before a merge.');
  await expect(card.locator('[data-way-line]')).toContainText('Reviewers check risky changes. Nunchiro tests the rest.');
  await expect(card.locator('.way-roles li')).toHaveText([/^BBuilderBuild the task in its worktree.*Claude$/, /^RReviewerReview the task.*Claude$/, /^LLeadCoordinate a place.*Claude$/, /^SScoutExplore the codebase.*Claude$/]);
  // Changing review policy from the card leaves the other project settings intact.
  const place = () => owner(core, { op: 'task', operation: 'list', project }).Ok.place;
  const defaults = place();
  expect(defaults).toMatchObject({ way: 'auto', seats: 'auto' });
  await card.getByRole('button', { name: 'Change' }).click();
  await rulesPanel(app).getByRole('radiogroup', { name: 'Reviews' }).getByRole('radio', { name: 'Always', exact: true }).click();
  await app.keyboard.press('Escape');
  await openTeam(app);
  await expect(board.locator('[data-way-card] [data-way-line]')).toContainText('Each change needs a review before the merge');
  expect(place()).toEqual({ ...defaults, way: 'team' });
  made(core, await tokenOf(core, seat), project, 'ssh-retry');
  await expect(chip).toHaveAccessibleName('1 task');
  await expect(board.locator('[data-way-card]')).toHaveCount(0);
  await expect(app.locator('.tree .lead-av')).toHaveCount(0);
  await app.keyboard.press('Escape');

  // Another session of the place has no tag and no chip.
  await app.locator(`.tab[data-tab="${alpha.id}"]`).click();
  await expect(head.locator('.lead-tag')).toHaveCount(0);
  await expect(head.locator('[data-team-chip]')).toHaveCount(0);

  // The seat restarts as a new session: the new seat wears the Lead tag and chip.
  core.cli('session', 'close', seat);
  await expect.poll(() => sessions(core).find((s) => s.id === seat)?.state).not.toBe('running');
  const next = await openSeat(app, core, 'Main');
  expect(next).not.toBe(seat);
  await expect(app.locator(`.tab[data-tab="${next}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(head.locator('.lead-tag')).toHaveText('Lead');
  await expect(chip).toHaveAccessibleName('1 task');
});

test('lead_band: the Board shows one card per task of the lead; hand over from project menu and take back from card detail; a removed worktree closes its task; worker header shows its lead', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const { project, lead, docs, palette, sshWorker } = await leaderScene(app, core);
  const board = await openTeam(app);
  const card = (title: string) => board.locator('.wcard', { hasText: title });
  await expect(card('ssh-retry')).toBeVisible();
  await expect(card('palette')).toBeVisible();

  // Hand independent worktree `docs` to the lead from the Board's project menu.
  await board.locator(`[data-project-menu="${project}"]`).click();
  await board.getByRole('menuitem', { name: 'Hand docs to the Lead' }).click();
  await app.mouse.move(2, 2);
  await expect(card('docs')).toBeVisible();
  await expect(app.locator('.shead [data-team-chip]')).toHaveAccessibleName('3 tasks');
  // Take back from the task card's detail (Runtime fold).
  await card('docs').click();
  const detail = board.locator('.wdetail');
  await expect(detail).toBeVisible();
  await detail.locator('details.wd-runtime > summary').click();
  await detail.locator('.wd-takeback').getByRole('button', { name: 'Take back' }).click();
  await expect(card('docs')).toHaveCount(0);
  const notes = (owner(core, { op: 'room_read', project }).Ok.messages as { kind: string; team?: { what: string } }[]).filter((m) => m.kind === 'team').map((m) => m.team!.what);
  expect(notes).toEqual(['created', 'created', 'handed', 'taken']);

  // A removed team worktree closes its task (moves to Done; open chip count drops to 1).
  core.cli('worktree', 'remove', '--path', palette.path);
  await expect(app.locator('.shead [data-team-chip]')).toHaveAccessibleName('1 task');
  await app.keyboard.press('Escape');
  await app.keyboard.press('Escape');
  void docs;

  // Until opened, the worker the lead started has no tab of its own; once opened, its header shows its lead.
  await expect(app.locator(`.tab[data-tab="${sshWorker.id}"]`)).toHaveCount(0);
  await openSessionFromPalette(app, sshWorker.id);
  await expect(app.locator(`.tab[data-tab="${sshWorker.id}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('.lead-crumb')).toContainText("In Main's team");
  await app.locator('.lead-crumb').getByRole('button', { name: '← Back to the lead' }).click();
  await expect(app.locator(`.tab[data-tab="${lead}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('.lead-crumb')).toHaveCount(0);
});

// Nightly 11-19: a task list read refused past the core's in-flight cap (MAX_JOBS) is retried in a second.
test('lead_band_busy_refusal: a task list refused as busy is read again, not left empty until the slow tick', async ({ app, core }) => {
  await leaderScene(app, core);
  await expect(app.locator('.shead [data-team-chip]')).toHaveAccessibleName('2 tasks');
  // Every task list read in the first 1.5 s after the reload is refused as the core refuses one past MAX_JOBS.
  let until = 0;
  let refused = 0;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'task' && f.request.operation === 'list' && Date.now() < (until ||= Date.now() + 1500)) return void (refused++, ws.send(JSON.stringify({ id: f.id, response: { Err: 'too many requests in flight; try again' } })));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  // No focus, visibility or poll tick reads it again: only the retry can.
  await app.addInitScript(() => Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' }));
  await app.reload();
  await expect.poll(() => refused).toBeGreaterThan(0);
  await expect(app.locator('.shead [data-team-chip]')).toHaveAccessibleName('2 tasks', { timeout: 6000 });
});

test('team_line (990 c7): a session the user opens in a team worktree and another teammate of the place show the team line; an independent worktree\'s session and the lead do not', async ({ app, core }) => {
  const { project, lead, ssh, docs } = await leaderScene(app, core);
  mates(core, [
    { id: 'lead-main', name: 'Main', project, lead: true },
    { id: 'mate-rev', name: 'Reviewer', project },
  ]);
  const mine = core.shell(ssh.path, 'by-hand');
  const free = core.shell(docs.path, 'free');
  await app.reload();
  await app.locator(`.tab[data-tab="${lead}"]`).waitFor();
  const check = async (id: string, line: boolean) => {
    await app.locator(`.tab[data-tab="${id}"]`).click();
    await expect(app.locator(`.tab[data-tab="${id}"]`)).toHaveAttribute('aria-selected', 'true');
    await expect(app.locator('.lead-crumb')).toHaveCount(line ? 1 : 0);
    if (line) await expect(app.locator('.lead-crumb')).toContainText("In Main's team");
  };
  const go = async (id: string, label: string) => {
    await app.keyboard.press('Meta+KeyK');
    await app.locator('.palette input').fill(label);
    await app.locator(`#palette-list [data-command="session.open.${id}"]`).click();
  };
  await go(mine.id, 'by-hand');
  await check(mine.id, true);
  await go(free.id, 'free');
  await check(free.id, false);
  await check(lead, false);
  const rev = await openSeat(app, core, 'Reviewer');
  await check(rev, true);
});

// N7 (look 1117 v3 C): at a ~440 px centre the header lost the session's name while the team chip kept its full width. The
// name is the last thing to go: the chip and the details give way first.
test('lead_header_name_stays_when_narrow (N7)', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  mates(core, [{ id: 'lead-main', name: 'Main', project, lead: true }]);
  core.shell(project, 'alpha');
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Main');
  const head = app.locator('.shead').first();
  await expect(head.locator('[data-team-chip]')).toBeVisible();
  for (const width of [1440, 640]) {
    await app.setViewportSize({ width, height: 800 });
    await app.screenshot({ path: `../.scratch/shots/header-${test.info().project.name}-${width}.png`, animations: 'disabled' });
    expect(await head.evaluate((h) => {
      const right = h.getBoundingClientRect().right;
      return Math.max(...['.qlevel-btn[data-level]', '.hmore'].map((selector) => h.querySelector(selector)!.getBoundingClientRect().right - right));
    })).toBeLessThanOrEqual(0);
    expect(await head.evaluate((h) => h.scrollWidth - h.clientWidth)).toBeLessThanOrEqual(1);
    await expect(head.locator('.hmore')).toBeInViewport({ ratio: 1 });
    expect(await head.locator(':scope > b').evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
    if (width === 640) {
      await app.getByRole('button', { name: 'History', exact: true }).click();
      await head.locator('.hmore').click({ trial: true });
      await head.locator('.qlevel-btn[data-level]').click({ trial: true });
      await app.screenshot({ path: `../.scratch/shots/history-${test.info().project.name}-640.png`, animations: 'disabled' });
      await expect(head.locator('.hmore')).toBeInViewport({ ratio: 1 });
      await expect(head.locator('.qlevel-btn[data-level]')).toBeInViewport({ ratio: 1 });
      await app.getByRole('button', { name: 'History', exact: true }).click();
      await app.getByRole('button', { name: 'Inspector', exact: true }).click();
      await head.locator('.hmore').click({ trial: true });
      await head.locator('.qlevel-btn[data-level]').click({ trial: true });
      await app.screenshot({ path: `../.scratch/shots/inspector-${test.info().project.name}-640.png`, animations: 'disabled' });
      await app.getByRole('button', { name: 'Inspector', exact: true }).click();
    }
  }
  await app.setViewportSize({ width: 1440, height: 800 });
  await head.evaluate((h) => (h.style.width = '440px'));
  const name = head.locator(':scope > b');
  const [w, full] = await name.evaluate((b) => [b.clientWidth, b.scrollWidth]);
  expect(w).toBeGreaterThanOrEqual(full - 1);
  expect(await head.evaluate((h) => h.scrollWidth <= h.clientWidth + 1)).toBe(true);
});

// Look 1117 v4 (home S3): a lead opened again after its first seat closed had two "claude · Lead" tabs; one seat, one tab.
test('lead_reopened_has_one_tab', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  mates(core, [{ id: 'lead-main', name: 'Main', project, lead: true }]);
  core.shell(project, 'alpha');
  await openWindow(app, {}, core);
  const first = await openSeat(app, core, 'Main');
  core.cli('session', 'close', first);
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as { id: string; state: string }[]).find((s) => s.id === first)?.state).not.toBe('running');
  const second = await openSeat(app, core, 'Main');
  expect(second).not.toBe(first);
  await expect(app.locator(`.tab[data-tab="${second}"]`)).toHaveCount(1);
  await expect(app.locator(`.tab[data-tab="${first}"]`)).toHaveCount(0);
});

// Q9 es-J20-1: a line typed while the last one is still sending stays in the field when that send succeeds.
test('room_send_keeps_the_line_typed_while_sending', async ({ app, core }) => {
  const project = core.project('demo');
  core.shell(project, 'alpha');
  mates(core, [{ id: 'lead-main', name: 'Main', project, lead: true }]);
  // The core's answer to room_send is held until the next line is typed.
  let release: (() => void) | null = null;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    let sent: unknown;
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'room_send') sent = f.id;
      server.send(m);
    });
    server.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (sent !== undefined && f?.id === sent) return void ((sent = undefined), (release = () => ws.send(m)));
      ws.send(m);
    });
  });
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Main');
  const panel = await openBoardConv(app, true);
  const field = panel.getByRole('textbox', { name: 'Message', exact: true });
  await field.fill('first line');
  await field.press('Enter');
  await expect.poll(() => !!release).toBe(true);
  await field.fill('second line');
  release!();
  await expect(panel.locator('.room-msg', { hasText: 'first line' })).toBeVisible();
  await expect(field).toHaveValue('second line');
});
