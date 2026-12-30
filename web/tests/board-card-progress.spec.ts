// What an open task says about its work on its card in the watch view: its pull request as the last look saw it, and the
// five steps. Both come from what the window already reads, so the number of cards adds no request.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test, type Core } from './fixtures';
import { busyShell, openBoard, overlay } from './fixtures/board/coord';

const MIN = 60_000;
type Json = Record<string, unknown>;

// The shared fixture opens every spec in the columns view; this one is about the watch view.
test.beforeEach(async ({ app }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
});

const card = (app: Page, title: string) => app.locator('.board .wcard').filter({ has: app.locator('.wtt', { hasText: new RegExp(`^${title}$`) }) });
const pr = (number: number, seen: string) => ({ kind: 'pr', repo: 'nunchiro/nunchiro', number, seen, seen_at: Date.now() });

/** Two tasks at work, one with a question, one that waits for another, one finished. */
function work(core: Core) {
  const p = core.project('demo');
  const now = Date.now();
  const seat = (name: string, s: { id: string }) => ({ session: s.id, name, role: 'builder', writes: true, at: now - 60 * MIN });
  const task = (id: string, title: string, more: Json) => ({ id, place: p, title, created: now - 90 * MIN, updated: now - MIN, worktrees: [path.join(p, id)], ...more });
  const tasks = [
    task('t1', 'Sort the list', { seats: [seat('one', busyShell(core, p, 'one'))], links: [pr(902, 'draft')] }),
    task('t2', 'Show the total', { seats: [seat('two', busyShell(core, p, 'two'))], links: [pr(903, 'open'), pr(904, 'open')] }),
    task('t3', 'Name the page', { seats: [seat('three', core.shell(p, 'three'))], links: [pr(905, 'draft')], ask: { id: 'a1', text: 'Which name?', by: 'x', at: now - 5 * MIN } }),
    task('t4', 'Print the list', { after: ['t1'] }),
    task('t5', 'Old work', { links: [pr(900, 'open')], closed: { at: now - 10 * MIN, how: 'done' } }),
  ];
  fs.writeFileSync(path.join(core.home, 'ledger.json'), JSON.stringify({ version: 1, next: 9, tasks }));
}

/** The most task lists of the window that waited for an answer at one time, from here on. */
function taskLists(app: Page) {
  const seen = { lists: 0 };
  const open = new Set<unknown>();
  app.on('websocket', (ws) => {
    ws.on('framesent', ({ payload }) => {
      if (typeof payload !== 'string') return;
      const { id, request } = JSON.parse(payload) as { id?: unknown; request?: Json };
      if (request?.op === 'task' && request.operation === 'list') seen.lists = Math.max(seen.lists, open.add(id).size);
    });
    ws.on('framereceived', ({ payload }) => {
      if (typeof payload === 'string') open.delete((JSON.parse(payload) as { id?: unknown }).id);
    });
  });
  return seen;
}

test('board_card_pull_request: an open task names its pull request, with a state only when the last look knows it', async ({ app, core }) => {
  work(core);
  const head = 'a'.repeat(40);
  const looks: Record<number, Json> = {
    902: { state: 'draft', checks: 'fail', head },
    903: { state: 'merged', checks: 'pass', head },
    904: { state: 'open', checks: 'pending', head },
  };
  const asked: string[] = [];
  const ask = (r: Json) => void asked.push(String(r.op));
  await overlay(app, {
    board: (b) => ({ ...b, cards: (b.cards as Json[]).map((c) => ({ ...c, links: (c.links as Json[] | undefined)?.map((l) => ({ ...l, now: looks[l.number as number] })) })) }),
    ops: { pr_view: ask, pr_chip: ask },
  });
  await openBoard(app, core);
  const line = (title: string) => card(app, title).locator('.wpr');
  await expect(line('Sort the list')).toHaveText('#902 Draft');
  await expect(line('Show the total')).toHaveText('#904 Checks running'); // the open one, not the first one
  // The link was made as a draft and nobody looked since: what it is now is not known.
  await expect(line('Name the page')).toHaveText('#905');
  await expect(line('Print the list')).toHaveCount(0);
  await expect(card(app, 'Old work')).toBeVisible();
  await expect(line('Old work')).toHaveCount(0);
  for (const [checks, words] of [['fail', 'Checks fail'], ['pass', 'Checks pass'], ['none', 'Open']]) {
    looks[904] = { state: 'open', checks, head };
    await expect(line('Show the total')).toHaveText(`#904 ${words}`);
  }
  looks[904] = { state: 'merged', checks: 'pass', head };
  await expect(line('Show the total')).toHaveText('#904 Merged');
  expect(asked).toEqual([]);
});

test('board_card_checks_step: the checks of Nunchiro count on the card only for the commit that the pull request has now', async ({ app, core }) => {
  work(core);
  let head = 'abcdef1'.padEnd(40, '0');
  await overlay(app, {
    board: (b) => ({
      ...b,
      cards: (b.cards as Json[]).map((c) =>
        c.id === 't1' ? { ...c, receipt: { sha: 'abcdef1', command: 'make check', result: 'ok' }, receipt_by: 'core', links: [{ ...pr(902, 'open'), now: { state: 'open', checks: 'pass', head } }] } : c,
      ),
    }),
  });
  await openBoard(app, core);
  const at = () => card(app, 'Sort the list').locator('.wsteps > i').evaluateAll((all) => all.map((e) => e.getAttribute('data-at') ?? ''));
  await expect.poll(at).toEqual(['', 'done', '', 'now', '']);
  head = 'b'.repeat(40);
  await expect.poll(at).toEqual(['', 'now', '', '', '']);
});

test('board_card_steps: a task at work shows five step bars, as its detail does, and one read serves all cards', async ({ app, core }) => {
  work(core);
  const seen = taskLists(app);
  await openBoard(app, core);
  const at = (title: string) => card(app, title).locator('.wsteps > i').evaluateAll((all) => all.map((e) => e.getAttribute('data-at') ?? ''));
  await expect.poll(() => at('Sort the list')).toEqual(['', 'now', '', '', '']);
  await expect.poll(() => at('Show the total')).toEqual(['', 'now', '', '', '']);
  await expect.poll(() => at('Name the page')).toEqual(['', 'you', '', '', '']);
  await expect(card(app, 'Sort the list').locator('.wsteps')).toHaveAttribute('title', 'Build · now');
  // Not at work, or finished: no bars.
  await expect(card(app, 'Print the list')).toBeVisible();
  await expect(card(app, 'Print the list').locator('.wsteps')).toHaveCount(0);
  await expect(card(app, 'Old work').locator('.wsteps')).toHaveCount(0);
  expect(seen.lists).toBe(1); // three cards at work, never two reads at one time
  await card(app, 'Sort the list').click();
  await expect(app.getByRole('complementary', { name: 'Card detail' }).locator('.wd-steps [data-step="build"]')).toHaveAttribute('data-at', 'now');
});
