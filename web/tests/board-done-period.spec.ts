// The period of Done on the Board: Today, the last 7 or 30 days, or a first and a last day from a calendar. Days run from
// local midnight to local midnight. A card without a known close or arrival says so and shows in every period. The day
// rules are pure (tasks.ts, views.ts); the page tests run on a real core.
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { drag, barEnd, endEdit, icon, sidebar, startEdit } from './d5b';
import { openWindow, type Core } from './fixtures';
import { openBoard, overlay, seed } from './fixtures/board/coord';
import type { Card, Column } from '../src/board/model';
import { archivedIn, doneGroups } from '../src/board/tasks';
import { parseView } from '../src/board/views';

const COLUMNS = [
  { id: 'todo', title: 'To do', states: [], needs_decision: false, proof: false },
  { id: 'done', title: 'Done', states: ['done'], needs_decision: false, proof: true },
] as Column[];
const NOW = new Date(2026, 10, 23, 15, 0).getTime(); // a Monday afternoon
const at = (...d: [number, number, number, number?, number?, number?]) => new Date(...(d as [number, number, number])).getTime();
/** A finished card. Its last change is always now: no rule below may take that for its date. */
const card = (id: string, done_at: number | null, column = 'done'): Card => ({ id, source: 'manual', title: id, note: '', session_id: null, project: null, column, state: null, stale: false, updated_at: NOW, last_moved_at: NOW, done_at });
type AnyPeriod = Parameters<typeof archivedIn>[1];
const kept = (cards: Card[], period: unknown, now = NOW) => cards.filter((c) => !archivedIn(COLUMNS, period as AnyPeriod, now)(c)).map((c) => c.id);

test('done_period_days: today is from local midnight to the next one, 7 and 30 days count today as the first', () => {
  const cards = [
    card('today first minute', at(2026, 10, 23, 0, 0)),
    card('yesterday last minute', at(2026, 10, 22, 23, 59)),
    card('sixth day back', at(2026, 10, 17, 0, 0)),
    card('seventh day back', at(2026, 10, 16, 23, 59)),
    card('day 29 back', at(2026, 9, 25, 0, 0)),
    card('day 30 back', at(2026, 9, 24, 23, 59)),
    card('a clock ahead', NOW + 5000),
    card('tomorrow', at(2026, 10, 24, 0, 0)),
  ];
  const ids = cards.map((c) => c.id);
  expect(kept(cards, 1)).toEqual([ids[0], ids[6]]);
  expect(kept(cards, 7)).toEqual([ids[0], ids[1], ids[2], ids[6]]);
  expect(kept(cards, 30)).toEqual([...ids.slice(0, 5), ids[6]]);
});

test('done_period_range: both end days count whole, the days outside do not', () => {
  const cards = [card('before', at(2026, 10, 9, 23, 59)), card('first', at(2026, 10, 10, 0, 0)), card('last', at(2026, 10, 12, 23, 59)), card('after', at(2026, 10, 13, 0, 0)), card('open', at(2026, 1, 1), 'todo')];
  expect(kept(cards, { from: '2026-11-10', to: '2026-11-12' })).toEqual(['first', 'last', 'open']);
  expect(kept(cards, { from: '2026-11-10', to: '2026-11-10' })).toEqual(['first', 'open']);
});

test('done_period_clock_change: a day of 23 or 25 hours is still one day', () => {
  const zone = process.env.TZ;
  try {
    process.env.TZ = 'America/New_York';
    // Clocks went back on 1 November 2026 (25 hours) and forward on 8 March 2026 (23 hours).
    for (const [month, day] of [[10, 1], [2, 8]]) {
      const now = at(2026, month, day + 1, 12);
      const cards = [card('first', at(2026, month, day, 0, 0)), card('last', at(2026, month, day, 23, 59)), card('before', at(2026, month, day - 1, 23, 59))];
      const ymd = `2026-${String(month + 1).padStart(2, '0')}-${String(day).padStart(2, '0')}`;
      expect(kept(cards, { from: ymd, to: ymd }, now), ymd).toEqual(['first', 'last']);
      expect(kept([card('edge', at(2026, month, day - 5, 0, 0)), card('over', at(2026, month, day - 6, 23, 59))], 7, now), ymd).toEqual(['edge']);
    }
  } finally {
    if (zone === undefined) delete process.env.TZ;
    else process.env.TZ = zone;
  }
});

test('done_period_unknown_date: a card without a date is in no archive and stands under its own head, last', () => {
  const cards = [card('unknown', null), card('dated', at(2026, 10, 23, 9))];
  for (const period of [1, 7, 30, { from: '2020-01-01', to: '2020-01-02' }]) expect(kept(cards, period), JSON.stringify(period)).toContain('unknown');
  expect(doneGroups(cards, NOW).map((g) => [g.head, g.cards.map((c) => c.id)])).toEqual([['today', ['dated']], ['unknown', ['unknown']]]);
});

test('done_period_task: the date of a finished task is its last move, else its last change', () => {
  const task = (id: string, done_at: number | null, last_moved_at?: number) => ({ ...card(id, done_at), source: 'item' as const, item_status: 'done' as const, last_moved_at, updated_at: at(2026, 10, 21, 9) });
  const cards = [task('dated', at(2026, 10, 23, 9)), task('moved', null, at(2026, 10, 22, 9)), task('changed', null)];
  expect(doneGroups(cards, NOW).map((g) => [g.head, g.cards.map((c) => c.id)])).toEqual([['today', ['dated']], ['yesterday', ['moved']], ['week', ['changed']]]);
  expect(kept(cards, 1)).toEqual(['dated']);
});

test('done_period_review_task: a task in review stays under Review in every period, whatever its dates', () => {
  const task = (id: string, days: number) => ({ ...card(id, NOW - days * 86_400_000), source: 'item' as const, item_status: 'review' as const, last_moved_at: NOW - days * 86_400_000 });
  const cards = [card('finished', NOW), task('new', 0), task('old', 400), { ...task('undated', 400), done_at: null }];
  for (const period of [1, 7, 30, { from: '2020-01-01', to: '2020-01-02' }]) expect(kept(cards, period), JSON.stringify(period)).toEqual(expect.arrayContaining(['new', 'old', 'undated']));
  expect(doneGroups(cards, NOW).map((g) => [g.head, g.cards.map((c) => c.id)])).toEqual([['review', ['new', 'old', 'undated']], ['today', ['finished']]]);
});

test('done_period_waits_past_midnight: what waits for a look at 23:55 is still there at 00:05, under Today', () => {
  const evening = at(2026, 10, 22, 23, 55);
  const now = at(2026, 10, 23, 0, 5);
  const columns = [...COLUMNS, { id: 'rev', title: 'Review', states: ['review'], needs_decision: false, proof: true }] as Column[];
  const waits: Card[] = [
    { ...card('session', evening, 'rev'), source: 'session', state: 'review' },
    { ...card('session put in Done', evening), source: 'session', state: 'review' },
    card('manual', evening, 'rev'),
    { ...card('open task', evening, 'rev'), source: 'item', item_status: 'planned' },
  ];
  const rest: Card[] = [
    { ...card('asking session', evening), source: 'session', state: 'needs_decision' },
    { ...card('asking task', evening), source: 'item', item_status: 'needs_you' },
  ];
  const over: Card[] = [{ ...card('finished session', evening), source: 'session', state: 'done' }, { ...card('closed task', evening, 'rev'), source: 'item', item_status: 'done' }, card('finished card', evening)];
  const old = archivedIn(columns, 1, now);
  const names = (cards: Card[]) => cards.map((c) => c.id);
  expect(names([...waits, ...rest, ...over].filter((c) => !old(c)))).toEqual(names([...waits, ...rest]));
  expect(doneGroups([...over, ...waits], now, columns).map((g) => [g.head, names(g.cards)])).toEqual([['review', names(waits)], ['yesterday', names(over)]]);
});

test('done_period_waits_not_when_done: a finished session in a review column of a board without Done ages out', () => {
  const columns = [{ id: 'rev', title: 'Review', states: ['review'], needs_decision: false, proof: true }, COLUMNS[0]] as Column[];
  const session = (id: string, state: Card['state']): Card => ({ ...card(id, at(2026, 10, 22, 23, 55), 'rev'), source: 'session', state });
  const cards = [session('finished', 'done'), session('waits', 'review')];
  const old = archivedIn(columns, 1, at(2026, 10, 23, 0, 5));
  expect(cards.filter((c) => !old(c)).map((c) => c.id)).toEqual(['waits']);
  expect(doneGroups(cards, NOW, columns).map((g) => [g.head, g.cards.map((c) => c.id)])).toEqual([['review', ['waits']], ['yesterday', ['finished']]]);
});

test('done_period_review: work in review is not finished: it comes first under its own word, and never as a lost date', () => {
  const review = { id: 'rev', title: 'Review', states: ['review'], needs_decision: false, proof: false } as unknown as Column;
  const groups = (doneGroups as unknown as (cards: Card[], now: number, columns: Column[]) => ReturnType<typeof doneGroups>)(
    [card('unknown', null), card('dated', at(2026, 10, 23, 9)), { ...card('task', at(2026, 10, 1)), source: 'item', item_status: 'review' }, { ...card('session', null), source: 'session', state: 'review' }, { ...card('manual', null, 'rev'), source: 'manual' }, { ...card('closed', at(2026, 10, 23, 8)), source: 'item', item_status: 'done' }],
    NOW,
    [...COLUMNS, review],
  );
  expect(groups.map((g) => [g.head, g.cards.map((c) => c.id)])).toEqual([['review', ['task', 'session', 'manual']], ['today', ['dated', 'closed']], ['unknown', ['unknown']]]);
});

test('done_period_saved: the view keeps a good period and drops a broken one', () => {
  const read = (donePeriod: unknown) => (parseView(JSON.stringify({ donePeriod }), 'centre') as unknown as { donePeriod: unknown }).donePeriod;
  for (const good of [1, 7, 30, { from: '2026-11-10', to: '2026-11-12' }]) expect(read(good)).toEqual(good);
  for (const bad of [undefined, 2, '7', {}, { from: '2026-11-12', to: '2026-11-10' }, { from: '2026-02-31', to: '2026-03-01' }, { from: 1, to: 2 }]) expect(read(bad), JSON.stringify(bad)).toBeNull();
});

const DAY_MIN = 1440;
/** Minutes back to noon of the day `n` days ago: never near a midnight. */
const noon = (n: number) => {
  const d = new Date();
  d.setDate(d.getDate() - n);
  d.setHours(12, 0, 0, 0);
  return Math.floor((Date.now() - d.getTime()) / 60_000);
};
const ymd = (n: number) => {
  const d = new Date();
  d.setDate(d.getDate() - n);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
};
function cards(core: Core) {
  seed(core, [
    { id: 'a', title: 'Now card', column: 'done', moved: 0 },
    { id: 'c', title: 'Three day card', column: 'done', moved: noon(3) },
    { id: 'd', title: 'Ten day card', column: 'done', moved: noon(10) },
    { id: 'u', title: 'Undated card', column: 'done', moved: 40 * DAY_MIN, history: [] },
    { id: 'n', title: 'Open card', column: 'todo' },
  ]);
}
const watch = (app: Page) => app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
const button = (app: Page) => app.locator('.board').getByRole('button', { name: /^Period of Done/ });
const menu = (app: Page) => app.getByRole('dialog', { name: 'Period of Done' });
/** Opens the menu. A missing button is a plain answer here, not a click that waits for the end of the test. */
async function openMenu(app: Page) {
  await expect(button(app)).toBeVisible();
  await button(app).click();
}
const titles = (app: Page) => app.locator('.wcol[data-bucket="done"]:not([data-archive-cell]) .wtt');
/** Shows the month of a day in the open calendar and returns its button. */
async function day(app: Page, n: number) {
  const cell = menu(app).locator(`[data-day="${ymd(n)}"]`);
  if (!(await cell.count())) await menu(app).getByRole('button', { name: 'Previous month' }).click();
  return cell;
}

test('done_period_menu: Today, 7 and 30 days change what Done shows, its count and the archive; the core gets no write', async ({ app, core }) => {
  cards(core);
  const writes: string[] = [];
  app.on('websocket', (ws) => ws.on('framesent', (f) => {
    const op = typeof f.payload === 'string' ? /"op":"(board_[a-z_]+)"/.exec(f.payload)?.[1] : undefined;
    if (op && op !== 'board_snapshot' && op !== 'board_seen') writes.push(op);
  }));
  await watch(app);
  await openBoard(app, core);
  await expect(button(app)).toHaveText(/^Last 7 days/);
  await expect(titles(app)).toHaveText(['Now card', 'Three day card', 'Undated card']);
  await openMenu(app);
  await expect(menu(app).getByRole('button', { pressed: true })).toHaveText(/Last 7 days/);
  await menu(app).getByRole('button', { name: 'Today', exact: true }).click();
  await expect(menu(app)).toHaveCount(0);
  await expect(button(app)).toHaveText(/^Today/);
  await expect(titles(app)).toHaveText(['Now card', 'Undated card']);
  await expect(app.locator('.wch[data-bucket="done"] .bcount')).toHaveText('2');
  await expect(app.locator('.board [data-archive] summary')).toHaveText('Archive (2)');
  await openMenu(app);
  await menu(app).getByRole('button', { name: 'Last 30 days' }).click();
  await expect(titles(app)).toHaveText(['Now card', 'Three day card', 'Ten day card', 'Undated card']);
  await expect(app.locator('.board [data-archive]')).toHaveCount(0);
  // It is a view of this window: it lasts over a reload, and the core's own setting stays.
  await app.reload();
  await expect(button(app)).toHaveText(/^Last 30 days/);
  expect(writes).toEqual([]);
});

test('done_period_calendar: two presses in either order give first and last day; the rest stays reachable; future days are off', async ({ app, core }) => {
  cards(core);
  await watch(app);
  await openBoard(app, core);
  await openMenu(app);
  await expect(menu(app)).toContainText('Press the first day, then the last day');
  const tomorrow = menu(app).locator(`[data-day="${ymd(-1)}"]`);
  if (await tomorrow.count()) await expect(tomorrow).toBeDisabled();
  await expect(menu(app).getByRole('button', { name: 'Next month' })).toBeDisabled();
  await (await day(app, 2)).click();
  await expect(menu(app)).toContainText('Now press the last day');
  await (await day(app, 11)).click(); // the earlier day last
  await expect(menu(app)).toHaveCount(0);
  await expect(titles(app)).toHaveText(['Three day card', 'Ten day card', 'Undated card']);
  await expect(button(app)).toHaveText(/\d/);
  // "Archive" would be wrong here: a newer card is among them.
  const rest = app.locator('.board [data-archive]');
  await expect(rest.locator('summary')).toHaveText('Outside these days (1)');
  await rest.locator('summary').click();
  await expect(rest.locator('li')).toContainText(['Now card']);
  await openMenu(app);
  const last = await day(app, 2);
  await expect(last).toHaveAttribute('data-end', '');
  await expect(await day(app, 11)).toHaveAttribute('data-end', '');
});

test('done_period_keyboard: arrows move over days and months, Enter takes a day, Esc gives the focus back', async ({ app, core }) => {
  cards(core);
  await watch(app);
  await openBoard(app, core);
  await expect(button(app)).toBeVisible();
  await button(app).focus();
  await app.keyboard.press('Enter');
  await expect(menu(app).getByRole('button', { pressed: true })).toBeFocused();
  await app.keyboard.press('ArrowUp');
  await expect(menu(app).getByRole('button', { name: 'Today', exact: true })).toBeFocused();
  const today = menu(app).locator(`[data-day="${ymd(0)}"]`);
  await today.focus();
  await app.keyboard.press('ArrowRight'); // no day after today
  await expect(today).toBeFocused();
  await app.keyboard.press('ArrowLeft');
  await expect(menu(app).locator(`[data-day="${ymd(1)}"]`)).toBeFocused();
  await app.keyboard.press('ArrowUp');
  await expect(menu(app).locator(`[data-day="${ymd(8)}"]`)).toBeFocused();
  await app.keyboard.press('PageUp');
  await expect(menu(app).locator('[data-day]:focus')).not.toHaveAttribute('data-day', ymd(8));
  await app.keyboard.press('PageDown');
  await app.keyboard.press('Escape');
  await expect(menu(app)).toHaveCount(0);
  await expect(button(app)).toBeFocused();
  await expect(button(app)).toHaveText(/^Last 7 days/); // Esc changed nothing
  await app.keyboard.press('Enter');
  await today.focus();
  await app.keyboard.press('Enter');
  await app.keyboard.press('Enter'); // the same day twice is one day
  await expect(menu(app)).toHaveCount(0);
  await expect(button(app)).toBeFocused();
  await expect(titles(app)).toHaveText(['Now card', 'Undated card']);
});

test('done_period_tab: in the Board window Tab goes round inside the menu, in both directions, and never to the window behind it', async ({ app, core }) => {
  cards(core);
  await watch(app);
  await openBoard(app, core);
  await expect(app.locator('.ovl[data-overlay="board"]')).toBeVisible();
  await expect(button(app)).toBeVisible();
  await button(app).focus();
  await app.keyboard.press('Enter');
  const week = menu(app).getByRole('button', { name: 'Last 7 days' });
  await expect(week).toBeFocused();
  // Next month is off, and one day of the calendar takes Tab.
  const round = [menu(app).getByRole('button', { name: 'Last 30 days' }), menu(app).getByRole('button', { name: 'Previous month' }), menu(app).locator(`[data-day="${ymd(0)}"]`), menu(app).getByRole('button', { name: 'Today', exact: true }), week];
  for (const next of round) {
    await app.keyboard.press('Tab');
    await expect(next).toBeFocused();
  }
  for (const next of [...round.slice(0, -1).reverse(), week]) {
    await app.keyboard.press('Shift+Tab');
    await expect(next).toBeFocused();
  }
  await app.keyboard.press('Escape');
  await expect(menu(app)).toHaveCount(0);
  await expect(button(app)).toBeFocused();
  await expect(app.locator('.ovl[data-overlay="board"]')).toBeVisible();
});

test('done_period_unknown_shown: a card without a stored arrival says "Date not known" and no age; work in review stands first as Review, however old it is', async ({ app, core }) => {
  cards(core);
  await watch(app);
  // A code task in review, and a card for the task of a lead, stand under Done in this view.
  const old = Date.now() - 40 * 86_400_000;
  const task = { id: 'q', source: 'item', title: 'Review task', note: '', session_id: null, project: null, column: 'review', state: 'review', stale: false, updated_at: old, last_moved_at: old, item_status: 'review', is_code_item: true, done_at: null };
  await overlay(app, { board: (b) => ({ ...b, cards: [...(b.cards as object[]), task, { id: 'r', source: 'manual', task: 'r', title: 'Review card', note: '', session_id: null, project: null, column: 'review', state: null, stale: false, updated_at: Date.now() - 3_600_000, done_at: null }] }) });
  await openBoard(app, core);
  const done = app.locator('.wcol[data-bucket="done"]:not([data-archive-cell])');
  await expect(done.locator('.bdh').last()).toHaveText('Date not known');
  await expect(done.locator('.bdh').first()).toHaveText('Review');
  const titlesInDone = await done.locator('.wtt').allTextContents();
  expect(titlesInDone.slice(0, 2).sort()).toEqual(['Review card', 'Review task']);
  await expect(done.locator('.wtt').last()).toHaveText('Undated card');
  const card = (title: string) => done.locator('.wcard').filter({ hasText: title });
  await expect(card('Undated card').locator('.wmeta')).not.toContainText(/\d|now/);
  await expect(card('Three day card').locator('.wmeta')).toContainText(/[23] ?d/);
  await card('Undated card').click();
  await expect(app.locator('.wdetail .wdhead')).toContainText('Date not known');
});

test('done_period_place: the menu stands in the first open lane of Done, above its cards, and Tab goes from it to them', async ({ app, core }) => {
  const at = (name: string) => core.shell(core.project(name), `${name} shell`).id;
  seed(core, ['alpha', 'beta'].map((name) => ({ id: name, title: `${name} card`, column: 'done', moved: 0, attachments: [{ session_id: at(name), role: 'build' }] })));
  await watch(app);
  await openBoard(app, core);
  const lanes = app.locator('.wcol[data-bucket="done"]:not([data-archive-cell])');
  await expect(lanes).toHaveCount(2);
  await expect(lanes.first().locator(':scope > :first-child')).toHaveClass(/\bbper\b/);
  await expect(app.locator('.board .bper')).toHaveCount(1);
  await button(app).focus();
  await app.keyboard.press('Tab');
  await expect(lanes.first().locator('.wcard')).toBeFocused();
  await app.locator('.wlane .blfold').first().click();
  await expect(lanes).toHaveCount(1);
  await expect(lanes.locator(':scope > :first-child')).toHaveClass(/\bbper\b/);
});

test('done_period_columns: the columns view has the same menu above the cards of its Done column', async ({ app, core }) => {
  cards(core);
  await openBoard(app, core);
  const cells = app.locator('.bcell[data-column="done"]:not([data-archive-cell])');
  await expect(cells.locator('.bper')).toHaveCount(1);
  await openMenu(app);
  await menu(app).getByRole('button', { name: 'Today', exact: true }).click();
  await expect(cells.locator('.bcard')).toHaveCount(2);
  await expect(cells.locator('.bdh')).toHaveText(['Today', 'Date not known']);
  await expect(app.locator('.bcol[data-column="done"] .bcount')).toHaveText('2');
});

test('done_period_right_bar: the list of the narrow bar has the menu above its finished cards, inside the window', async ({ app, core }) => {
  cards(core);
  await app.addInitScript(() => localStorage.setItem('nunchiro.board.view.right', '{"filters":{"you":false}}'));
  await openWindow(app, {}, core);
  await startEdit(app);
  await drag(app, icon(app, 'right', 'Board'), await barEnd(app, 'right'));
  await endEdit(app);
  const list = sidebar(app, 'right').locator('.board .blist');
  await expect(list.locator('.bli .bltt')).toHaveText(['Open card', 'Now card', 'Three day card', 'Undated card']);
  await list.getByRole('button', { name: /^Period of Done/ }).click();
  const box = (await menu(app).boundingBox())!;
  const size = app.viewportSize()!;
  expect(box.x).toBeGreaterThanOrEqual(0);
  expect(box.x + box.width).toBeLessThanOrEqual(size.width);
  expect(box.y + box.height).toBeLessThanOrEqual(size.height);
  await menu(app).getByRole('button', { name: 'Today', exact: true }).click();
  await expect(list.locator('.bli .bltt')).toHaveText(['Open card', 'Now card', 'Undated card']);
});
