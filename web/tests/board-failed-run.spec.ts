// A failed scheduled run stands on the Board, in the watch view, under Needs you: why it failed, when it runs next, "Run
// again", and "Open the log" when the run had a session. It stands while the core's notice of it waits (the digest's
// `failed_runs`), so a run answered in another place is gone here too. The first test runs on a real core; the others
// answer the schedule list and the digest themselves, for a run that had a session.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { bucketOf } from '../src/board/watch';
import type { Card } from '../src/board/model';
import { openBoard, seed } from './fixtures/board/coord';
import { mates, owner, tokenClaude } from './leader-990';
import { add, type Row } from './schedules-seed';

// The shared fixture opens every spec in the columns view; the card is part of the watch view.
test.beforeEach(async ({ app }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
});

const col = (app: Page, bucket: string) => app.locator(`.board .wcol[data-bucket="${bucket}"]`);
const titles = (app: Page, bucket: string) => () => col(app, bucket).locator('.wcard .wtt').allInnerTexts();
const runCard = (app: Page) => app.locator('.board .wcard[data-source="run"]');
const detail = (app: Page) => app.getByRole('complementary', { name: 'Card detail' });
const button = (app: Page, name: string) => detail(app).getByRole('button', { name, exact: true });

type Fake = { list: Row[]; waiting: string[]; ran: string[]; /** Run again is refused with these words; `held`: for low memory, which the core does not count as a failure. */ refuse?: string; held?: boolean; changed: () => void; /** The digest answers only after this. */ digest?: Promise<void>; /** How often the digest was asked. */ asked: number };
/** One schedule whose last run failed. `waiting`: the ids whose notice still waits; `changed`: the core says the list changed. */
async function failing(app: Page, project: string, session?: string): Promise<Fake & { room: () => void; busy: boolean }> {
  const at = Date.now() - 5 * 60_000;
  const next = new Date(new Date().setHours(27, 0, 0, 0)).getTime();
  const f: Fake & { room: () => void; busy: boolean } = {
    room: () => {},
    busy: false,
    list: [{ id: 'n1', run: { kind: 'claude', project, label: 'Nightly check', task: 'Check the links.' }, at: '03:00', daily: true, next_ms: next, last: { session, at, result: 'failed', reason: 'no network' } }],
    waiting: ['n1'],
    ran: [],
    asked: 0,
    changed: () => {},
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    f.changed = () => ws.send(JSON.stringify({ event: 'schedules' }));
    f.room = () => ws.send(JSON.stringify({ event: 'room' }));
    ws.onMessage(async (m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const r = msg?.request;
      const reply = (Ok: object) => ws.send(JSON.stringify({ id: msg.id, response: { Ok } }));
      if (r?.op === 'schedule_run_now') {
        f.ran.push(r.id);
        if (f.refuse) {
          // As the core does it: the refusal is the new last run, the list changes, and then the answer comes.
          f.list = f.list.map((s) => {
            if (s.id !== r.id) return s;
            const { precheck, ...rest } = s as Row & { precheck?: string }; // the core writes it after `earlier`
            return { ...rest, last: { at: Date.now(), result: f.held ? 'held' : 'failed', reason: f.refuse }, earlier: [s.last], ...(precheck && { precheck }) } as Row;
          });
          f.changed();
          return ws.send(JSON.stringify({ id: msg.id, response: { Err: f.refuse } }));
        }
        f.waiting = [];
        f.list = f.list.map((s) => ({ ...s, last: { at: Date.now() } }));
      }
      if (r?.op === 'schedule_list' || r?.op === 'schedule_run_now') return reply({ schedules: f.list });
      if (r?.op === 'task' && r.operation === 'digest' && f.busy) {
        f.busy = false;
        f.asked++;
        return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'too many requests in flight' }, refusal: { code: 'too_many_requests' } }));
      }
      if (r?.op === 'task' && r.operation === 'digest') await (f.asked++, f.digest);
      if (r?.op === 'task' && r.operation === 'digest')
        return reply({ projects: [], failed_runs: f.list.filter((s) => f.waiting.includes(s.id) && s.last?.result === 'failed').map((s) => ({ schedule: s.id, line: s.run.label, reason: s.last?.reason, at: s.last?.at, session: s.last?.session })) });
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return f;
}

function project(core: Core) {
  seed(core, [{ id: 'm1', title: 'Write the guide', column: 'todo' }]);
  return core.project('demo');
}

test('failed_run_bucket: a failed run needs the user, whatever the columns claim', () => {
  const card = { id: 'n1', source: 'run', title: 'Nightly check', note: '', session_id: null, project: null, column: '', state: 'needs_decision', stale: false, updated_at: 1 } as unknown as Card;
  expect(bucketOf(card, [])).toBe('attention');
});

test('failed_run_real_core: the card says why and when it runs next, Run again tells a refusal, and an answer in another place takes the card away', async ({ app, core }) => {
  tokenClaude(core);
  core.shell(core.project('demo'), 'main');
  const team = [{ id: 'mate-chief', name: 'Chief', lead: true }];
  mates(core, [...team, { id: 'mate-lister', name: 'Lister' }]);
  const lister = add(core, { teammate: 'mate-lister', task: 'List the files.', level: 'light' }, '21:00');
  mates(core, team);
  expect(owner(core, { op: 'schedule_run_now', id: lister.id }).Err).toContain('Lister is no longer a teammate');
  await openBoard(app, core);
  await expect.poll(titles(app, 'attention')).toEqual(['Lister']);
  await expect(app.locator('.wch[data-bucket="attention"] .bcount')).toHaveText('1');
  await expect(runCard(app).locator('.wnote')).toHaveText(/^The run failed: .*Lister is no longer a teammate/);
  await runCard(app).click();
  await expect(detail(app)).toContainText(/The run failed: .*Lister is no longer a teammate/);
  await expect(detail(app)).toContainText(/Next run: (today|tomorrow) 9:00\sPM/);
  await expect(button(app, 'Open the log')).toHaveCount(0); // the run could not start: there is no session to open
  await button(app, 'Run again').click();
  await expect(detail(app).getByRole('alert')).toContainText('Lister is no longer a teammate');
  await expect(runCard(app)).toHaveCount(1);
  // "Pause schedule" on the notice in the Digest sends this request.
  owner(core, { op: 'schedule_pause', id: lister.id, paused: true });
  await expect(runCard(app)).toHaveCount(0);
  await expect(detail(app)).toHaveCount(0);
});

test('failed_run_once: the run and its ended session are one card, and only while the notice waits', async ({ app, core }) => {
  const p = project(core);
  const gone = core.shell(p, 'nightly shell', '/bin/sh', '-c', 'exit 1');
  const f = await failing(app, p, gone.id);
  await openBoard(app, core);
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
  await expect.poll(titles(app, 'done')).toEqual([]);
  // Answered in another place: the schedule keeps its failed last run, the notice is gone.
  f.waiting = [];
  f.changed();
  await expect.poll(titles(app, 'attention')).toEqual([]);
  await expect.poll(titles(app, 'done')).toEqual(['nightly shell']);
});

test('failed_run_log: a run that had a session opens it from the card', async ({ app, core }) => {
  const p = project(core);
  const gone = core.shell(p, 'nightly shell', '/bin/sh', '-c', 'exit 1');
  await failing(app, p, gone.id);
  await openBoard(app, core);
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
  await runCard(app).click();
  await expect(button(app, 'Open session')).toHaveCount(0); // the same place under a second name
  await button(app, 'Open the log').click();
  await expect(app.locator('.tab[aria-selected="true"]')).toContainText('nightly shell');
});

test('failed_run_status: the status line of the detail never says that a failed run is done', async ({ app, core }) => {
  const p = project(core);
  await failing(app, p, core.shell(p, 'nightly shell', '/bin/sh', '-c', 'exit 1').id);
  await openBoard(app, core);
  await runCard(app).click();
  await expect(button(app, 'Open the log')).toBeVisible();
  await expect(detail(app).locator('.wd-badge')).toHaveText('Needs you');
});

test('failed_run_keyboard: Enter opens the card, Run again runs it, and the focus stays on the Board', async ({ app, core }) => {
  const p = project(core);
  const f = await failing(app, p);
  await openBoard(app, core);
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
  await runCard(app).focus();
  await app.keyboard.press('Enter');
  await expect(detail(app)).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(runCard(app)).toBeFocused();
  await app.keyboard.press('Enter');
  await button(app, 'Run again').focus();
  await app.keyboard.press('Enter');
  await expect.poll(() => f.ran).toEqual(['n1']);
  await expect(runCard(app)).toHaveCount(0);
  await expect(detail(app)).toHaveCount(0);
  await expect.poll(() => app.evaluate(() => !!document.activeElement?.closest('.board'))).toBe(true);
});

test('failed_run_refused: the reason of a refused Run again stays in the open card', async ({ app, core }) => {
  const f = await failing(app, project(core));
  await openBoard(app, core);
  await runCard(app).click();
  f.refuse = 'the link list is empty';
  let answer = () => {};
  f.digest = new Promise((done) => (answer = done));
  await button(app, 'Run again').click();
  await expect.poll(() => f.ran).toEqual(['n1']);
  await app.waitForTimeout(500); // the changed list is here, the digest has not answered
  await expect(detail(app).getByRole('alert')).toContainText('the link list is empty');
  answer();
  await app.waitForTimeout(500);
  await expect(detail(app).getByRole('alert')).toContainText('the link list is empty');
  await expect(runCard(app).locator('.wnote')).toHaveText('The run failed: the link list is empty');
});

/** The core's words when it holds a run for low memory. */
const LOW = 'This Mac is low on memory, so the scheduled run was not started. Close something, then run it again';
/** What the core says of n1's last run now. */
const lastIs = (f: Fake, last: object, more: object = {}) => {
  f.list = f.list.map((s) => (s.id === 'n1' ? { ...s, ...more, last } : s)) as Row[];
  f.changed();
};

test('failed_run_low_memory: a run that is held for low memory keeps its card with the reason', async ({ app, core }) => {
  const f = await failing(app, project(core));
  // Another failed run, so the digest is read again after the refusal; it does not name the held run.
  f.list = [...f.list, { ...f.list[0], id: 'n2', run: { ...f.list[0].run, label: 'Other check' } }];
  f.waiting = ['n1', 'n2'];
  await openBoard(app, core);
  const held = runCard(app).filter({ hasText: 'Nightly check' });
  await held.click();
  Object.assign(f, { refuse: LOW, held: true });
  const before = f.asked;
  await button(app, 'Run again').click();
  await expect.poll(() => f.ran).toEqual(['n1']);
  await expect.poll(() => f.asked).toBeGreaterThan(before);
  await app.waitForTimeout(500);
  await expect(detail(app).getByRole('alert')).toContainText('low on memory');
  await expect(held.locator('.wnote')).toContainText('low on memory');
  // A run that waits for memory starts by itself: nothing is left for the user.
  lastIs(f, { at: Date.now(), result: 'held', reason: 'waiting for memory' });
  await expect(held).toHaveCount(0);
});

test('failed_run_low_memory_alone: the only failed run keeps its card when it is held', async ({ app, core }) => {
  const f = await failing(app, project(core));
  await openBoard(app, core);
  await runCard(app).click();
  Object.assign(f, { refuse: LOW, held: true });
  await button(app, 'Run again').click();
  await expect(runCard(app).locator('.wnote')).toContainText('low on memory');
  await app.waitForTimeout(500);
  await expect(runCard(app)).toHaveCount(1);
  await expect(detail(app).getByRole('alert')).toContainText('low on memory');
});

test('failed_run_low_memory_paused: a held run whose schedule is paused stays away, also when another failed run has the digest read again', async ({ app, core }) => {
  const f = await failing(app, project(core));
  f.list = [...f.list, { ...f.list[0], id: 'n2', run: { ...f.list[0].run, label: 'Other check' } }];
  f.waiting = ['n1', 'n2'];
  await openBoard(app, core);
  await expect(runCard(app)).toHaveCount(2);
  const last = { at: Date.now(), result: 'held', reason: LOW };
  lastIs(f, last);
  await expect(runCard(app).filter({ hasText: 'low on memory' })).toHaveCount(1);
  const before = f.asked;
  lastIs(f, last, { paused: true });
  await expect.poll(() => f.asked).toBeGreaterThan(before);
  await app.waitForTimeout(500);
  await expect(runCard(app)).toHaveCount(1);
  await expect(runCard(app)).toContainText('Other check');
});

test('failed_run_low_memory_later: a run held after a good one brings no card back', async ({ app, core }) => {
  const f = await failing(app, project(core));
  await openBoard(app, core);
  await expect(runCard(app)).toHaveCount(1);
  lastIs(f, { at: Date.now() }); // it runs
  await expect(runCard(app)).toHaveCount(0);
  lastIs(f, { at: Date.now(), result: 'finished' });
  await app.waitForTimeout(500);
  lastIs(f, { at: Date.now(), result: 'held', reason: LOW });
  await app.waitForTimeout(500);
  await expect(runCard(app)).toHaveCount(0);
});

test('failed_run_refused_precheck: the second failure of a schedule with a check before it keeps the open card', async ({ app, core }) => {
  const f = await failing(app, project(core));
  f.list = f.list.map((s) => ({ ...s, precheck: 'test -d docs' })); // one failure: no `earlier` yet
  await openBoard(app, core);
  await runCard(app).click();
  f.refuse = 'the link list is empty';
  await button(app, 'Run again').click();
  await expect.poll(() => f.ran).toEqual(['n1']);
  await app.waitForTimeout(500);
  await expect(detail(app).getByRole('alert')).toContainText('the link list is empty');
});

test('failed_run_filters: the search, the project and Needs you only judge it as any card; the columns view stays as it is', async ({ app, core }) => {
  const p = project(core);
  await failing(app, p);
  const board = await openBoard(app, core);
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
  const search = board.locator('.bsearch input');
  await search.fill('guide');
  await expect.poll(titles(app, 'attention')).toEqual([]);
  await search.fill('no network');
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
  await search.fill('');
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemcheckbox', { name: 'Needs you only' }).click();
  await expect.poll(titles(app, 'next')).toEqual([]);
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
  await app.getByRole('menuitemradio', { name: 'View: columns' }).click();
  await expect(app.locator('.board .bcols')).toBeVisible();
  await expect(app.locator('.board')).not.toContainText('Nightly check');
});

test('failed_run_needs_you_only: a run whose session ended stays under Needs you with that filter', async ({ app, core }) => {
  const p = project(core);
  await failing(app, p, core.shell(p, 'nightly shell', '/bin/sh', '-c', 'exit 1').id);
  const board = await openBoard(app, core);
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemcheckbox', { name: 'Needs you only' }).click();
  await expect.poll(titles(app, 'next')).toEqual([]);
  expect(await titles(app, 'attention')()).toEqual(['Nightly check']);
});

test('failed_run_icon: the Board icon counts the run, before the Board opens and while it is open', async ({ app, core }) => {
  const f = await failing(app, project(core));
  const count = app.locator('.ib.r #icon-board .rcount');
  await openWindow(app, {}, core);
  await expect(count).toHaveText('1');
  await openBoard(app, core);
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
  await expect(count).toHaveText('1');
  f.waiting = [];
  f.changed();
  await expect(count).toHaveCount(0);
});

test('failed_run_paused_elsewhere: a schedule that changed takes its run away before the digest answers', async ({ app, core }) => {
  const f = await failing(app, project(core));
  await openBoard(app, core);
  await runCard(app).click();
  await expect(button(app, 'Run again')).toBeVisible();
  f.digest = new Promise(() => {}); // lost
  f.list = f.list.map((s) => ({ ...s, paused: true }));
  f.changed();
  await expect(runCard(app)).toHaveCount(0);
  await expect(detail(app)).toHaveCount(0);
});

test('failed_run_paused_and_resumed: a schedule that is again as it was does not bring back its answered run', async ({ app, core }) => {
  const f = await failing(app, project(core));
  await openBoard(app, core);
  await expect(runCard(app)).toHaveCount(1);
  const was = f.list;
  let answer = () => {};
  f.digest = new Promise((done) => (answer = done));
  f.list = was.map((s) => ({ ...s, paused: true }));
  f.changed();
  await expect(runCard(app)).toHaveCount(0);
  f.list = was;
  f.waiting = [];
  f.changed();
  await app.waitForTimeout(1500); // longer than a poll of the Board
  await expect(runCard(app)).toHaveCount(0);
  // A new failure comes with a new answer.
  f.waiting = ['n1'];
  answer();
  await expect(runCard(app)).toHaveCount(1);
});

for (const scenario of ['reconnect', 'reopen', 'late refusal', 'busy with queued read']) {
  test(`digest lifetime: ${scenario}`, async ({ app, core }) => {
    const project = core.project('orchard');
    core.windowAsk({ op: 'tree_edit', edit: { op: 'add', project, added: true } });
    mates(core, [{ id: 'lead-orchard', name: 'Chef', project, lead: true }]);
    let asked = 0;
    let disconnect = () => {};
    let room = () => {};
    let reply: (busy: boolean) => void = () => {};
    let hold = scenario !== 'reconnect';
    let connections = 0;
    await app.routeWebSocket(/\/ws$/, (ws) => {
      const server = ws.connectToServer();
      connections++;
      disconnect = () => void ws.close();
      room = () => ws.send(JSON.stringify({ event: 'room' }));
      ws.onMessage((msg) => {
        const frame = typeof msg === 'string' ? JSON.parse(msg) : null;
        const r = frame?.request;
        // Isolate the connection signal from the schedule refresh on socket open.
        if (connections > 1 && r?.op === 'schedule_list') return;
        if (r?.op !== 'task' || r.operation !== 'digest') return server.send(msg);
        asked++;
        const projects = connections === 1 ? [{ project, lead_state: 'missing' }] : [];
        reply = (busy) => ws.send(JSON.stringify(busy
          ? { id: frame.id, response: { Err: 'too many requests in flight' }, refusal: { code: 'too_many_requests' } }
          : { id: frame.id, response: { Ok: { projects, failed_runs: [] } } }));
        if (!hold) reply(false);
      });
      server.onMessage((msg) => ws.send(msg));
    });
    await app.clock.install();
    const board = await openBoard(app, core);
    const broken = board.locator(`[data-broken-lead="${project}"]`);
    await expect.poll(() => asked).toBe(1);
    if (scenario === 'reconnect') {
      await expect(broken).toBeVisible();
      hold = true;
      disconnect();
      await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toHaveCount(0);
      await app.clock.runFor(1000);
      await expect.poll(() => connections).toBe(2);
      await expect(broken).toHaveCount(0);
      await expect.poll(() => asked).toBe(2);
      reply(false);
      return;
    }
    if (scenario === 'busy with queued read') {
      room();
      await app.clock.runFor(100);
      reply(true);
      await app.clock.runFor(500);
      expect(asked).toBe(1);
      await app.clock.runFor(1000);
      await expect.poll(() => asked).toBe(2);
      return;
    }
    await app.getByRole('button', { name: 'Close Board' }).click();
    await expect(board).toHaveCount(0);
    reply(scenario === 'late refusal');
    await app.clock.runFor(1500);
    expect(asked).toBe(1);
    if (scenario === 'reopen') {
      await app.locator('#icon-board').click();
      await expect(board).toBeVisible();
      await expect.poll(() => asked).toBe(2);
      await expect(broken).toHaveCount(0);
    }
  });
}

test('digest retries a busy refusal and coalesces room follow-ups at one second', async ({ app, core }) => {
  const f = await failing(app, project(core));
  await app.clock.install();
  await openBoard(app, core);
  await expect(runCard(app)).toHaveCount(1);
  const before = f.asked;
  f.busy = true;
  f.list = f.list.map((s) => ({ ...s, run: { ...s.run, label: 'Morning check' } }));
  f.changed();
  await expect.poll(() => f.asked).toBe(before + 1);
  await app.clock.runFor(1000);
  await expect(runCard(app)).toContainText('Morning check');
  expect(f.asked).toBe(before + 2);
  f.room();
  await expect.poll(() => f.asked).toBe(before + 3);
  await app.clock.runFor(500);
  f.room();
  await expect.poll(() => f.asked).toBe(before + 4);
  await app.clock.runFor(1000);
  await expect.poll(() => f.asked).toBe(before + 5);
  await app.clock.runFor(1000);
  expect(f.asked).toBe(before + 5);
});

test('failed_run_one_question: while the digest is asked no second question goes out, and one follows for what changed', async ({ app, core }) => {
  const f = await failing(app, project(core));
  await openBoard(app, core);
  await expect(runCard(app)).toHaveCount(1);
  let answer = () => {};
  f.digest = new Promise((done) => (answer = done));
  const before = f.asked;
  for (const level of ['light', 'standard', 'light']) {
    f.list = f.list.map((s) => ({ ...s, run: { ...s.run, effort: level } }));
    f.changed();
    await app.waitForTimeout(300);
  }
  expect(f.asked - before).toBe(1);
  answer();
  await expect.poll(() => f.asked - before).toBe(2);
  await expect(runCard(app)).toHaveCount(1);
  expect(f.asked - before).toBe(2);
});

test('failed_run_lost_answer: a question without an answer ends after ten seconds, and its late answer is thrown away', async ({ app, core }) => {
  const f = await failing(app, project(core));
  await app.clock.install();
  await openBoard(app, core);
  await expect(runCard(app)).toHaveCount(1);
  let late = () => {};
  f.digest = new Promise((done) => (late = done));
  const before = f.asked;
  f.list = f.list.map((s) => ({ ...s, run: { ...s.run, label: 'Morning check' } }));
  f.changed();
  await expect.poll(() => f.asked - before).toBe(1);
  await expect(runCard(app)).toHaveCount(0);
  f.digest = undefined;
  await app.clock.runFor(16_000); // the next turn of the reader
  await expect.poll(() => f.asked - before, 'the next question goes').toBe(2);
  await expect.poll(titles(app, 'attention')).toEqual(['Morning check']);
  f.waiting = [];
  late();
  await app.waitForTimeout(500);
  expect(await titles(app, 'attention')()).toEqual(['Morning check']);
});

test('failed_run_project: the project filter names a project that has only a failed run', async ({ app, core }) => {
  project(core);
  await failing(app, core.project('nightly'));
  const board = await openBoard(app, core);
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
  await board.locator('button.bproj').click();
  await app.getByRole('option', { name: /nightly/ }).click();
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
  await expect.poll(titles(app, 'next')).toEqual([]);
});

test('failed_run_held: a run that fails while the pointer is on the Board waits until the pointer leaves', async ({ app, core }) => {
  const p = project(core);
  const f = await failing(app, p);
  f.waiting = [];
  await openBoard(app, core);
  await expect.poll(titles(app, 'next')).toEqual(['Write the guide']);
  await col(app, 'next').locator('.wcard').hover();
  await expect(app.locator('.board')).toHaveAttribute('data-held', 'true');
  f.waiting = ['n1'];
  f.changed();
  await app.waitForTimeout(1500); // longer than a poll of the Board
  expect(await titles(app, 'attention')()).toEqual([]);
  await app.mouse.move(2, 2);
  await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
});

for (const theme of ['light', 'dark'] as const)
  test(`failed_run_look_${theme}: the reason stands in the colour of a failure under a title in the colour of text`, async ({ app, core }) => {
    const p = project(core);
    await failing(app, p);
    await app.emulateMedia({ colorScheme: theme });
    await openBoard(app, core);
    await expect.poll(titles(app, 'attention')).toEqual(['Nightly check']);
    const [reason, title, error, text] = await runCard(app).evaluate((card) => {
      const of = (value: string) => {
        const probe = card.appendChild(document.createElement('i'));
        probe.style.color = value;
        const { color } = getComputedStyle(probe);
        probe.remove();
        return color;
      };
      const color = (q: string) => getComputedStyle(card.querySelector(q)!).color;
      return [color('.wnote'), color('.wtt'), of('var(--error)'), of('var(--text)')];
    });
    expect({ reason, title }).toEqual({ reason: error, title: text });
    await expect(runCard(app).locator('.bdot[data-s="bad"]')).toBeVisible();
  });
