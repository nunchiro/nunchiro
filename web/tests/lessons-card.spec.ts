// The weekly lessons card in Decisions (approved mockup): one card for each project, at most five lessons, each answered
// by one press and taken back by Undo; what the core refuses stands under its lesson. The first test uses a real core,
// the others the proxy of lessons-seed.ts.
import fs from 'node:fs';
import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { icon, sidebar } from './d5b';
import { expect, openWindow, test } from './fixtures';
import { makeT } from '../src/i18n';
import { setWeeks, type Week } from '../src/notes/weeks';
import { plan } from '../src/queue/answer';
import { scopeToPlace, waitingCount } from '../src/tree/decisions';
import { APFS, card, FIVE, GONE, LONG, mock, openDecisions, PARTS, setWidth, type Lesson } from './lessons-seed';

const row = (app: Page, id: string) => card(app).locator(`[data-lesson="${id}"]`);
const act = (app: Page, id: string, name: 'keep' | 'not_keep' | 'undo' | 'why') => row(app, id).locator(`[data-act="${name}"]`);
const said = (state: Lesson['state'], ...at: number[]) => FIVE.map((l, i) => (at.includes(i) ? { ...l, state } : l));
const PARTS_LOOK = ['DT 6px 0px 0px 600 12px true', 'DD 0px 0px 0px 400 12px false'];
const count = (app: Page) => sidebar(app, 'right').locator('.dw-count');

test('lessons_real_core: a waiting lesson is kept, taken back, declined, and the week is closed', async ({ app, core }) => {
  const place = core.project('demo');
  core.run(['serve', 'stop']);
  const entry = (id: string, text: string, shown: number) => ({ id, project: fs.realpathSync(place), task: 't1', text, name: 'Builder', role: 'builder', at: Date.now(), evidence: 'It failed twice.', outside: 'none', shown });
  const notes = { version: 1, next: 5, notes: [], waiting: [{ ...entry('l1', 'Keep me.', 3), explain: PARTS }, entry('l2', 'Not me.', 4)], weeks: [{ project: fs.realpathSync(place), made: Date.now(), closed: false, items: [{ id: 'l1', no: 3 }, { id: 'l2', no: 4 }] }] };
  const file = path.join(core.home, 'notes.json');
  fs.writeFileSync(file, JSON.stringify(notes));
  await core.restart();
  await app.addInitScript((boot) => void (window.__NUNCHIRO__ = boot), core.boot());
  await openDecisions(app, core);
  await act(app, 'l1', 'why').click();
  await expect(row(app, 'l1').locator('dd')).toHaveText([PARTS.happened, PARTS.keep, PARTS.leave]);
  const stored = () => JSON.parse(fs.readFileSync(file, 'utf8')) as { notes: { text: string }[]; weeks: { closed?: boolean }[] };
  await expect(card(app)).toHaveAccessibleName('2 lessons for demo', { timeout: 15_000 });
  await act(app, 'l1', 'keep').click();
  await expect(row(app, 'l1')).toContainText('Kept');
  expect(stored().notes.map((n) => n.text)).toEqual(['Keep me.']);
  await act(app, 'l1', 'undo').click();
  await expect(act(app, 'l1', 'keep')).toBeVisible();
  expect(stored().notes).toEqual([]);
  await act(app, 'l1', 'keep').click();
  await act(app, 'l2', 'not_keep').click();
  await expect(card(app)).toContainText('All answered');
  await card(app).getByRole('button', { name: 'Close' }).click();
  await expect(card(app)).toHaveCount(0);
  expect(stored().weeks[0].closed).toBe(true);
  expect(stored().notes.map((n) => n.text)).toEqual(['Keep me.']);
});

test('lessons_five: each lesson shows its text, its agent and two answers, and counts as one item that waits', async ({ app, core }) => {
  const m = await mock(app, core.project('nunchiro'), FIVE, { more: 7 });
  await openDecisions(app);
  await expect(card(app)).toHaveAccessibleName('5 lessons for nunchiro');
  await expect(card(app).locator('.ls-sum')).toHaveText(/^This week\s*7 more wait$/);
  await expect(card(app).locator('.ls-bar i')).toHaveCount(5);
  await expect(card(app)).toContainText('Agents may use kept lessons in later tasks. Unanswered lessons wait and are not used.');
  await expect(row(app, 'l1')).toContainText(FIVE[0].text);
  await expect(row(app, 'l1').locator('.ls-from')).toHaveText(/^Builder\s*Dec 22\s*Why\?$/);
  await expect(row(app, 'l1').locator('.nt-text b')).toHaveText('WebKit does not focus a button when you click it.');
  await expect(card(app).getByRole('button', { name: 'Not now' })).toBeVisible();
  await expect(card(app).getByRole('button', { name: /^Close/ })).toHaveCount(0);
  await expect(count(app)).toHaveText('1 waiting');
  await expect(icon(app, 'right', 'Decisions').locator('.wdot')).toHaveCount(1);
  await expect(icon(app, 'right', 'Board').locator('.wdot')).toHaveCount(0);
  const [yes, no] = [(await act(app, 'l1', 'keep').boundingBox())!, (await act(app, 'l1', 'not_keep').boundingBox())!];
  expect([yes.y, yes.height]).toEqual([no.y, no.height]);
  // Why? opens the task, its title and the evidence.
  await expect(row(app, 'l1').getByText(FIVE[0].title!)).toBeHidden();
  await act(app, 'l1', 'why').click();
  await expect(act(app, 'l1', 'why')).toHaveAttribute('aria-expanded', 'true');
  await expect(row(app, 'l1').getByText('Task t341 · Dec 22')).toBeVisible();
  await expect(row(app, 'l1').getByText(FIVE[0].title!)).toBeVisible();
  await expect(row(app, 'l1').getByText(FIVE[0].evidence!)).toBeVisible();
  expect(m.sent).toEqual([]);
});

test('lessons_why_three_parts: the agent\'s words as plain text under three labels, in place of the evidence, inside the card at 208 to 344 px', async ({ app, core }) => {
  const odd = { happened: '**Keep** <button>Keep</button> [here](https://example.com/a)', keep: 'crates/nunchiro-core/src/sessions/'.repeat(4), leave: 'x'.repeat(160) };
  await mock(app, core.project('nunchiro'), [{ ...FIVE[0], explain: PARTS, outside: 'web' }, { ...FIVE[1], explain: odd }]);
  await openDecisions(app);
  const why = (id: string) => row(app, id).locator('.sc-seen');
  await expect(why('l1').getByText(PARTS.happened)).toBeHidden();
  for (const id of ['l1', 'l2']) await act(app, id, 'why').click();
  await expect(why('l1')).toHaveText(['Task t341 · Dec 22', FIVE[0].title, 'What happened', PARTS.happened, 'If you keep it', PARTS.keep, 'If you do not', PARTS.leave].join(''));
  await expect(why('l1').locator('dt')).toHaveText(['What happened', 'If you keep it', 'If you do not']);
  await expect(row(app, 'l1')).toContainText('The agent read a web page.'); // the mark stays outside "Why?"
  await expect(why('l1')).not.toContainText('web page');
  // Words that look like markup stay words.
  await expect(why('l2').locator('dd')).toHaveText([odd.happened, odd.keep, odd.leave]);
  await expect(why('l2').locator('a, button, strong')).toHaveCount(0);
  await expect(card(app).getByRole('button', { name: /^Ask/ })).toHaveCount(0);
  for (const width of [208, 250, 344]) {
    await setWidth(app, width);
    const wide = await card(app).evaluate((c) => [...c.querySelectorAll('.sc-seen, .sc-seen *')].filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline').map((e) => e.outerHTML));
    expect(wide, `${width}`).toEqual([]);
  }
  // The approved mockup's own numbers.
  const look = await why('l1').evaluate((s) => [...s.querySelectorAll('dl, dt, dd')].map((e) => ((c) => [e.tagName, c.marginTop, c.marginBottom, c.marginLeft, c.fontWeight, c.fontSize, c.color === getComputedStyle(s.querySelector('.ls-task')!).color].join(' '))(getComputedStyle(e))));
  expect(look).toEqual(['DL 0px 0px 0px 400 12px false', ...PARTS_LOOK, ...PARTS_LOOK, ...PARTS_LOOK]);
  for (const colorScheme of ['dark', 'light'] as const) {
    await app.emulateMedia({ colorScheme, reducedMotion: 'reduce' });
    expect((await new AxeBuilder({ page: app }).include('[data-lessons]').analyze()).violations).toEqual([]);
  }
});

test('lessons_why_without_parts: an older lesson shows its evidence as before, and none says so', async ({ app, core }) => {
  await mock(app, core.project('nunchiro'), [FIVE[0], { ...FIVE[1], evidence: null }]);
  await openDecisions(app);
  for (const id of ['l1', 'l2']) await act(app, id, 'why').click();
  await expect(row(app, 'l1').locator('.sc-seen > *')).toHaveText(['Task t341 · Dec 22', FIVE[0].title!, FIVE[0].evidence!]);
  await expect(row(app, 'l2').locator('.sc-seen > *').last()).toHaveText('The agent gave no evidence.');
  await expect(card(app).locator('dl')).toHaveCount(0);
});

test('lessons_why_parts_arrive: the parts that come while "Why?" is open take the place of the evidence, and it stays open', async ({ app, core }) => {
  const m = await mock(app, core.project('nunchiro'), FIVE);
  await openDecisions(app);
  await act(app, 'l1', 'why').click();
  await expect(row(app, 'l1').getByText(FIVE[0].evidence!)).toBeVisible();
  m.lessons[0].explain = PARTS;
  await m.push();
  await expect(row(app, 'l1').locator('dd')).toHaveText([PARTS.happened, PARTS.keep, PARTS.leave]);
  await expect(row(app, 'l1').getByText(FIVE[0].evidence!)).toHaveCount(0);
  await expect(act(app, 'l1', 'why')).toHaveAttribute('aria-expanded', 'true');
});

test('lessons_one_press: one press sends one answer with the number shown, the lesson stays in place, and Undo takes it back', async ({ app, core }) => {
  const place = core.project('nunchiro');
  const m = await mock(app, place, FIVE);
  await openDecisions(app);
  const y = async (id: string) => (await row(app, id).boundingBox())!.y;
  const next = await y('l3');
  await act(app, 'l2', 'keep').dblclick();
  await expect(row(app, 'l2')).toContainText('Kept');
  await expect(card(app).locator('.ls-sum')).toContainText('1 of 5 done');
  await expect(card(app).locator('.ls-bar [data-said="kept"]')).toHaveCount(1);
  await expect(card(app).getByRole('button', { name: 'See kept lessons' })).toBeVisible();
  expect(m.sent).toEqual([{ op: 'note', operation: 'keep', id: 'l2', nos: [2], scope: { kind: 'project', project: place, area: 'crates/nunchiro-core/src' } }]);
  expect(await y('l3')).toBe(next);
  await act(app, 'l3', 'not_keep').click();
  await expect(row(app, 'l3')).toContainText('Not kept');
  await act(app, 'l2', 'undo').click();
  await expect(act(app, 'l2', 'keep')).toBeVisible();
  expect(m.sent.slice(1)).toEqual([{ op: 'note', operation: 'not_keep', id: 'l3', nos: [3] }, { op: 'note', operation: 'undo', id: 'l2', nos: [100] }]);
  await expect(count(app)).toHaveText('1 waiting');
});

test('lessons_double_click: a second click that comes after the answer does not take it back', async ({ app, core }) => {
  const m = await mock(app, core.project('nunchiro'), FIVE);
  await openDecisions(app);
  const at = (await act(app, 'l4', 'not_keep').boundingBox())!;
  const x = at.x + at.width / 3;
  await app.mouse.move(x, at.y + at.height / 2);
  await app.mouse.down({ clickCount: 1 });
  await app.mouse.up({ clickCount: 1 });
  await expect(row(app, 'l4')).toContainText('Not kept');
  const undo = (await act(app, 'l4', 'undo').boundingBox())!;
  expect(x).toBeGreaterThan(undo.x); // Undo came under the pointer
  expect(x).toBeLessThan(undo.x + undo.width);
  await app.mouse.down({ clickCount: 2 });
  await app.mouse.up({ clickCount: 2 });
  await app.waitForTimeout(300);
  await expect(row(app, 'l4')).toContainText('Not kept');
  expect(m.sent.map((r) => r.operation)).toEqual(['not_keep']);
});

test('lessons_all_answered: the short quiet card waits for nobody, keeps Undo, the way to Notes and Close', async ({ app, core }) => {
  const m = await mock(app, core.project('nunchiro'), said('kept', 0, 1, 3).map((l, i) => (i === 2 || i === 4 ? { ...l, state: 'not_kept' as const } : l)), { more: 7 });
  await openDecisions(app);
  await expect(card(app)).toHaveAttribute('data-settled', '');
  await expect(card(app).getByRole('button', { name: 'Not now' })).toHaveCount(0);
  await expect(card(app).locator('.ls-sum')).toHaveText(/^All answered\s*7 more wait$/);
  await expect(card(app).getByRole('group', { name: 'Kept', exact: true })).toContainText(/^Kept\s*3/);
  await expect(card(app).getByRole('group', { name: 'Not kept' })).toContainText(/^Not kept\s*2/);
  // Nothing waits: no count, no dot, no line above the chat.
  await expect(count(app)).toHaveCount(0);
  await expect(icon(app, 'right', 'Decisions').locator('.wdot')).toHaveCount(0);
  await expect(app.locator('[data-item^="lessons:"]:not([data-lessons])')).toHaveCount(0);
  await act(app, 'l3', 'undo').click();
  await expect(act(app, 'l3', 'keep')).toBeFocused();
  await expect(count(app)).toHaveText('1 waiting');
  await act(app, 'l3', 'not_keep').click();
  await expect(act(app, 'l3', 'undo')).toBeFocused();
  await card(app).getByRole('button', { name: 'See kept lessons' }).click();
  await expect(app.getByRole('heading', { name: 'Notes your agents read' })).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(app.getByRole('heading', { name: 'Notes your agents read' })).toBeHidden();
  await expect(card(app).getByRole('button', { name: 'See kept lessons' })).toBeVisible();
  await card(app).getByRole('button', { name: 'Close' }).press('Enter');
  await expect(card(app)).toHaveCount(0);
  await expect(sidebar(app, 'right').getByRole('status').filter({ hasText: 'Card closed.' })).toBeFocused(); // not lost to the page
  await expect(sidebar(app, 'right').locator('.dw-empty')).toBeVisible();
  expect(m.sent.at(-1)).toEqual({ op: 'note', operation: 'close', nos: [1, 2, 101, 4, 5] });
});

test('lessons_marks: outside content, a file that is gone, a note that stays, and no mark that the core did not give', async ({ app, core }) => {
  const m = await mock(app, core.project('nunchiro'), [APFS, GONE, { ...FIVE[0], outside: 'not_known' }, { ...FIVE[1], state: 'kept', note_stays: true }, FIVE[2]]);
  await openDecisions(app);
  await expect(row(app, 'l6')).toContainText('The agent read a web page.');
  await expect(row(app, 'l7')).toContainText(`This file is gone: ${GONE.cites}. Agents do not get the lesson while it is gone.`);
  await expect(row(app, 'l1')).toContainText('It is not known if the agent read outside content.');
  await expect(row(app, 'l2')).toContainText('Undo leaves the note');
  await expect(row(app, 'l3')).not.toContainText(/agent read|gone|leaves/);
  // Keep still works while the file is gone.
  await act(app, 'l7', 'keep').click();
  await expect(row(app, 'l7')).toContainText('Kept');
  expect(m.sent).toHaveLength(1);
});

test('lessons_agent: the mark and its colour are those of the agent that the core named; else a plain note', async ({ app, core }) => {
  const m = await mock(app, core.project('nunchiro'), [...FIVE.slice(0, 3), { ...FIVE[3], agent: 'other' }, { ...FIVE[4], agent: null }]);
  await openDecisions(app);
  const mark = (id: string) => row(app, id).locator('.ls-mark');
  const ink = (id: string) => mark(id).locator('svg').evaluate((s) => getComputedStyle(s).color);
  const token = (name: string) => card(app).evaluate((c, n) => { const i = c.appendChild(document.createElement('i')); i.style.color = `var(${n})`; const v = getComputedStyle(i).color; i.remove(); return v; }, name);
  for (const [id, name, color] of [['l1', 'Claude', '--tool-skill'], ['l2', 'Codex', '--tool-plugin'], ['l3', 'Antigravity', '--nav-tone-purple']]) {
    await expect(mark(id)).toHaveAccessibleName(name);
    expect(await ink(id), name).toBe(await token(color));
  }
  for (const id of ['l4', 'l5']) {
    await expect(mark(id).locator('.agent-logo')).toHaveCount(0);
    await expect(mark(id).locator('svg')).toHaveCount(1);
    await expect(mark(id)).not.toHaveAttribute('aria-label', /./);
    expect(await ink(id), id).toBe(await token('--muted'));
  }
  // One lesson has no bar.
  m.lessons = [FIVE[0]];
  m.push();
  await expect(row(app, 'l2')).toHaveCount(0);
  await expect(card(app).locator('.ls-bar')).toHaveCount(0);
});

test('lessons_full: "room again" stands only when the core says so, never from an answer', async ({ app, core }) => {
  const m = await mock(app, core.project('nunchiro'), FIVE, { more: 195, full: true });
  await openDecisions(app);
  const full = card(app).getByText('The list is full. Agents cannot add a new lesson until you answer more.');
  const room = card(app).getByText('The list has room again.');
  await expect(full).toBeVisible();
  for (const id of ['l1', 'l2']) {
    await act(app, id, 'keep').click();
    await expect(row(app, id)).toContainText('Kept');
    await expect(full).toBeVisible();
    await expect(room).toHaveCount(0);
  }
  const before = (await row(app, 'l3').boundingBox())!.y;
  m.full = false;
  m.push();
  await expect(room).toBeVisible();
  await expect(full).toBeHidden();
  expect((await row(app, 'l3').boundingBox())!.y).toBe(before);
  m.full = true;
  m.push();
  await expect(full).toBeVisible();
  await expect(room).toHaveCount(0);
});

test('lessons_never_full: a list that was not full says nothing of room', async ({ app, core }) => {
  await mock(app, core.project('nunchiro'), FIVE);
  await openDecisions(app);
  await expect(row(app, 'l5')).toBeVisible();
  await expect(card(app)).not.toContainText(/list (is full|has room)/);
});

test('lessons_item: a week that waits is one item of its project, answered on its card only; a finished week is none', () => {
  const week = (project: string, state: Lesson['state']) => ({ project, made: 1, lessons: [{ ...FIVE[0], state }], waiting: 1, full: false }) as Week;
  const items = setWeeks([week('/w/shop', 'waits'), week('/w/site', 'kept')]);
  setWeeks([]);
  expect(items.map((d) => [d.id, d.text])).toEqual([['lessons:/w/shop', '1 lesson waits for shop']]);
  expect(waitingCount([], items)).toBe(1);
  expect(scopeToPlace('/w/shop', [], items).owner).toEqual(items);
  expect(scopeToPlace('/w/site', [], items).owner).toEqual([]);
  const t = makeT('en', 'en');
  expect(plan(items[0], undefined, t)).toEqual({ acts: [], terminal: [], note: t('decisions.openCard') });
});

test('lessons_none: no week, no card', async ({ app, core }) => {
  await mock(app, core.project('nunchiro'), []);
  await openDecisions(app);
  await expect(sidebar(app, 'right').locator('.dw-empty')).toBeVisible();
  await expect(card(app)).toHaveCount(0);
});

test('lessons_notes_page: the long path of a kept lesson breaks in Settings > Notes', async ({ app, core }) => {
  const file = path.join(core.home, 'notes.json');
  const place = core.project('demo');
  core.run(['serve', 'stop']);
  const cites = `crates/${'a_very_long_folder_name_'.repeat(5)}/${'and_a_long_file_name_'.repeat(5)}.rs`;
  fs.writeFileSync(file, JSON.stringify({ version: 1, next: 2, notes: [{ id: 'n1', text: `See ${cites}`, scope: { kind: 'project', project: fs.realpathSync(place) }, source: 'Builder', cites, at: Date.now() }], waiting: [], weeks: [] }));
  await core.restart();
  await app.addInitScript((boot) => void (window.__NUNCHIRO__ = boot), core.boot());
  await openWindow(app, {}, core);
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:settings.field', { detail: { page: 'notes', key: 'notes' } })));
  const list = app.locator('.notes-list');
  await expect(list).toContainText('and_a_long_file_name_');
  for (const part of ['.snm', '.sds']) expect(await list.locator(part).first().evaluate((e, own) => ((c) => e.getBoundingClientRect().right <= c.getBoundingClientRect().right && e.scrollWidth <= e.clientWidth + own)(e.closest('.scard')!), 1), part).toBe(true);
});

test('lessons_refused: what the core refuses stands under its lesson, which can be answered again', async ({ app, core }) => {
  const m = await mock(app, core.project('nunchiro'), FIVE);
  await openDecisions(app);
  m.refuse = 'this lesson was changed since';
  await act(app, 'l2', 'keep').click();
  await expect(row(app, 'l2').getByRole('alert')).toContainText('This changed since it was shown. Look at it again.');
  await expect(row(app, 'l1').getByRole('alert')).toHaveCount(0);
  await expect(act(app, 'l2', 'keep')).not.toHaveAttribute('aria-disabled', 'true');
  m.refuse = undefined;
  await act(app, 'l2', 'keep').click();
  await expect(row(app, 'l2')).toContainText('Kept');
  await expect(row(app, 'l2').getByRole('alert')).toHaveCount(0);
});

test('lessons_close_refused: a close that the core refuses says so, and the card stays', async ({ app, core }) => {
  const m = await mock(app, core.project('nunchiro'), [{ ...FIVE[0], state: 'kept' }]);
  await openDecisions(app);
  m.refuse = 'these lessons were changed since';
  await card(app).getByRole('button', { name: 'Close' }).click();
  await expect(card(app).getByRole('alert')).toContainText('This changed since it was shown.');
  m.refuse = undefined;
  await card(app).getByRole('button', { name: 'Close' }).click();
  await expect(card(app)).toHaveCount(0);
});

test('lessons_not_now: it hides the week with one press, answers nothing, and a refusal keeps the card', async ({ app, core }) => {
  const m = await mock(app, core.project('nunchiro'), said('kept', 0), { more: 7 });
  await openDecisions(app);
  const later = card(app).getByRole('button', { name: 'Not now' });
  m.refuse = 'these lessons were changed since';
  await later.click();
  await expect(card(app).getByRole('alert')).toContainText('This changed since it was shown.');
  m.refuse = undefined;
  let go = () => {};
  m.hold = new Promise<void>((r) => (go = r));
  await later.press('Enter');
  await later.press('Enter');
  go();
  await expect(card(app)).toHaveCount(0);
  await expect(sidebar(app, 'right').getByRole('status').filter({ hasText: 'Card closed.' })).toBeFocused();
  await expect(sidebar(app, 'right').locator('.dw-empty')).toBeVisible();
  await expect(count(app)).toHaveCount(0);
  await expect(icon(app, 'right', 'Decisions').locator('.wdot')).toHaveCount(0);
  expect(m.sent.slice(1)).toEqual([{ op: 'note', operation: 'hide', nos: [1, 2, 3, 4, 5] }]);
});

test('lessons_keyboard: Why comes before the answers, the focus stays on the lesson, a held Enter counts once', async ({ app, core, browserName }) => {
  const m = await mock(app, core.project('nunchiro'), FIVE);
  await openDecisions(app);
  const tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab'; // WebKit's Tab skips buttons, as Safari's does
  await act(app, 'l1', 'why').focus();
  await app.keyboard.press(tab);
  await expect(act(app, 'l1', 'keep')).toBeFocused();
  await app.keyboard.press(tab);
  await expect(act(app, 'l1', 'not_keep')).toBeFocused();
  await app.keyboard.down('Enter');
  await expect(act(app, 'l1', 'undo')).toBeFocused();
  for (let i = 0; i < 5; i++) await app.keyboard.down('Enter'); // the key is still held: repeats
  await app.keyboard.up('Enter');
  await expect(row(app, 'l1')).toContainText('Not kept');
  expect(m.sent.map((r) => r.operation)).toEqual(['not_keep']);
  await expect(sidebar(app, 'right').getByRole('status').filter({ hasText: '4 left.' })).toHaveText('Not kept. 4 left.');
  await app.keyboard.press('Enter');
  await expect(act(app, 'l1', 'keep')).toBeFocused();
  expect(m.sent.map((r) => r.operation)).toEqual(['not_keep', 'undo']);
  // While the core has not answered, the button keeps the focus and a second press sends nothing.
  let go = () => {};
  m.hold = new Promise<void>((r) => (go = r));
  await app.keyboard.press('Enter');
  await expect(act(app, 'l1', 'keep')).toHaveAttribute('aria-disabled', 'true');
  await expect(act(app, 'l1', 'keep')).toBeFocused();
  await app.keyboard.press('Enter');
  // A user who went on to another lesson is not pulled back.
  await act(app, 'l2', 'keep').focus();
  go();
  await expect(row(app, 'l1')).toContainText('Kept');
  await expect(act(app, 'l2', 'keep')).toBeFocused();
  expect(m.sent).toHaveLength(3);
});

test('lessons_long_role: a role of 40 characters without a space is cut, and "Why?" stays inside the card and works', async ({ app, core }) => {
  const role = 'internationalizationaccessibilitybuilder';
  await mock(app, core.project('nunchiro'), [{ ...FIVE[0], role }, FIVE[1]]);
  await openDecisions(app);
  const why = act(app, 'l1', 'why');
  for (const [i, width] of [208, 250, 344].entries()) {
    await setWidth(app, width);
    const [inner, line, next] = [(await why.boundingBox())!, (await row(app, 'l1').boundingBox())!, (await act(app, 'l2', 'why').boundingBox())!];
    expect(inner.x + inner.width, `${width}`).toBeLessThanOrEqual(line.x + line.width);
    expect(inner.x, 'in line with the one of a short role').toBeCloseTo(next.x, 0);
    await why.click();
    await expect(why).toHaveAttribute('aria-expanded', String(i % 2 === 0));
  }
  await expect(row(app, 'l1').locator('.ls-from b')).toHaveAttribute('title', `I${role.slice(1)}`);
  expect(await row(app, 'l2').locator('.ls-from b').evaluate((b) => b.scrollWidth <= b.clientWidth), 'a short role is whole').toBe(true);
});

for (const scheme of ['dark', 'light'] as const)
  test(`lessons_look_${scheme}: nothing runs out at 208 to 344 px, each button is 24 px high, the text has its contrast`, async ({ app, core }) => {
    await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    const m = await mock(app, core.project('nunchiro'), [LONG, GONE, APFS, { ...FIVE[0], state: 'kept', note_stays: true }, { ...FIVE[1], state: 'not_kept' }], { full: true });
    await openDecisions(app);
    await act(app, 'l8', 'why').click();
    const check = async (width: number) => {
      await setWidth(app, width);
      expect((await sidebar(app, 'right').boundingBox())!.width).toBe(width);
      // The date in a lesson's first line may be cut or go: "Why?" has it too.
      const bad = await card(app).evaluate((c) => ({
        wide: [c, ...c.querySelectorAll('*')].filter((e) => !e.classList.contains('sr') && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== 'inline' && !e.matches('.ls-from .ls-meta')).map((e) => e.className),
        low: [...c.querySelectorAll('button')].filter((b) => b.getBoundingClientRect().height < 24).map((b) => b.textContent),
      }));
      expect(bad, `${width}`).toEqual({ wide: [], low: [] });
    };
    for (const width of [208, 250, 344]) await check(width);
    const axe = () => new AxeBuilder({ page: app }).include('[data-lessons]').analyze().then((r) => r.violations.map((v) => [v.id, v.nodes.map((n) => n.html)]));
    expect(await axe()).toEqual([]);
    m.lessons = m.lessons.map((l) => ({ ...l, state: l.state === 'waits' ? 'kept' : l.state }));
    m.push();
    await expect(card(app)).toHaveAttribute('data-settled', '');
    for (const width of [208, 250, 344]) await check(width);
    expect(await axe()).toEqual([]);
  });
