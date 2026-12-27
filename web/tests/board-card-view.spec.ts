// The Board card's detail as the locked mockup draws it: the head on every tab, the lines that the Lead wrote with writer
// and age, the newest fact, the steps, the claimed result beside the receipt, the notes, and a terminal to read.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test, type Core } from './fixtures';
import { busyShell, cardOf, openBoard, overlay, seed } from './fixtures/board/coord';
import { stepsOf } from '../src/board/steps';
import type { PrView } from '../src/api';
import type { Card } from '../src/board/model';
import type { TaskView } from '../src/lead/tasks';

const MIN = 60_000;
type Json = Record<string, unknown>;
const line = (text: string, at: number, more: Json = {}) => ({ text, by: 'lead-1', name: 'Rowan', role: 'lead', at, ...more });

function ledger(core: Core, ...tasks: Json[]) {
  const now = Date.now();
  const full = tasks.map((task) => ({ created: now - 90 * MIN, updated: now - MIN, ...task }));
  fs.writeFileSync(path.join(core.home, 'ledger.json'), JSON.stringify({ version: 1, next: 9, tasks: full }));
}
const detail = (app: Page) => app.getByRole('complementary', { name: 'Card detail' });
const tab = (app: Page, name: string) => detail(app).getByRole('tab', { name });
const openCard = async (app: Page, title: string) => {
  await cardOf(app, title).locator('.bmain').click();
  await expect(detail(app)).toBeVisible();
};

function told(core: Core, more: Json = {}) {
  const p = core.project('demo');
  const worker = busyShell(core, p, 'builder');
  const now = Date.now();
  ledger(core, {
    id: 't1', place: p, title: 'Sort the list by date', accept: ['New items stand first', 'An empty list says so'],
    worktrees: [path.join(p, 'wt')],
    seats: [{ session: worker.id, name: 'builder', role: 'builder', writes: true, at: now - 60 * MIN }],
    lines: {
      goal: line('The newest item is easy to find.', now - 50 * MIN),
      now: line('The sort works, the empty list is left.', now - 4 * MIN),
      next: line('A reviewer reads the change.', now - 4 * MIN, { by: 'user', name: 'user', role: 'owner' }),
    },
    notes: [line('Sorted in the page, because the list is short.', now - 30 * MIN, { outside: 'web' })],
    ...more,
  });
  return { p, worker, now };
}

test('card_view_task_parts: goal, now, next, acceptance and notes stand on a task card with writer and age', async ({ app, core }) => {
  told(core);
  await openBoard(app, core);
  await openCard(app, 'Sort the list by date');
  const d = detail(app);
  await expect(d.locator('.wd-now')).toContainText('The sort works, the empty list is left.');
  await expect(d.locator('.wd-now')).toContainText('Written by Rowan (lead) · 4m');
  const part = (name: string) => d.getByRole('region', { name, exact: true });
  await expect(part('Goal')).toContainText('The newest item is easy to find.');
  await expect(part('Goal').getByRole('listitem')).toHaveText(['New items stand first', 'An empty list says so']);
  await expect(part('Goal').locator('svg')).toHaveCount(0); // no circle that looks like open work, no tick
  await expect(part('Next')).toContainText('A reviewer reads the change.');
  await expect(part('Next')).toContainText('Written by you · 4m');
  await expect(part('Next').locator('.wd-open-work li')).toHaveText('worker builder (working)'); // the name, not the session id
  await expect(part('Notes')).toContainText('Sorted in the page, because the list is short.');
  // What the writer had read from outside: the words of the decision cards.
  await expect(part('Notes').locator('[data-after-reading="web"]')).toHaveText('after reading: web');
  await expect(part('Goal').locator('[data-after-reading]')).toHaveCount(0);
  await expect(d.locator('.wd-steps [data-step="build"]')).toHaveAttribute('data-at', 'now');
  for (const s of ['plan', 'review', 'gate', 'landed']) await expect(d.locator('.wd-steps [data-step="' + s + '"]')).not.toHaveAttribute('data-at');
});

test('card_view_newest_fact: a newer report stands before an older Now, the result stays claimed beside its receipt', async ({ app, core }) => {
  const p = core.project('demo');
  const worker = core.shell(p, 'builder');
  const now = Date.now();
  ledger(core, {
    id: 't1', place: p, title: 'Sort the list by date', worktrees: [path.join(p, 'wt')],
    seats: [{ session: worker.id, name: 'builder', role: 'builder', writes: true, at: now - 60 * MIN }],
    lines: { now: line('The work starts.', now - 40 * MIN) },
    signal: { by: worker.id, outcome: 'done', note: 'both lists are sorted', at: now - 5 * MIN },
    receipt: { sha: 'abcdef1234567', command: 'make check', result: '12 passed', by: 'seat' },
  });
  await openBoard(app, core);
  await openCard(app, 'Sort the list by date');
  const rows = detail(app).locator('.wd-now > div');
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toContainText('builder · 5m');
  await expect(rows.nth(1)).toContainText('The work starts.');
  const proof = detail(app).locator('.wd-proof');
  await expect(proof.locator('.wd-claim')).toContainText('Result · claimed');
  await expect(proof.locator('.wd-claim')).toContainText('both lists are sorted');
  await expect(proof.locator('.wd-claim')).not.toContainText('abcdef1');
  await expect(proof).toContainText('abcdef1 · make check · 12 passed');
});

test('card_view_head_every_tab: title, state and agent stand on Details, History and Terminal, on a task card and a session card', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const { p } = told(core);
  core.shell(p, 'free-shell');
  const board = await openBoard(app, core);
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemcheckbox', { name: 'Show idle' }).click();
  await app.keyboard.press('Escape');
  for (const [title, state] of [['Sort the list by date', 'Working'], ['free-shell', 'Idle']]) {
    await board.locator('.wcard').filter({ hasText: title }).click();
    await expect(detail(app).getByRole('tab')).toHaveText(['Details', 'History', 'Terminal']);
    for (const name of ['Details', 'History', 'Terminal']) {
      await tab(app, name).click();
      await expect(detail(app).getByRole('heading', { name: title })).toBeVisible();
      await expect(detail(app).locator('.wd-badge')).toBeVisible();
      await expect(detail(app).locator('.wd-badge')).toContainText(state);
      await expect(detail(app).locator('.wd-ribbon [data-fact="agent"]')).toBeVisible();
      await expect(detail(app).locator('.wd-ribbon [data-fact="agent"]')).toHaveText('Shell');
    }
  }
});

test('card_view_terminal_reads_only: the Terminal tab shows the screen of the session and sends it no key', async ({ app, core }) => {
  const p = core.project('demo');
  const worker = core.shell(p, 'builder', '/bin/sh', '-c', 'echo screen-of-the-builder; exec cat');
  seed(core, [{ id: 'c1', title: 'Watch it', column: 'working', attachments: [{ session_id: worker.id, role: 'build' }] }, { id: 'c2', title: 'No seat', column: 'working' }]);
  await openBoard(app, core);
  await openCard(app, 'Watch it');
  await expect(detail(app).locator('.term')).toHaveCount(0); // drawn only while its tab shows
  await tab(app, 'Terminal').click();
  const term = detail(app).locator('.tdrawer-term');
  await expect(term).toContainText('screen-of-the-builder');
  await term.locator('.term').click();
  await app.keyboard.type('typed-here');
  await app.waitForTimeout(300);
  await expect(term).not.toContainText('typed-here');
  await app.keyboard.press('Escape');
  await expect(detail(app)).toHaveCount(0);
  await openCard(app, 'No seat');
  await tab(app, 'Terminal').click();
  await expect(detail(app).getByRole('tabpanel', { name: 'Terminal' })).toHaveText('No agent attached');
});

test('card_view_move_key_shows: on History the move key says itself, and the state in the head follows the move', async ({ app, core }) => {
  seed(core, [{ id: 'c1', title: 'Move me', column: 'todo' }]);
  await openBoard(app, core);
  await openCard(app, 'Move me');
  await tab(app, 'History').click();
  await expect(detail(app).locator('.wd-hints')).toBeVisible();
  await expect(detail(app).locator('.wd-badge')).toHaveText('To do');
  await app.keyboard.press('Meta+BracketRight');
  await expect(detail(app).locator('.wd-badge')).toContainText('Working');
  await expect(detail(app).locator('.wd-badge')).toBeVisible();
});

test('card_view_resting_reviewer: a reviewer between turns has no verdict yet, and it is the next actor', async ({ app, core }) => {
  told(core);
  await overlay(app, { board: (b) => ({ ...b, cards: (b.cards as Card[]).map((c) => (c.id === 't1' ? { ...c, item_status: 'review', waits_for: 'reviewer', why: 'reviewer resting, no verdict yet' } : c)) }) });
  await openBoard(app, core);
  await openCard(app, 'Sort the list by date');
  await expect(detail(app).locator('.wd-why')).toHaveText('reviewer resting, no verdict yet');
  await expect(detail(app)).not.toContainText('stopped');
  await expect(detail(app).getByRole('region', { name: 'Next', exact: true })).toContainText('Reviewer');
});

test('card_view_narrow: nothing is pushed sideways in a narrow window', async ({ app, core }) => {
  told(core, { title: 'Sort the list by date' });
  await app.setViewportSize({ width: 700, height: 800 });
  await openBoard(app, core);
  await openCard(app, 'Sort the list by date');
  expect(await detail(app).evaluate((e) => [e, ...e.querySelectorAll('.wdb, .wdhead')].map((x) => x.scrollWidth - x.clientWidth).filter((n) => n > 0))).toEqual([]);
});

test('card_view_question_of_its_own_task: a question shows on the open task of its session, never on a closed one', async ({ app, core }) => {
  const p = core.project('demo');
  const s = core.agent(p, 'builder', 'go');
  const now = Date.now();
  const seat = (at: number) => ({ place: p, seats: [{ session: s.id, name: 'builder', role: 'builder', writes: true, at }] });
  ledger(
    core,
    { ...seat(now - 60 * MIN), id: 't1', title: 'Finished work', worktrees: [path.join(p, 'wt')], closed: { at: now - 30 * MIN, how: 'done' } },
    { ...seat(now - 20 * MIN), id: 't2', title: 'Present work', worktrees: [path.join(p, 'wt2')] },
  );
  fs.writeFileSync(path.join(p, 'go'), '');
  await openBoard(app, core);
  await openCard(app, 'Present work');
  await expect(detail(app).locator('.wd-now')).toContainText('builder asks');
  await openCard(app, 'Finished work');
  await expect(detail(app).getByRole('heading', { name: 'Finished work' })).toBeVisible();
  await expect(detail(app).locator('.wd-now')).toContainText('closed (done)');
  await expect(detail(app).locator('.wd-now')).not.toContainText('asks');
  await expect(detail(app).getByRole('button', { name: 'Answer in Decisions' })).toHaveCount(0);
});

test('card_view_question_shared: with two open tasks for one session no card says whose question it is', async ({ app, core }) => {
  const p = core.project('demo');
  const s = core.agent(p, 'builder', 'go');
  const now = Date.now();
  const seats = [{ session: s.id, name: 'builder', role: 'builder', writes: true, at: now - 20 * MIN }];
  ledger(core, { place: p, seats, id: 't1', title: 'One', worktrees: [path.join(p, 'wt')] }, { place: p, seats, id: 't2', title: 'Two', worktrees: [path.join(p, 'wt2')] });
  fs.writeFileSync(path.join(p, 'go'), '');
  await openBoard(app, core);
  await openCard(app, 'One');
  await expect(detail(app).locator('.wd-badge')).toContainText(/needs (you|decision)/i);
  await expect(detail(app).locator('.wd-now')).not.toContainText('asks');
});

test('card_view_closed_drops_old_now: a finished card keeps the close and drops the older Now', async ({ app, core }) => {
  const now = Date.now();
  told(core, { closed: { at: now - MIN, how: 'done' } });
  await openBoard(app, core);
  await openCard(app, 'Sort the list by date');
  await expect(detail(app).locator('.wd-now > div')).toHaveCount(1);
  await expect(detail(app).locator('.wd-now')).toContainText('closed (done)');
});

/** Changes the one task's card in each board reply. */
const patched = (app: Page, patch: (c: Card) => object, ops = {}) =>
  overlay(app, { ops, board: (b) => ({ ...b, cards: (b.cards as Card[]).map((c) => (c.id === 't1' ? { ...c, ...patch(c) } : c)) }) });
const settled = (note: string) => ({ signal: { by: 'gone', outcome: 'done', note, at: Date.now() - 5 * MIN } });

test('card_view_older_core_result: an older core without the result field keeps the result of the worker as a claim', async ({ app, core }) => {
  told(core, settled('12 regressions found'));
  await patched(app, () => ({ result: undefined, newest_fact: undefined, lines: undefined, notes: undefined }));
  await openBoard(app, core);
  await openCard(app, 'Sort the list by date');
  await expect(detail(app).locator('.wd-proof .wd-claim')).toContainText('Result · claimed');
  await expect(detail(app).locator('.wd-proof .wd-claim')).toContainText('12 regressions found');
});

test('card_view_result_as_written: a result without its outcome still opens, and the words of the worker keep their signs', async ({ app, core }) => {
  told(core, settled('__init__ failed'));
  await patched(app, (c) => ({ result: { ...c.result, outcome: undefined } }));
  await openBoard(app, core);
  await openCard(app, 'Sort the list by date');
  await expect(detail(app).locator('.wd-claim')).toContainText('Result · claimed');
  await expect(detail(app).locator('.wd-claim')).toContainText('__init__ failed');
});

test('card_view_other_pr: when the first pull request leaves the task, its facts leave with it', async ({ app, core }) => {
  const pr = (number: number) => ({ kind: 'pr', repo: 'nunchiro/nunchiro', number, seen: 'open', seen_at: Date.now() });
  const url = (n: number) => `https://github.com/nunchiro/nunchiro/pull/${n}`;
  let links = [pr(11), pr(12)];
  told(core);
  await patched(app, () => ({ links }), {
    // The second one never loads: its card must not keep the first one's facts meanwhile.
    pr_view: (r: Json) => (r.url === url(11) ? { view: { url: url(11), number: 11, title: 'First', state: 'MERGED', draft: false, head: 'a'.repeat(40), checks: 'pass', additions: 120, deletions: 34, labels: [], reviewers: [], timeline: [], files: [] } } : undefined),
  });
  await openBoard(app, core);
  await openCard(app, 'Sort the list by date');
  await expect(detail(app).locator('.wd-proof .bprn')).toContainText('Merged #11');
  links = [pr(12)];
  await expect(detail(app).locator('.wd-proof .bprn')).toContainText('Open #12');
  await expect(detail(app).locator('.wd-proof')).not.toContainText('#11');
});

test('card_view_move_key_in_terminal: the move key works while the terminal to read has the focus', async ({ app, core }) => {
  const p = core.project('demo');
  const worker = core.shell(p, 'builder', '/bin/sh', '-c', 'echo ready-here; exec cat');
  seed(core, [{ id: 'c1', title: 'Move me', column: 'todo', attachments: [{ session_id: worker.id, role: 'build' }] }]);
  await openBoard(app, core);
  await openCard(app, 'Move me');
  await tab(app, 'Terminal').click();
  await expect(detail(app).locator('.tdrawer-term')).toContainText('ready-here');
  await detail(app).locator('.term').click();
  await app.keyboard.press('Meta+BracketRight');
  await expect(detail(app).locator('.wd-badge')).toContainText('Working');
});

test('card_view_long_title: a long title leaves room for the details in a short window', async ({ app, core }) => {
  const title = '목록을날짜순으로정렬하기'.repeat(30);
  told(core, { title });
  await app.setViewportSize({ width: 700, height: 480 });
  const board = await openBoard(app, core);
  await board.locator('.bcard .bmain').first().click();
  await expect(detail(app)).toBeVisible();
  expect(await detail(app).locator('.wdb:not([hidden])').evaluate((e) => e.clientHeight)).toBeGreaterThan(100);
});

test('card_view_status_below_tabs: the status line stands below the tabs, as in the mockup', async ({ app, core }) => {
  told(core);
  await openBoard(app, core);
  await openCard(app, 'Sort the list by date');
  const tabs = (await detail(app).getByRole('tablist').boundingBox())!;
  expect((await detail(app).locator('.wd-ribbon').boundingBox())!.y).toBeGreaterThanOrEqual(tabs.y + tabs.height);
});

test('card_view_steps_from_facts: a step is marked only by a stored fact about this work', () => {
  const card = { id: 't1', source: 'item', links: [], receipt: null, receipt_by: null } as unknown as Card;
  const task = { id: 't1', state: 'working', seats: [{ writes: true }] } as unknown as TaskView;
  const closed = (how: string, open_work = false) => ({ ...task, closed: { at: 9, how, open_work } });
  expect(stepsOf(card, task, null)).toEqual(['', 'now', '', '', '']);
  expect(stepsOf(card, { ...task, seats: [] }, null)).toEqual(['', '', '', '', '']);
  const pass = { revision: 'r', pass: true, by: 'x', name: 'x', at: 5 };
  expect(stepsOf(card, { ...task, review: pass }, null)).toEqual(['', 'done', 'now', '', '']);
  expect(stepsOf(card, { ...task, review: pass, stale: true }, null)).toEqual(['', 'now', '', '', '']);
  expect(stepsOf({ ...card, item_status: 'needs_you' }, task, null)).toEqual(['', 'you', '', '', '']);
  // Build: the close alone says nothing about it; the reported result does, until a later review asks for changes.
  const done = { ...card, result: { outcome: 'done', note: '', at: 4, name: 'x' } } as Card;
  expect(stepsOf(card, closed('done', true), null)).toEqual(['', '', '', '', '']);
  expect(stepsOf(card, closed('dropped'), null)).toEqual(['', '', '', '', '']);
  expect(stepsOf(done, closed('done', true), null)).toEqual(['', 'done', '', '', '']);
  expect(stepsOf(done, { ...closed('done', true), review: { ...pass, pass: false } }, null)).toEqual(['', '', '', '', '']);
  expect(stepsOf(card, closed('merged'), null)).toEqual(['', 'done', '', '', 'done']);
  // Gate: a receipt of the core for the commit that the one pull request has now; not known is not marked.
  const pr = { kind: 'pr', repo: 'a/b', number: 1, seen: 'open', seen_at: 1 };
  const proved = { ...card, links: [pr], receipt: { sha: 'abcdef1', command: 'c', result: 'ok' }, receipt_by: 'core' } as Card;
  const at = (head: string) => ({ head, checks: 'pass' }) as PrView;
  expect(stepsOf(proved, task, at('abcdef1234'))).toEqual(['', 'done', '', 'now', '']);
  expect(stepsOf(proved, task, at('bbbbbbb234'))).toEqual(['', 'now', '', '', '']);
  expect(stepsOf(proved, closed('done', true), at('bbbbbbb234'))).toEqual(['', '', '', '', '']);
  expect(stepsOf(proved, closed('done', true), at('abcdef1234'))).toEqual(['', 'done', '', 'done', '']);
  expect(stepsOf(proved, closed('done', true), null)).toEqual(['', '', '', '', '']);
  expect(stepsOf({ ...proved, receipt_by: 'seat' }, task, at('abcdef1234'))).toEqual(['', 'now', '', '', '']);
  expect(stepsOf({ ...proved, links: [pr, { ...pr, number: 2 }] } as Card, task, at('abcdef1234'))).toEqual(['', 'now', '', '', '']);
});
