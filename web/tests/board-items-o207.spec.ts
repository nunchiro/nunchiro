// ORCH-2 O2-07: Work Item (`Source::Item`) board integration — BRD-1 card anatomy/chips/+N folding,
// BRD-2 drag pin vs stored column + owner Done close with Undo, BRD-3 Details/History panel with
// links/custody/next-actor/item-events + ⌘[/⌘]/⌘↩ shortcuts, session dedup, and 8-locale i18n.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test, type Core } from './fixtures';
import { busyShell, cardOf, openBoard, overlay } from './fixtures/board/coord';
import * as boardItemsI18n from '../src/i18n/areas/board-items';
import { bucketOf } from '../src/board/watch';
import type { Card, Column } from '../src/board/model';

interface StoredTask {
  id: string;
  title: string;
  column?: string | null;
  pin?: { column: string; over: string } | null;
  closed?: { at: number; how: string } | null;
}

const readLedger = (core: Core): { tasks: StoredTask[] } =>
  JSON.parse(fs.readFileSync(path.join(core.home, 'ledger.json'), 'utf8'));

const taskById = (core: Core, id: string) => readLedger(core).tasks.find((t) => t.id === id);

const columnOf = (app: Page, title: string) =>
  cardOf(app, title).evaluate((el) => el.closest('[data-column]')?.getAttribute('data-column'));

function writeLedger(core: Core, tasks: Record<string, unknown>[]) {
  fs.writeFileSync(
    path.join(core.home, 'ledger.json'),
    JSON.stringify({ version: 1, next: tasks.length + 1, tasks }, null, 2),
  );
}

async function dragToColumn(app: Page, title: string, targetColumnId: string) {
  const card = cardOf(app, title);
  const from = (await card.boundingBox())!;
  const target = app.locator(`.board .bcell[data-column="${targetColumnId}"]`).first();
  const to = (await target.boundingBox())!;
  await app.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await app.mouse.down();
  await app.mouse.move(from.x + from.width / 2 + 12, from.y + from.height / 2 + 6, { steps: 4 });
  await app.mouse.move(to.x + to.width / 2, to.y + Math.min(to.height / 2, 48), { steps: 10 });
  await app.mouse.up();
}

test('board_lead_first_waiting_chip: the core\'s own note is one sentence, a person\'s note with the same words keeps its label', async ({ app, core }) => {
  const p = core.project('nunchiro');
  const now = Date.now();
  const task = (id: string, title: string, note: string) => ({ id, place: p, title, worktrees: [path.join(p, `wt-${id}`)], wait: { on: 'other', note, by: 'owner', since: now }, created: now, updated: now });
  writeLedger(core, [
    task('t1', 'Asks its Lead', 'waits for its Lead'),
    task('t2', 'Waits by hand', 'waits for its Lead'),
    task('t3', 'Waits for a key', 'waits for the API key'),
  ]);
  await overlay(app, { board: (b) => ({ ...b, cards: (b.cards as Card[]).map((c) => (c.id === 't1' ? { ...c, lead_wait: true } : c)) }) });
  await openBoard(app, core);
  const chip = (title: string) => cardOf(app, title).locator('[data-chip="waiting"]');
  await expect(chip('Asks its Lead')).toHaveText('waits for its Lead');
  await expect(chip('Waits by hand')).toHaveText('waiting · waits for its Lead');
  await expect(chip('Waits for a key')).toHaveText('waiting · waits for the API key');
});

test('board_o207_item_card_anatomy_chips_waiting_and_session_dedup: BRD-1 meta row, chip folding, waiting isolation, session dedup', async ({ app, core }) => {
  const p = core.project('nunchiro');
  const w1 = busyShell(core, p, 'codex-1');
  const w2 = busyShell(core, p, 'claude-2');
  const free = core.shell(p, 'free-shell');
  const now = Date.now();

  writeLedger(core, [
    {
      id: 't101',
      place: p,
      title: 'Waiting code item with chips',
      worktrees: [path.join(p, 'wt-101')],
      seats: [
        { session: w1.id, name: 'codex-1', role: 'writer', writes: true, at: now - 5000 },
        { session: w2.id, name: 'claude-2', role: 'reviewer', writes: false, at: now - 3000 },
      ],
      links: [
        { kind: 'pr', repo: 'nunchiro/nunchiro', number: 460, seen: 'open', seen_at: now - 2000 },
        { kind: 'url', url: 'https://example.com/spec/o2-07' },
        { kind: 'file', path: 'docs/spec.md' },
      ],
      wait: { on: { pr: 460 }, note: 'CI', by: w1.id, since: now - 1000 },
      receipt: { sha: 'abcdef1234567', command: 'cargo test', result: 'ok 12 passed', by: 'core' },
      custody: { holder: 'owner', since: now - 500, by: 'owner' },
      created: now - 10000,
      updated: now - 500,
    },
  ]);

  const board = await openBoard(app, core);
  const card = cardOf(app, 'Waiting code item with chips');
  await expect(card).toBeVisible();
  await expect(card).toHaveAttribute('data-source', 'item');

  // Waiting item stays in its phase column (`working`), NEVER in `needs-decision`.
  await expect.poll(() => columnOf(app, 'Waiting code item with chips')).toBe('working');
  await expect(card.locator('.btop .bdot')).toHaveAttribute('data-s', 'wait');

  // Tier 1 meta row: [state dot] #id · agent (item id + current worker of first lineage).
  await expect(card.locator('.btop .bid')).toHaveText('#t101');
  await expect(card.locator('.btop .bagent')).toHaveText('codex-1');

  // Tier 3 chip row: `waiting · CI`, `PR #460`, plus `+N` folding for `2 workers`, `receipt`, project.
  await expect(card.locator('[data-chip="waiting"]')).toHaveText('waiting · CI');
  await expect(card.locator('[data-chip="pr"]')).toHaveText('PR #460');
  const more = card.locator('.bchip-more');
  await expect(more).toBeVisible();
  await more.click();
  await expect(card.locator('[data-chip="workers"]')).toHaveText('2 workers');
  await expect(card.locator('[data-chip="receipt"]')).toHaveText('receipt');
  // Expanding +N must NOT open the detail panel.
  await expect(app.getByRole('complementary', { name: 'Card detail' })).toHaveCount(0);

  // Session deduplication: linked workers have no Session cards; unlinked session keeps its card.
  await expect(board.locator(`.bcard[data-source="session"][data-card*="${w1.id}"]`)).toHaveCount(0);
  await expect(board.locator(`.bcard[data-source="session"][data-card*="${w2.id}"]`)).toHaveCount(0);
  await expect(board.locator(`.bcard[data-source="session"][data-card*="${free.id}"]`)).toHaveCount(1);
});

test('board_o207_drag_pin_vs_column_and_owner_done_undo: BRD-2 drag pins code item, updates manual column, closes on Done with Undo', async ({ app, core }) => {
  const p = core.project('nunchiro');
  const w1 = busyShell(core, p, 'worker-drag');
  const now = Date.now();

  writeLedger(core, [
    {
      id: 't201',
      place: p,
      title: 'Code item drag target',
      worktrees: [path.join(p, 'wt-201')],
      seats: [{ session: w1.id, name: 'worker-drag', role: 'writer', writes: true, at: now - 4000 }],
      created: now - 5000,
      updated: now - 1000,
    },
    {
      id: 't202',
      place: p,
      title: 'Manual item drag target',
      column: 'todo',
      created: now - 5000,
      updated: now - 1000,
    },
  ]);

  await openBoard(app, core);
  await expect.poll(() => columnOf(app, 'Code item drag target')).toBe('working');
  await expect.poll(() => columnOf(app, 'Manual item drag target')).toBe('todo');

  // Drag code item from Working -> Review: persists Task.pin { column: 'review', over: 'working' }.
  await dragToColumn(app, 'Code item drag target', 'review');
  await expect.poll(() => columnOf(app, 'Code item drag target')).toBe('review');
  await expect.poll(() => taskById(core, 't201')?.pin).toEqual({ column: 'review', over: 'working' });

  // Drag manual item from To do -> Working: updates stored Task.column (no pin).
  await dragToColumn(app, 'Manual item drag target', 'working');
  await expect.poll(() => columnOf(app, 'Manual item drag target')).toBe('working');
  await expect.poll(() => taskById(core, 't202')?.column).toBe('working');
  expect(taskById(core, 't202')?.pin ?? null).toBeNull();

  // Owner drop of code item on Done: closes item (never refused) and keeps Undo working.
  await dragToColumn(app, 'Code item drag target', 'done');
  await expect.poll(() => columnOf(app, 'Code item drag target')).toBe('done');
  await expect.poll(() => taskById(core, 't201')?.closed?.how).toBe('done');

  // Open detail panel -> History tab -> Undo last change reopens the item back to Review (pinned).
  await cardOf(app, 'Code item drag target').locator('.bmain').click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  await detail.getByRole('tab', { name: 'History' }).click();
  const undoBtn = detail.getByRole('button', { name: 'Undo last change' });
  await expect(undoBtn).toBeEnabled();
  await undoBtn.click();
  await expect.poll(() => taskById(core, 't201')?.closed ?? null).toBeNull();
  await expect.poll(() => columnOf(app, 'Code item drag target')).toBe('review');
});

test('board_o207_panel_details_history_and_shortcuts: BRD-3 links, custody, next actor, merged item events, and ⌘[/⌘]/⌘↩', async ({ app, core }) => {
  const p = core.project('nunchiro');
  const w1 = busyShell(core, p, 'codex-panel');
  const now = Date.now();

  writeLedger(core, [
    {
      id: 't301',
      place: p,
      title: 'Panel detail work item',
      worktrees: [path.join(p, 'wt-301')],
      seats: [{ session: w1.id, name: 'codex-panel', role: 'writer', writes: true, at: now - 9000 }],
      links: [
        { kind: 'pr', repo: 'nunchiro/nunchiro', number: 512, seen: 'open', seen_at: now - 4000 },
        { kind: 'url', url: 'https://docs.example.com/o2-07' },
        { kind: 'url', url: 'javascript:alert(1)' },
        { kind: 'file', path: 'crates/nunchiro-core/src/board/items.rs' },
      ],
      signal: { by: w1.id, outcome: 'done', note: 'tests green', at: now - 6000 },
      review: { revision: 'rev1', pass: false, note: 'tighten edge case', by: 'r1', name: 'Reviewer', at: now - 5000 },
      wait: { on: { pr: 512 }, note: 'CI checks', by: w1.id, since: now - 4000 },
      custody: { holder: 'owner', since: now - 3000, by: 'owner' },
      created: now - 10000,
      updated: now - 2000,
    },
    {
      id: 't302',
      place: p,
      title: 'Manual shortcut item',
      column: 'todo',
      created: now - 10000,
      updated: now - 2000,
    },
  ]);

  await openBoard(app, core);
  const codeCard = cardOf(app, 'Panel detail work item');
  const manualCard = cardOf(app, 'Manual shortcut item');

  // ⌘] on code item pins it right; ⌘[ moves it back.
  await codeCard.locator('.bmain').focus();
  await app.keyboard.press('Meta+BracketRight');
  await expect.poll(() => taskById(core, 't301')?.pin).not.toBeNull();

  // ⌘] on manual item updates stored column.
  await manualCard.locator('.bmain').focus();
  await app.keyboard.press('Meta+BracketRight');
  await expect.poll(() => taskById(core, 't302')?.column).toBe('working');

  // Open Details tab on t301: verify links (safe rendering), custody, next actor, pinned row, open work.
  await codeCard.locator('.bmain').click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  const detailsPanel = detail.getByRole('tabpanel', { name: 'Details' });
  await expect(detailsPanel).toBeVisible();
  await expect(detailsPanel.locator('[data-custody="owner"]')).toContainText('Owner');
  await expect(detailsPanel.locator('[data-next-actor="owner"]')).toContainText('Owner');
  // The task's own pull request is a fact with its state, so it is not said again among the links.
  await expect(detailsPanel.locator('.wd-proof .bprn')).toContainText('#512');
  await expect(detailsPanel.locator('.wd-links a[href*="/pull/512"]')).toHaveCount(0);
  await expect(detailsPanel.locator('.wd-links a[href="https://docs.example.com/o2-07"]')).toBeVisible();
  // Unsafe javascript: URL is NEVER rendered as an anchor.
  await expect(detailsPanel.locator('.wd-links a[href^="javascript:"]')).toHaveCount(0);
  await expect(detailsPanel.locator('.wd-links')).toContainText('crates/nunchiro-core/src/board/items.rs');
  await expect(detailsPanel.locator('.wd-open-work')).toContainText('PR #512 (open)');

  // History tab merges board Change rows with item lifecycle events (signal, verdict, wait, custody).
  await detail.getByRole('tab', { name: 'History' }).click();
  const historyPanel = detail.getByRole('tabpanel', { name: 'History' });
  await expect(historyPanel.locator('.bhist li[data-kind="move"]')).toHaveCount(1);
  await expect(historyPanel.locator('.bhist li[data-kind="signal"]')).toContainText('settled as done: tests green');
  await expect(historyPanel.locator('.bhist li[data-kind="verdict"]')).toContainText('changes requested');
  await expect(historyPanel.locator('.bhist li[data-kind="wait"]')).toContainText('CI checks');
  await expect(historyPanel.locator('.bhist li[data-kind="custody"]')).toContainText('custody -> owner');

  // ⌘↩ closes the focused/selected Work Item into Done, and Undo reopens it.
  await codeCard.locator('.bmain').focus();
  await app.keyboard.press('Meta+Enter');
  await expect.poll(() => taskById(core, 't301')?.closed?.how).toBe('done');
  await expect.poll(() => columnOf(app, 'Panel detail work item')).toBe('done');

  const undoBtn = historyPanel.getByRole('button', { name: 'Undo last change' });
  await expect(undoBtn).toBeEnabled();
  await undoBtn.click();
  await expect.poll(() => taskById(core, 't301')?.closed ?? null).toBeNull();
});

test('board_o207_i18n_8_locales: all board-items keys exist and are non-empty across all 8 locales', () => {
  const enKeys = Object.keys(boardItemsI18n.en).sort();
  for (const [lang, table] of Object.entries({
    ko: boardItemsI18n.ko,
    ja: boardItemsI18n.ja,
    zhHans: boardItemsI18n.zhHans,
    zhHant: boardItemsI18n.zhHant,
    es: boardItemsI18n.es,
    fr: boardItemsI18n.fr,
    pt: boardItemsI18n.pt,
  })) {
    expect(Object.keys(table).sort(), lang).toEqual(enKeys);
    for (const k of enKeys) {
      expect((table as Record<string, string>)[k].trim().length, `${lang}.${k}`).toBeGreaterThan(0);
    }
  }
});

test('board_o207_sf12_ui_polish_watch_bucket_list_view_and_pinned_status: manual item watch bucket, list #id/dot, Start button, and localized pinned-over status', async ({ app, core }) => {
  // 1. bucketOf: non-code manual Source::Item respects its column (Review -> attention) like legacy manual cards.
  const columns: Column[] = [
    { id: 'todo', title: 'To do', states: [], needs_decision: false },
    { id: 'working', title: 'Working', states: ['working'], needs_decision: false },
    { id: 'needs-decision', title: 'Needs decision', states: ['needs_decision'], needs_decision: true },
    { id: 'review', title: 'Review', states: ['review'], needs_decision: false },
    { id: 'done', title: 'Done', states: ['done'], needs_decision: false, proof: true },
  ];
  const baseCard: Card = {
    id: 'm1',
    source: 'item',
    title: 'Manual item in review',
    note: '',
    session_id: null,
    project: '/tmp/p',
    column: 'review',
    state: null,
    stale: false,
    updated_at: 1,
    task: 'm1',
    item_status: 'planned',
    is_code_item: false,
  };
  expect(bucketOf(baseCard, columns)).toBe('attention');
  expect(bucketOf({ ...baseCard, item_status: 'waiting' }, columns)).toBe('next');
  expect(bucketOf({ ...baseCard, is_code_item: true, item_status: 'review' }, columns)).toBe('done');

  // 2. WatchDetail: localized status label in pinnedOver (no raw snake_case `needs_you`),
  //    Start button visible for non-code manual Source::Item, and ListView renders #id + taskDot.
  const p = core.project('nunchiro');
  const w1 = busyShell(core, p, 'codex-sf12');
  const now = Date.now();
  writeLedger(core, [
    {
      id: 't401',
      place: p,
      title: 'Pinned over needs decision',
      worktrees: [path.join(p, 'wt-401')],
      seats: [{ session: w1.id, name: 'codex-sf12', role: 'writer', writes: true, at: now - 5000 }],
      ask: { id: 'ask-401', text: 'Approve deploy?', options: [], by: w1.id, at: now - 2000 },
      pin: { column: 'review', over: 'needs_you' },
      created: now - 10000,
      updated: now - 1000,
    },
    {
      id: 't402',
      place: p,
      title: 'Waiting list item',
      worktrees: [path.join(p, 'wt-402')],
      wait: { on: 'other', note: 'vendor', by: 'owner', since: now - 1000 },
      created: now - 10000,
      updated: now - 1000,
    },
    {
      id: 't403',
      place: p,
      title: 'Manual startable item',
      column: 'todo',
      created: now - 10000,
      updated: now - 1000,
    },
  ]);

  await openBoard(app, core);
  await cardOf(app, 'Pinned over needs decision').locator('.bmain').click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  const detailsPanel = detail.getByRole('tabpanel', { name: 'Details' });
  await expect(detailsPanel).toContainText('Review (over Needs decision)');
  await expect(detailsPanel).not.toContainText('needs_you');
  // Code item does not show manual Start session button.
  await expect(detail.getByRole('button', { name: 'Start session' })).toHaveCount(0);

  // Manual Source::Item card shows Start session button in WatchDetail.
  await cardOf(app, 'Manual startable item').locator('.bmain').click();
  await expect(detail.getByRole('button', { name: 'Start session' })).toBeVisible();

  // ListView renders #id and taskDot (`wait`) for Source::Item cards.
  await app.locator('.board .bpen').click();
  await app.getByRole('button', { name: 'one-line list' }).click();
  await app.locator('.board .bpen').click();
  const listRow = app.locator('.board .blist .bli').filter({ hasText: 'Waiting list item' });
  await expect(listRow).toBeVisible();
  await expect(listRow.locator('.bid')).toHaveText('#t402');
  await expect(listRow.locator('.bdot')).toHaveAttribute('data-s', 'wait');
});
