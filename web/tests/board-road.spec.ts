// The plan of one project on the Board (watch view): its stages, the filter by stage, ideas, "Not now", new names and a plan with a problem.
import fs from 'node:fs';
import path from 'node:path';
import { expect, test, type Core } from './fixtures';
import { busyShell, openBoard, overlay } from './fixtures/board/coord';
import type { Locator, Page } from '@playwright/test';

function project(core: Core) {
  const dir = core.project('orchard');
  busyShell(core, dir, 'Loose work'); // at work: the Board hides an idle session
  return (...args: string[]) => core.cli('task', 'road', '--project', dir, '--json', ...args);
}

/** A stop of the road: its name, then how far the stage is. */
const stopOf = (board: Locator, name: string) => board.getByRole('button', { name: new RegExp(`^${name}(, |$)`) });

async function pick(app: Page, core: Core) {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const board = await openBoard(app, core);
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'orchard' }).click();
  await app.mouse.move(2, 2);
  return board;
}

function file(core: Core) {
  const dir = path.join(core.home, 'roads');
  return path.join(dir, fs.readdirSync(dir).find((f) => f.endsWith('.json') && !f.endsWith('.previous.json'))!);
}

function plan(core: Core, stages: unknown[]) {
  project(core)('stage', 'add', 'Original');
  fs.writeFileSync(file(core), JSON.stringify({ v: 1, stages }));
}

function tasks(core: Core, list: object[]) {
  const place = core.project('orchard');
  fs.writeFileSync(path.join(core.home, 'ledger.json'), JSON.stringify({ version: 1, next: 9, tasks: list.map((t) => ({ place, updated: Date.now(), ...t })) }));
}

test('road stops filter the Board, keep the order and show goals, Later, Safety and deferred notes', async ({ app, core }) => {
  plan(core, [
    { name: 'Harvest', goal: 'Fill the baskets', cards: [
      { id: 'i1', title: 'Pick pears', note: 'Morning\nStart on the north side.' },
      { id: 'i2', title: 'Pick apples' },
      { id: 'i3', title: 'Pick cherries', not_now: 'Wait for sunshine' },
    ] },
    { name: 'Checks', kind: 'safety', cards: [{ id: 'i4', title: 'Inspect ladder' }] },
    { name: 'Someday', kind: 'later', cards: [{ id: 'i5', title: 'New tractor' }] },
  ]);
  const board = await pick(app, core);
  const button = (name: RegExp) => board.getByRole('button', { name });
  const next = board.locator('.wcol[data-bucket="next"]');
  await expect(next).toContainText(/Pick pears.*Pick apples.*Inspect ladder.*New tractor/s);
  await expect(next).not.toContainText('Pick cherries');
  await expect(next).toContainText('Morning');
  await expect(next).not.toContainText('Start on the north side'); // the sentence is read in its stage
  await button(/^Not now 1/).press('Enter');
  await expect(next).toContainText(/New tractor.*Pick cherries.*Wait for sunshine/s);
  await button(/^Harvest/).press('Enter');
  await expect(board).toContainText('Fill the baskets');
  await expect(next).toContainText(/Morning.*Start on the north side/s);
  await expect(next).not.toContainText('Inspect ladder');
  await button(/^See all/).press('Space');
  await expect(button(/^Harvest/)).toContainText('0 of 3 done');
  await expect(button(/^Harvest/)).toHaveAttribute('aria-pressed', 'true');
  await button(/^Checks/).click();
  await expect(next).toContainText('Inspect ladder');
  await expect(next).not.toContainText('Pick pears');
  await button(/^Someday/).click();
  await expect(next).toContainText('New tractor');
  await expect(next).not.toContainText('Inspect ladder');
  await button(/^Show less/).click();
  await button(/^Show all$/).click();
  await board.getByRole('textbox', { name: 'Search cards' }).fill('north side');
  await expect(next).toContainText('Pick pears');
  await expect(next).not.toContainText('New tractor');
});

test('a stage joins a live task once by project, number and creation time', async ({ app, core }) => {
  plan(core, [
    { name: 'Old', cards: [{ id: 't1@1', title: 'Former task' }] },
    { name: 'Current', cards: [{ id: 't1@2', title: 'Before rename' }] },
  ]);
  tasks(core, [{ id: 't1', title: 'Real task', created: 2 }]);
  const board = await pick(app, core);
  await expect(stopOf(board, 'Old')).toBeVisible();
  await expect(board.getByText('Real task', { exact: true })).toHaveCount(1);
  await stopOf(board, 'Old').click();
  await expect(board).toContainText('Former task');
  await expect(board).not.toContainText('Real task');
  await stopOf(board, 'Current').click();
  await expect(board.locator('.wcard').filter({ hasText: 'Real task' })).toHaveCount(1);
  await expect(board).not.toContainText('Former task');
});

test('a finished task leaves "Not now", and a dropped one is not work to do', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 't1@2', title: 'Mend the fence', not_now: 'After the rain' },
    { id: 't2@3', title: 'Paint the shed' },
    { id: 'i1', title: 'Pick pears' },
  ] }]);
  const closed = (how: string) => ({ at: Date.now(), how, open_work: false });
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2, closed: closed('done') },
    { id: 't2', title: 'Paint the shed', created: 3, closed: closed('dropped') },
  ]);
  const board = await pick(app, core);
  const cell = (b: string) => board.locator(`.wcol[data-bucket="${b}"]`);
  await expect(cell('next')).toContainText('Pick pears');
  await expect(cell('done')).toContainText('Mend the fence');
  await expect(cell('next')).not.toContainText(/Mend the fence|Paint the shed/);
  await expect(board.getByRole('button', { name: /^Not now/ })).toHaveText('Not now 0');
});

test('the frame of an open card stands around the whole card', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Mend the fence' }] }]);
  tasks(core, [{ id: 't1', title: 'Mend the fence', created: 2 }]);
  const board = await pick(app, core);
  const task = board.locator('.road-card .wcard');
  const frame = (el: Locator) => el.evaluate((e) => getComputedStyle(e).outlineStyle);
  await task.click();
  await expect(task).toHaveAttribute('data-open', 'true');
  await app.mouse.move(2, 2);
  await expect.poll(() => frame(task)).toBe('none');
  expect(await frame(board.locator('.road-card'))).toBe('solid');
});

test('a plan that cannot be read says so and why, and the Board of today stays', async ({ app, core }) => {
  project(core)('stage', 'add', 'Safe');
  fs.writeFileSync(file(core), JSON.stringify({ v: 9, stages: [] }));
  const board = await pick(app, core);
  await expect(board.locator('.road')).toContainText('The plan of this project cannot be read');
  await board.locator('.road summary').press('Enter');
  await expect(board.locator('.road')).toContainText('Unsupported road version 9');
  await expect(stopOf(board, 'Safe')).toHaveCount(0);
  await expect(board).toContainText('Loose work');
  expect(JSON.parse(fs.readFileSync(file(core), 'utf8')).v).toBe(9);
});

test('a repaired plan is shown with a word about its file', async ({ app, core }) => {
  const road = project(core);
  road('stage', 'add', 'Safe');
  fs.writeFileSync(file(core), '{');
  const board = await pick(app, core);
  await expect(stopOf(board, 'Safe')).toBeVisible();
  await expect(board.locator('.road')).toContainText('A file of this plan had a problem');
  await board.locator('.road summary').click();
  await expect(board.locator('.road')).toContainText('.aside');
});

test('an older core shows the Board of today', async ({ app, core }) => {
  project(core);
  const asked: string[] = [];
  await overlay(app, { forward: { task: (r) => (asked.push(r.operation as string), { ...r, operation: 'no-such-word' }) } });
  const board = await pick(app, core);
  await expect.poll(() => asked).toContain('road');
  await expect(board).toContainText('Loose work');
  await expect(board.locator('.road')).toHaveCount(0);
  await expect(board.getByRole('button', { name: '+ Card' })).toBeVisible();
});

const press = (board: Locator, name: string) => board.getByRole('button', { name, exact: true });
const field = (board: Locator) => board.getByRole('textbox', { name: 'Name of the stage' });

test('a project without stages gets its first one, and a stage gets a new name, by keyboard', async ({ app, core }) => {
  const road = project(core);
  const board = await pick(app, core);
  await expect(board.locator('.road')).toContainText('No stages yet');
  await expect(board).toContainText('Loose work');
  await press(board, '+ Stage').press('Enter');
  await expect(field(board)).toBeFocused();
  await field(board).fill('First fruit');
  await field(board).press('Enter');
  await expect(stopOf(board, 'First fruit')).toHaveAttribute('aria-pressed', 'true');
  await expect(press(board, 'Rename')).toBeFocused();
  expect(road('show').stages[0].name).toBe('First fruit');
  await press(board, 'Rename').press('Space');
  await expect(field(board)).toHaveValue('First fruit');
  await field(board).fill('Harvest');
  await press(board, 'Save').click();
  await expect(stopOf(board, 'Harvest')).toHaveAttribute('aria-pressed', 'true');
  expect(road('show').stages.map((s: { name: string }) => s.name)).toEqual(['Harvest']);
  await press(board, 'Show all').click();
  await expect(press(board, '+ Stage')).toBeVisible();
});

test('a name that is taken or too long is not sent, and Escape leaves the old name', async ({ app, core }) => {
  const road = project(core);
  road('stage', 'add', 'Seed');
  road('stage', 'add', 'Harvest');
  const board = await pick(app, core);
  await stopOf(board, 'Seed').click();
  await press(board, 'Rename').click();
  for (const bad of ['Harvest', '  ', 'x'.repeat(65)]) {
    await field(board).fill(bad);
    await field(board).press('Enter');
    await expect(board.locator('.road')).toContainText('1 to 64 characters');
    await expect(field(board)).toBeFocused();
  }
  await field(board).press('Escape');
  await expect(press(board, 'Rename')).toBeFocused();
  // Another stage while a name is open: the open name is not carried over to it.
  await press(board, 'Rename').click();
  await field(board).fill('Wrong');
  await stopOf(board, 'Harvest').click();
  await expect(field(board)).toHaveCount(0);
  expect(road('show').stages.map((s: { name: string }) => s.name)).toEqual(['Seed', 'Harvest']);
});

test('a name that the core refuses says so and why, and the words stay in the field', async ({ app, core }) => {
  const road = project(core);
  road('stage', 'add', 'Seed');
  const board = await pick(app, core);
  await stopOf(board, 'Seed').click();
  await press(board, 'Rename').click();
  await field(board).fill('Sprout');
  road('stage', 'add', 'Sprout'); // another window took the name
  await field(board).press('Enter');
  await expect(board.locator('.road')).toContainText('The plan was not saved');
  await board.locator('.road summary').click();
  await expect(board.locator('.road')).toContainText('invalid stage name');
  await expect(stopOf(board, 'Sprout')).toBeVisible({ timeout: 2000 }); // the answer shows the plan as it is
  await expect(field(board)).toHaveValue('Sprout');
});

test('a name sent twice in one moment is written once, and the answer is what the plan holds', async ({ app, core }) => {
  const road = project(core);
  road('stage', 'add', 'Seed');
  const sent: string[] = [];
  await overlay(app, { forward: { task: (r) => (r.operation === 'road' && (r.accept as string[])[0] !== 'show' && sent.push((r.accept as string[]).join(' ')), r) } });
  const board = await pick(app, core);
  const twice = () => field(board).evaluate((el: HTMLInputElement) => (el.form!.requestSubmit(), el.form!.requestSubmit()));
  await stopOf(board, 'Seed').click();
  await press(board, 'Rename').click();
  await field(board).fill('Sprout');
  await twice();
  await expect(stopOf(board, 'Sprout')).toHaveAttribute('aria-pressed', 'true');
  await expect(press(board, 'Rename')).toBeFocused();
  await expect(board.locator('.road')).not.toContainText('was not saved');
  await press(board, 'Show all').click();
  await press(board, '+ Stage').click();
  await field(board).fill('Harvest');
  await twice();
  await expect(stopOf(board, 'Harvest')).toBeVisible();
  await expect(board.locator('.road')).not.toContainText('was not saved');
  expect(sent).toEqual(['stage rename Seed Sprout', 'stage add Harvest']);
});

test('with a second Mac the road names the Mac that keeps the stages', async ({ app, core }) => {
  project(core);
  await overlay(app, { ops: { machine_status: () => ({
    type: 'machines', local: { display_name: 'Studio' },
    machines: [{ machine: 'portable', channel: { state: 'offline' }, projects: { [core.project('orchard')]: '/remote/orchard' } }],
  }) } });
  const board = await pick(app, core);
  await expect(board.locator('.road')).toContainText('The stages here are kept on Studio. A plan on portable is not shown.');
});

test('a narrow Board keeps all twenty stops in reach', async ({ app, core }) => {
  plan(core, Array.from({ length: 20 }, (_, i) => ({ name: 'Milestone ' + (i + 1), cards: [] })));
  const board = await pick(app, core);
  await board.evaluate((el) => { el.style.maxWidth = '320px'; });
  const button = (name: string) => board.getByRole('button', { name, exact: true });
  await stopOf(board, 'Milestone 20').press('Enter');
  await expect(stopOf(board, 'Milestone 20')).toBeInViewport();
  await expect(stopOf(board, 'Milestone 20')).toHaveAttribute('aria-pressed', 'true');
  await button('See all').click();
  const bounds = await board.boundingBox();
  const box = await board.getByRole('button', { name: 'Show less' }).boundingBox();
  expect(box!.x + box!.width).toBeLessThanOrEqual(bounds!.x + bounds!.width);
  expect(await board.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
});

test('five stops fit a narrow Board, and card numbers name the stage until one is chosen', async ({ app, core }) => {
  plan(core, [
    { name: 'Seed', cards: [] },
    { name: 'Checks', kind: 'safety', cards: [] },
    { name: 'Many tasks at once', cards: [{ id: 'i1', title: 'Water trees' }, { id: 'i2', title: 'Trim branches' }] },
    { name: 'Harvest', cards: [] },
    { name: 'Market', cards: [] },
    { name: 'Later', kind: 'later', cards: [] },
  ]);
  const board = await pick(app, core);
  await board.evaluate((el) => { el.style.maxWidth = '360px'; });
  const stop = stopOf(board, 'Many tasks at once');
  const later = stopOf(board, 'Later');
  await expect(stop).toBeVisible();
  await expect(later).toBeInViewport({ ratio: 0.99 });
  const first = board.getByRole('listitem').filter({ hasText: 'Water trees' });
  await expect(first).toContainText(/2\s*Many tasks at once/);
  await board.getByRole('button', { name: 'See all' }).click();
  expect(Math.abs((await later.boundingBox())!.y - (await stop.boundingBox())!.y)).toBeLessThan(2);
  await stop.click();
  await expect(first).toContainText(/1\s*Water trees/);
});

test('a project of another Mac has no road here: no banner and no question to this core', async ({ app, core }) => {
  project(core);
  const asked: string[] = [];
  await overlay(app, {
    board: (b) => ({ ...b, cards: [...(b.cards as object[]), { ...(b.cards as object[])[0], id: 'far', title: 'Far work', project: '/srv/far/meadow', session_id: null }] }),
    forward: { task: (r) => (r.operation === 'road' && asked.push(r.project as string), r) },
  });
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const board = await openBoard(app, core);
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'meadow' }).click();
  await expect(board.locator('.bproj')).toContainText('meadow');
  await expect(board.locator('.road')).toHaveCount(0);
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'orchard' }).click();
  await expect.poll(() => asked.length).toBeGreaterThan(0);
  expect(asked.filter((p) => p.endsWith('/meadow'))).toEqual([]);
});

test('a folder that is no project of the core has no road, and the core is asked once', async ({ app, core }) => {
  project(core);
  let asked = 0;
  await overlay(app, { forward: { task: (r) => (r.operation === 'road' ? (asked++, { ...r, project: core.home }) : r) } });
  const board = await pick(app, core);
  await expect.poll(() => asked).toBe(1);
  await app.waitForTimeout(5500); // longer than the time between two reads of a plan
  await expect(board.locator('.road')).toHaveCount(0);
  expect(asked).toBe(1);
});

test('the count of "Not now" is the count of the cards that the search leaves', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [{ id: 'i1', title: 'Pick pears', not_now: 'Rain' }, { id: 'i2', title: 'Trim hedge', not_now: 'Rain' }, { id: 'i3', title: 'Pick apples' }] }]);
  const board = await pick(app, core);
  const deferred = board.getByRole('button', { name: /^Not now/ });
  await expect(deferred).toHaveText('Not now 2');
  const search = board.getByRole('textbox', { name: 'Search cards' });
  await search.fill('hedge');
  await expect(deferred).toHaveText('Not now 1');
  await deferred.click();
  await expect(board.locator('.road-card')).toHaveText(/Trim hedge/);
  await search.fill('apples');
  await expect(deferred).toHaveText('Not now 0');
});

test('a stop tells a screen reader how far its stage is and that it needs the user', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Mend the fence' }, { id: 'i1', title: 'Pick pears' }] }]);
  tasks(core, [{ id: 't1', title: 'Mend the fence', created: 2 }]);
  let needs = false;
  await overlay(app, { board: (b) => ({ ...b, cards: (b.cards as { id: string; task?: string }[]).map((c) => (needs && (c.id === 't1' || c.task === 't1') ? { ...c, source: 'item', id: 't1', is_code_item: true, item_status: 'needs_you' } : c)) }) });
  const board = await pick(app, core);
  await expect(board.getByRole('button', { name: 'Harvest, 0 of 2 done', exact: true })).toBeVisible();
  // The Board stands still while the focus is in it, and the choice of the project left it there.
  await board.locator('.bproj').blur();
  needs = true;
  await expect(board.getByRole('button', { name: 'Harvest, 0 of 2 done, Needs you', exact: true })).toBeVisible();
});

const ids = (road: ReturnType<typeof project>, stage: number) => road('show').stages[stage].cards.map((c: { card: { id: string } }) => c.card.id);
const detail = (board: Locator) => board.locator('.wdetail');
const undoLine = (app: Page) => app.locator('footer.status .undoline');

test('an idea opens with its words, moves up and down and to another stage, and Undo puts it back', async ({ app, core }) => {
  plan(core, [
    { name: 'Harvest', cards: [{ id: 'i1', title: 'Pick pears', note: 'Morning\nStart on the north side.' }, { id: 'i2', title: 'Pick apples', not_now: 'Later' }, { id: 'i3', title: 'Pick plums' }, { id: 'i4', title: 'Pick figs' }] },
    { name: 'Market', cards: [{ id: 'i5', title: 'Rent a stall' }] },
  ]);
  const road = (...args: string[]) => core.cli('task', 'road', '--project', core.project('orchard'), '--json', ...args);
  const board = await pick(app, core);
  await press(board, 'Pick pears').press('Enter');
  await expect(detail(board)).toContainText(/Pick pears.*Morning.*Start on the north side/s);
  await expect(press(detail(board), 'Move up')).toHaveCount(0); // it is the first
  await press(detail(board), 'Move down').click();
  await expect.poll(() => ids(road, 0)).toEqual(['i2', 'i3', 'i1', 'i4']); // past the next card to do, not past the one that waits
  await press(detail(board), 'Move down').click();
  await expect.poll(() => ids(road, 0)).toEqual(['i2', 'i3', 'i4', 'i1']);
  await press(detail(board), 'Move up').click();
  await expect.poll(() => ids(road, 0)).toEqual(['i2', 'i3', 'i1', 'i4']);
  await detail(board).getByRole('combobox', { name: 'Move to another stage' }).selectOption('Market');
  await expect.poll(() => ids(road, 1)).toEqual(['i5', 'i1']);
  await expect(undoLine(app)).toContainText('Pick pears moved to Market');
  await undoLine(app).getByRole('button', { name: /Undo/ }).click();
  await expect.poll(() => ids(road, 0)).toEqual(['i2', 'i3', 'i1', 'i4']);
  await press(detail(board), 'Close').click();
  await expect(detail(board)).toHaveCount(0);
  await expect(press(board, 'Pick pears')).toBeFocused();
});

test('a task goes to "Not now" with a reason and comes back, each with Undo', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Mend the fence' }] }]);
  const road = (...args: string[]) => core.cli('task', 'road', '--project', core.project('orchard'), '--json', ...args);
  const why = () => road('show').stages[0].cards[0].card.not_now;
  tasks(core, [{ id: 't1', title: 'Mend the fence', created: 2 }]);
  const board = await pick(app, core);
  await board.locator('.wcard').filter({ hasText: 'Mend the fence' }).click();
  await press(detail(board), 'Not now').click();
  await expect(detail(board)).toContainText('When should it come back?');
  await press(detail(board), 'With a new case').click();
  await expect.poll(why).toBe('With a new case');
  await expect(undoLine(app)).toContainText('Mend the fence is in Not now');
  await expect(board.getByRole('button', { name: /^Not now 1/ })).toBeVisible();
  await undoLine(app).getByRole('button', { name: /Undo/ }).click();
  await expect.poll(why).toBeUndefined();
  road('defer', 't1', 'After the rain');
  await expect(press(detail(board), 'Take it back')).toBeVisible({ timeout: 8000 });
  await press(detail(board), 'Take it back').click();
  await expect.poll(why).toBeUndefined();
  await undoLine(app).getByRole('button', { name: /Undo/ }).click();
  await expect.poll(why).toBe('After the rain');
});

test('a task outside the plan is put into a stage, and Undo takes it out', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [] }]);
  const road = (...args: string[]) => core.cli('task', 'road', '--project', core.project('orchard'), '--json', ...args);
  tasks(core, [{ id: 't1', title: 'Mend the fence', created: 2 }]);
  const board = await pick(app, core);
  await board.locator('.wcard').filter({ hasText: 'Mend the fence' }).click();
  await expect(press(detail(board), 'Not now')).toHaveCount(0); // only a card of the plan can wait there
  await detail(board).getByRole('combobox', { name: 'Move to another stage' }).selectOption('Harvest');
  await expect.poll(() => ids(road, 0)).toEqual(['t1@2']);
  await undoLine(app).getByRole('button', { name: /Undo/ }).click();
  await expect.poll(() => ids(road, 0)).toEqual([]);
});

/** A plan of three ideas in Harvest and one in Market; the Lead placed "Pick plums". */
function garden(core: Core) {
  const idea = (id: string, title: string, by = 'user') => ({ id, title, by });
  plan(core, [
    { name: 'Harvest', cards: [idea('i1', 'Pick pears'), idea('i2', 'Pick plums', 'lead'), idea('i3', 'Pick figs')] },
    { name: 'Market', cards: [idea('i4', 'Rent a stall')] },
  ]);
  return (...args: string[]) => core.cli('task', 'road', '--project', core.project('orchard'), '--json', ...args);
}
const undo = (app: Page) => undoLine(app).getByRole('button', { name: /Undo/ }).click();

test('Undo restores a stage name and removes a newly added stage', async ({ app, core }) => {
  const road = project(core);
  const board = await pick(app, core);
  await press(board, '+ Stage').click();
  await field(board).fill('Harvest');
  await field(board).press('Enter');
  await expect(stopOf(board, 'Harvest')).toBeVisible();
  await undo(app);
  await expect(board.locator('.road')).toContainText('No stages yet');
  expect(road('show').stages).toEqual([]);
  await press(board, '+ Stage').click();
  await field(board).fill('Market');
  await field(board).press('Enter');
  await press(board, 'Rename').click();
  await field(board).fill('Sales');
  await field(board).press('Enter');
  await expect(stopOf(board, 'Sales')).toBeVisible();
  await undo(app);
  await expect(stopOf(board, 'Market')).toHaveAttribute('aria-pressed', 'true');
  expect(road('show').stages[0].name).toBe('Market');
});

test('Parts and Parent open the linked tasks without adding a wait', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Harvest fruit' }, { id: 't2@3', title: 'Pick apples' }] }]);
  tasks(core, [{ id: 't1', title: 'Harvest fruit', created: 2 }, { id: 't2', title: 'Pick apples', created: 3, parent: 't1' }]);
  const board = await pick(app, core);
  await board.locator('.wcard').filter({ hasText: 'Harvest fruit' }).first().click();
  await detail(board).getByRole('region', { name: 'Parts' }).getByRole('button', { name: /Pick apples/ }).click();
  await expect(detail(board).locator('h2')).toContainText('Pick apples');
  await expect(detail(board).getByRole('region', { name: 'Order' })).toHaveCount(0);
  await detail(board).getByRole('region', { name: 'Parent' }).getByRole('button', { name: /Harvest fruit/ }).click();
  await expect(detail(board).locator('h2')).toContainText('Harvest fruit');
});

const to = (board: Locator, stage: string) => detail(board).getByRole('combobox', { name: 'Move to another stage' }).selectOption(stage);

test('a card can move to a stage ending in token: and back with Undo', async ({ app, core }) => {
  const road = garden(core);
  road('stage', 'rename', 'Market', 'Check token:');
  const board = await pick(app, core);
  await press(board, 'Pick plums').click();
  await to(board, 'Check token:');
  await expect.poll(() => ids(road, 1)).toEqual(['i4', 'i2']);
  await undo(app);
  await expect.poll(() => ids(road, 0)).toEqual(['i1', 'i2', 'i3']);
});

test('Undo brings the whole entry back, and refuses if either stage has since changed', async ({ app, core }) => {
  const road = garden(core);
  const board = await pick(app, core);
  await press(board, 'Pick plums').click();
  await to(board, 'Market');
  await expect.poll(() => ids(road, 1)).toEqual(['i4', 'i2']);
  await undo(app);
  await expect.poll(() => ids(road, 0)).toEqual(['i1', 'i2', 'i3']);
  expect(road('show').stages[0].cards[1].card.by).toBe('lead'); // so the Lead can still move it
  await press(detail(board), 'Close').click();
  await press(board, 'Pick pears').click();
  await to(board, 'Market');
  await expect.poll(() => ids(road, 1)).toEqual(['i4', 'i1']);
  road('move', 'i2', 'Market', '--end');
  await undo(app);
  await expect(undoLine(app)).toContainText('Somebody changed this card. Look again.');
  expect(ids(road, 0)).toEqual(['i3']);
  expect(ids(road, 1)).toEqual(['i4', 'i1', 'i2']);
});

test('a step and its Undo never write over the change of another window', async ({ app, core }) => {
  const road = garden(core);
  const board = await pick(app, core);
  await press(board, 'Pick pears').click();
  await to(board, 'Market');
  await expect(undoLine(app)).toContainText('Pick pears moved to Market');
  road('defer', 'i1', 'Rain');
  await undo(app);
  await expect(undoLine(app)).toContainText('Somebody changed this card. Look again.');
  expect(ids(road, 1)).toEqual(['i4', 'i1']);
  await expect(press(detail(board), 'Take it back')).toBeVisible({ timeout: 2000 }); // the plan as it is now
  await press(detail(board), 'Close').click();
  await press(board, 'Pick plums').click();
  road('defer', 'i2', 'Snow');
  await press(detail(board), 'Move down').click();
  await expect(board.locator('.road')).toContainText('Somebody changed this card. Look again.');
  expect(ids(road, 0)).toEqual(['i2', 'i3']);
  await expect(press(detail(board), 'Take it back')).toBeVisible({ timeout: 2000 });
});

test('two presses in one moment are one step', async ({ app, core }) => {
  const road = garden(core);
  const sent: string[] = [];
  await overlay(app, { forward: { task: (r) => (r.operation === 'road' && (r.accept as string[])[0] !== 'show' && sent.push('step'), r) } });
  const board = await pick(app, core);
  await press(board, 'Pick pears').click();
  await press(detail(board), 'Move down').evaluate((el: HTMLButtonElement) => (el.click(), el.click()));
  await expect.poll(() => ids(road, 0)).toEqual(['i2', 'i1', 'i3']);
  await expect(undoLine(app)).toContainText('Pick pears has a new place');
  expect(sent).toHaveLength(1);
  await expect(board.locator('.road')).not.toContainText('was not saved');
});

test('the focus goes to the card when its button is gone, and "Not now" can be left', async ({ app, core }) => {
  const road = garden(core);
  const board = await pick(app, core);
  await press(board, 'Pick plums').press('Enter');
  await press(detail(board), 'Move down').press('Enter');
  await expect(press(detail(board), 'Move down')).toHaveCount(0); // it is the last one now
  await expect(press(board, 'Pick plums')).toBeFocused();
  await press(detail(board), 'Move up').press('Enter');
  await expect.poll(() => ids(road, 0)).toEqual(['i1', 'i2', 'i3']);
  await expect(press(detail(board), 'Move up')).toBeFocused(); // still there: it can be pressed again
  await press(detail(board), 'Not now').press('Enter');
  await expect(press(detail(board), 'With a new case')).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(press(detail(board), 'Not now')).toBeFocused(); // only the choice closed
  await press(detail(board), 'Not now').press('Enter');
  await press(detail(board), 'Cancel').press('Enter');
  await expect(press(detail(board), 'Not now')).toBeFocused();
  await press(detail(board), 'Not now').press('Enter');
  await press(detail(board), 'Only when I ask').press('Enter');
  await expect(press(detail(board), 'Take it back')).toBeVisible();
  await expect(press(board, 'Pick plums')).toBeFocused(); // its card stays drawn under Not now while open
  await press(detail(board), 'Take it back').press('Enter');
  await expect(press(board, 'Pick plums')).toBeFocused();
});

test('a card shows what it needs first and what waits for it, and a press on a name opens that card', async ({ app, core }) => {
  plan(core, [
    { name: 'Harvest', cards: [
      { id: 't1@2', title: 'Mend the fence' },
      { id: 'i1', title: 'Pick pears', needs: ['t1@2'] },
      ...[2, 3, 4, 5].map((n) => ({ id: 'i' + n, title: 'Fill basket ' + n, needs: ['i1'] })),
      { id: 't2@3', title: 'Paint the shed' },
    ] },
    { name: 'Market', cards: [{ id: 't3@4', title: 'Rent a stall' }, { id: 'i6', title: 'Sell pears', needs: ['t2@3'] }] },
  ]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Paint the shed', created: 3, closed: { at: Date.now(), how: 'done', open_work: false } },
    { id: 't3', title: 'Rent a stall', created: 4, after: ['t4', 't8'] },
    { id: 't4', title: 'Call the town', created: 5 },
  ]);
  const board = await pick(app, core);
  const card = (title: string) => board.locator('.road-card').filter({ has: app.locator('.wtt, .road-open', { hasText: title }) });
  const pears = card('Pick pears');
  await expect(pears.getByRole('button', { name: 'Better first: Mend the fence, To do' })).toBeVisible(); // advice of the plan
  await expect(pears.getByRole('button', { name: /^Waits for this card: / })).toHaveCount(3);
  await expect(pears).toContainText('+ 1 more');
  await expect(card('Mend the fence').getByRole('button', { name: 'Waits for this card: Pick pears, To do' })).toBeVisible();
  // A wait of the task itself is said as one, also for a task on no stage, and for one that is gone.
  await expect(card('Rent a stall').getByRole('button', { name: 'Needed first: Call the town, To do' })).toBeVisible();
  await expect(card('Rent a stall')).toContainText('Waits for a task that is gone: t8');
  await expect(card('Sell pears').locator('.road-rel')).toHaveCount(0); // what it needs is done
  await pears.getByRole('button', { name: /^Better first/ }).press('Enter');
  await expect(board.locator('.wdetail h2')).toContainText('Mend the fence');
  const relations = press(board, 'Relations');
  await expect(relations).toHaveAttribute('aria-pressed', 'true');
  await relations.click();
  await expect(board.locator('.road-rel')).toHaveCount(0);
});

test('a plan without relations has no button for them', async ({ app, core }) => {
  garden(core);
  const board = await pick(app, core);
  await expect(stopOf(board, 'Harvest')).toBeVisible();
  await expect(press(board, 'Relations')).toHaveCount(0);
});

test('the detail of a card shows its order: what comes first, the card, and all that wait for it', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 't1@2', title: 'Mend the fence' },
    { id: 'i1', title: 'Pick pears', needs: ['t1@2', 't2@3'] },
    ...[2, 3, 4, 5].map((n) => ({ id: 'i' + n, title: 'Fill basket ' + n, needs: ['i1'] })),
    { id: 't2@3', title: 'Paint the shed' },
  ] }]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Paint the shed', created: 3, closed: { at: Date.now(), how: 'done', open_work: false } },
  ]);
  const board = await pick(app, core);
  await press(board, 'Pick pears').click();
  const order = detail(board).getByRole('region', { name: 'Order' });
  // Here also what is done, and none is cut.
  await expect(order.getByRole('listitem')).toHaveText([/Mend the fence.*To do/, /Paint the shed.*Done/, 'Pick pears', /Fill basket 2/, /Fill basket 3/, /Fill basket 4/, /Fill basket 5/]);
  await order.getByRole('button', { name: /Mend the fence/ }).press('Enter');
  await expect(detail(board).locator('h2')).toContainText('Mend the fence'); // a live task: the detail of the Board
  await expect(order.getByRole('listitem')).toHaveText(['Mend the fence', /Pick pears/]);
  await order.getByRole('button', { name: /Pick pears/ }).click();
  await press(detail(board), 'Close').click();
  await press(board, 'Fill basket 2').click();
  await expect(order.getByRole('listitem')).toHaveText([/Pick pears/, 'Fill basket 2']);
});

test('two cards that wait for each other stand on both sides, and each row says its side', async ({ app, core }) => {
  // The plan and the task name each other: the core shows it as a conflict and leaves both as they are.
  plan(core, [{ name: 'Harvest', cards: [
    { id: 't1@2', title: 'Mend the fence', needs: ['t2@3'] },
    { id: 't2@3', title: 'Paint the shed' },
    { id: 'i1', title: 'Pick pears', needs: ['t1@2'] },
  ] }]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Paint the shed', created: 3, after: ['t1'] },
  ]);
  const board = await pick(app, core);
  await press(board, 'Pick pears').click();
  const order = detail(board).getByRole('region', { name: 'Order' });
  const row = (name: string) => order.getByRole('button', { name, exact: true });
  await row('Better first: Mend the fence, To do').click();
  await expect(order.getByRole('listitem')).toHaveText([/^Paint the shed/, 'Mend the fence', /^Paint the shed/, /^Pick pears/]);
  await expect(row('Better first: Paint the shed, To do')).toBeVisible();
  await expect(row('Waits for this card: Paint the shed, To do')).toBeVisible();
  // Each side keeps its own rows when another card opens.
  await row('Waits for this card: Paint the shed, To do').click();
  await expect(order.getByRole('listitem')).toHaveText([/^Mend the fence/, 'Paint the shed', /^Mend the fence/]);
  await expect(row('Needed first: Mend the fence, To do')).toBeVisible();
  await expect(row('Waits for this card: Mend the fence, To do')).toBeVisible();
});

test('relations clear the note, paint inside cards at 1000x700 and hide raw waits-on', async ({ app, core }) => {
  await app.setViewportSize({ width: 1000, height: 700 });
  plan(core, [
    { name: 'Harvest', cards: [
      { id: 't1@2', title: 'Mend the fence' },
      { id: 't2@3', title: 'Orchard season' },
      { id: 't3@4', title: 'Harvest fruit' },
      { id: 't4@5', title: 'Pick apples' },
      { id: 'i1', title: 'Pick pears', note: 'Morning\nStart on the north side.', needs: ['t3@4'] },
    ] },
    { name: 'Market', cards: [{ id: 'i2', title: 'Rent a stall', needs: ['i1'] }] },
    { name: 'Checks', kind: 'safety', cards: [{ id: 'i3', title: 'Inspect ladder' }] },
    { name: 'Someday', kind: 'later', cards: [{ id: 'i4', title: 'New tractor' }] },
  ]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Orchard season', created: 3 },
    { id: 't3', title: 'Harvest fruit', created: 4, after: ['t1'] },
    { id: 't4', title: 'Pick apples', created: 5 },
  ]);
  const board = await pick(app, core);
  await press(board, 'See all').click();
  await expect(board).toHaveAttribute('data-road', 'expanded');
  const next = board.locator('.wcol[data-bucket="next"]');
  const card = (title: string) => next.locator('.road-card').filter({ has: app.locator('.wtt, .road-open', { hasText: title }) });

  // The branch line to a waiting card starts below the note on Pick pears.
  const pears = card('Pick pears');
  await expect(pears.getByText('Morning', { exact: true })).toBeVisible();
  const gap = await pears.evaluate((el) => {
    const note = [...el.children].find((c) => c.tagName === 'SPAN' && c.textContent === 'Morning')!;
    const rel = el.querySelector<HTMLElement>('.road-rel[data-side="then"]')!;
    const nr = note.getBoundingClientRect();
    const rr = rel.getBoundingClientRect();
    const cs = getComputedStyle(rel, '::before');
    const px = (v: string) => (v.endsWith('%') ? (parseFloat(v) / 100) * rr.height : parseFloat(v));
    return { noteBottom: nr.bottom, lineTop: rr.bottom - px(cs.bottom) - px(cs.height) };
  });
  expect(gap.lineTop).toBeGreaterThanOrEqual(gap.noteBottom);

  // Every relation name is visible, inside its card and hittable at 1000 x 700.
  const rels = next.locator('.road-rel');
  const relCount = await rels.count();
  expect(relCount).toBeGreaterThanOrEqual(5);
  for (let i = 0; i < relCount; i++) {
    const rel = rels.nth(i);
    await rel.evaluate((el) => el.scrollIntoView({ block: 'center' }));
    await expect(rel).toBeVisible();
    const fit = await rel.evaluate((el) => {
      const name = el.querySelector(':scope > span:last-child') ?? el;
      const c = el.closest('.road-card')!.getBoundingClientRect();
      const r = name.getBoundingClientRect();
      const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      return {
        inside: r.width > 0 && r.height > 0 && r.left >= c.left - 1 && r.right <= c.right + 1 && r.top >= c.top - 1 && r.bottom <= c.bottom + 1,
        hittable: !!hit && el.contains(hit),
        text: name.textContent,
      };
    });
    expect(fit, `relation ${fit.text}`).toEqual({ inside: true, hittable: true, text: fit.text });
  }

  // With relations shown, raw "waits on #t1" is hidden; turning relations off shows "after ..." and waiter counts.
  const harvest = card('Harvest fruit');
  await expect(harvest.getByRole('button', { name: 'Needed first: Mend the fence, To do' })).toBeVisible();
  await expect(harvest.locator('.bwo')).toHaveCount(0);
  await press(board, 'Relations').click();
  await expect(board.locator('.road-rel')).toHaveCount(0);
  await expect(harvest.locator('.road-after')).toHaveText('after Mend the fence');
  await expect(harvest.locator('.bwo')).toHaveCount(0);
  await expect(card('Mend the fence').locator('.road-waiters')).toHaveText('1 card waits for it');
});

test('a wait whose blocker is in Review keeps its waits-on label while visible relations hide only theirs', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 't1@2', title: 'Mend the fence' },
    { id: 't2@3', title: 'Pick apples' },
    { id: 't3@4', title: 'Harvest fruit' },
  ] }]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Pick apples', created: 3 },
    { id: 't3', title: 'Harvest fruit', created: 4, after: ['t1', 't2'] },
  ]);
  await overlay(app, { board: (b) => ({ ...b, cards: (b.cards as { id: string; task?: string }[]).map((c) => (c.id === 't1' || c.task === 't1' ? { ...c, source: 'item', id: 't1', is_code_item: true, item_status: 'review' } : c)) }) });
  const board = await pick(app, core);
  await expect(board.locator('.wcol[data-bucket="done"]')).toContainText('Mend the fence');
  const harvest = board.locator('.wcol[data-bucket="next"] .road-card').filter({ has: app.locator('.wtt', { hasText: 'Harvest fruit' }) });
  await expect(harvest.getByRole('button', { name: 'Needed first: Pick apples, To do' })).toBeVisible();
  await expect(harvest.locator('.road-rel')).toHaveCount(1);
  await expect(harvest.locator('.bwo')).toHaveText(['waits on #t1']);
  await press(board, 'Relations').click();
  await expect(harvest.locator('.road-rel')).toHaveCount(0);
  await expect(harvest.locator('.road-after')).toHaveText('after Pick apples');
  await expect(harvest.locator('.bwo')).toHaveText(['waits on #t1']);
});

async function dragTo(app: Page, from: Locator, to: Locator, at: 'top' | 'middle' | 'bottom' = 'middle') {
  const a = (await from.boundingBox())!;
  const b = (await to.boundingBox())!;
  const y = at === 'top' ? b.y + 4 : at === 'bottom' ? b.y + b.height - 4 : b.y + b.height / 2;
  await app.mouse.move(a.x + a.width / 2, a.y + a.height / 2);
  await app.mouse.down();
  await app.mouse.move(a.x + a.width / 2 + 8, a.y + a.height / 2 + 8, { steps: 3 });
  await app.mouse.move(b.x + b.width / 2, y, { steps: 6 });
  await app.mouse.up();
}

test('a card drags to another stage and to a place in the order, with Undo and conflict refusal', async ({ app, core }) => {
  const road = garden(core);
  const board = await pick(app, core);
  const card = (title: string) => board.locator('.road-card').filter({ has: app.locator('.road-open, .wtt', { hasText: title }) });

  await dragTo(app, card('Pick pears'), card('Pick figs'), 'bottom');
  await expect.poll(() => ids(road, 0)).toEqual(['i2', 'i3', 'i1']);
  await expect(undoLine(app)).toContainText('Pick pears has a new place');
  await expect(detail(board)).toHaveCount(0);
  await undo(app);
  await expect.poll(() => ids(road, 0)).toEqual(['i1', 'i2', 'i3']);

  await dragTo(app, card('Pick plums'), stopOf(board, 'Market'));
  await expect.poll(() => ids(road, 1)).toEqual(['i4', 'i2']);
  await expect(undoLine(app)).toContainText('Pick plums moved to Market');
  await undo(app);
  await expect.poll(() => ids(road, 0)).toEqual(['i1', 'i2', 'i3']);

  road('defer', 'i1', 'Rain');
  await dragTo(app, card('Pick pears'), stopOf(board, 'Market'));
  await expect(board.locator('.road')).toContainText('Somebody changed this card. Look again.');
  expect(ids(road, 1)).toEqual(['i4']);
});

test('a card drags to "Not now" and back to To do, and wrong columns refuse the drop', async ({ app, core }) => {
  const road = garden(core);
  const board = await pick(app, core);
  const card = (title: string) => board.locator('.road-card').filter({ has: app.locator('.road-open, .wtt', { hasText: title }) });
  const why = (id: string) => road('show').stages.flatMap((s: { cards: { card: { id: string; not_now?: string } }[] }) => s.cards).find((c: { card: { id: string } }) => c.card.id === id)?.card.not_now;

  await expect(board.getByRole('button', { name: /^Not now/ })).toHaveText('Not now 0');
  const pears = (await card('Pick pears').boundingBox())!;
  await app.mouse.move(pears.x + pears.width / 2, pears.y + pears.height / 2);
  await app.mouse.down();
  await app.mouse.move(pears.x + pears.width / 2 + 8, pears.y + pears.height / 2 + 8, { steps: 3 });
  const deferZone = board.locator('.road-drop-defer');
  await expect(deferZone).toBeVisible();
  const dz = (await deferZone.boundingBox())!;
  await app.mouse.move(dz.x + dz.width / 2, dz.y + dz.height / 2, { steps: 6 });
  await app.mouse.up();
  await expect.poll(() => why('i1')).toBe('Only when I ask');
  await expect(undoLine(app)).toContainText('Pick pears is in Not now');
  await undo(app);
  await expect.poll(() => why('i1')).toBeUndefined();

  road('defer', 'i1', 'Rain');
  await expect(board.getByRole('button', { name: /^Not now 1/ })).toBeVisible({ timeout: 8000 });
  await board.getByRole('button', { name: /^Not now 1/ }).click();
  await expect(card('Pick pears')).toBeVisible();
  await dragTo(app, card('Pick pears'), card('Pick plums'), 'top');
  await expect.poll(() => why('i1')).toBeUndefined();
  await expect.poll(() => ids(road, 0)).toEqual(['i1', 'i2', 'i3']);
  await expect(undoLine(app)).toContainText('Pick pears is to do again');
  await undo(app);
  await expect.poll(() => why('i1')).toBe('Rain');

  await dragTo(app, card('Pick plums'), board.locator('.wcol[data-bucket="working"]'));
  await expect(board.locator('.road')).toContainText('Working follows the real work. A card moves there by itself.');
  expect(ids(road, 0)).toEqual(['i1', 'i2', 'i3']);
});

test('hover or keyboard focus draws thin lines between related cards and dims unrelated ones', async ({ app, core }) => {
  plan(core, [
    { name: 'Harvest', cards: [
      { id: 't1@2', title: 'Mend the fence' },
      { id: 'i1', title: 'Pick pears', needs: ['t1@2'] },
      { id: 'i2', title: 'Trim hedge' },
    ] },
    { name: 'Market', cards: [{ id: 'i3', title: 'Sell pears', needs: ['i1'] }] },
  ]);
  tasks(core, [{ id: 't1', title: 'Mend the fence', created: 2 }]);
  const board = await pick(app, core);
  const card = (title: string) => board.locator('.road-card').filter({ has: app.locator('.road-open, .wtt', { hasText: title }) });

  await expect(board.locator('.road-lines')).toHaveCount(0);
  await card('Pick pears').hover();
  await expect(board.locator('.road-lines path')).toHaveCount(2);
  await expect(board.locator('.road-lines circle')).toHaveCount(2);
  await expect(stopOf(board, 'Market')).toHaveAttribute('data-rel-stage', 'true');
  await expect.poll(() => card('Trim hedge').evaluate((el) => Number(getComputedStyle(el).opacity))).toBeLessThan(0.5);

  await app.mouse.move(2, 2);
  await expect(board.locator('.road-lines')).toHaveCount(0);

  await press(board, 'Pick pears').focus();
  await expect(board.locator('.road-lines path')).toHaveCount(2);
  await expect(board.locator('.road-lines circle')).toHaveCount(2);
});

test('the four roadmap columns have equal widths with one card per row and no horizontal scroll at 1440, 1000 and 700 px', async ({ app, core }) => {
  plan(core, [
    { name: 'Harvest', cards: [
      { id: 't1@2', title: 'Mend the fence' },
      { id: 't2@3', title: 'Orchard season' },
      { id: 't3@4', title: 'Harvest fruit' },
      { id: 'i1', title: 'Pick pears', note: 'Morning\nStart on the north side.', needs: ['t3@4'] },
    ] },
    { name: 'Market', cards: [{ id: 'i2', title: 'Rent a stall', needs: ['i1'] }] },
  ]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Orchard season', created: 3 },
    { id: 't3', title: 'Harvest fruit', created: 4, after: ['t1'] },
  ]);
  const board = await pick(app, core);
  await press(board, 'See all').click();
  await expect(board).toHaveAttribute('data-road', 'expanded');
  for (const [width, height] of [[1440, 900], [1000, 700], [700, 700]] as const) {
    await app.setViewportSize({ width, height });
    await expect.poll(async () => board.locator('.wcol').evaluateAll((cols) => {
      const widths = cols.map((c) => c.getBoundingClientRect().width);
      return Math.max(...widths) - Math.min(...widths);
    })).toBeLessThan(2);
    const fit = await board.evaluate((el) => {
      const wcols = el.querySelector<HTMLElement>('.wcols')!;
      const next = el.querySelector<HTMLElement>('.wcol[data-bucket="next"]')!;
      const nextBox = next.getBoundingClientRect();
      const cards = [...next.querySelectorAll<HTMLElement>('.road-card')].map((c) => c.getBoundingClientRect());
      const xCols = new Set(cards.map((r) => Math.round(r.left / 10))).size;
      const cut = cards.some((r) => r.left < nextBox.left - 1 || r.right > nextBox.right + 1 || r.width <= 0);
      return {
        boardScroll: el.scrollWidth - el.clientWidth,
        colsScroll: wcols.scrollWidth - wcols.clientWidth,
        xCols,
        cut,
      };
    });
    expect(fit.boardScroll, `${width}x${height} board`).toBeLessThanOrEqual(1);
    expect(fit.colsScroll, `${width}x${height} wcols`).toBeLessThanOrEqual(1);
    expect(fit.xCols, `${width}x${height} cards per row`).toBe(1);
    expect(fit.cut, `${width}x${height} cut`).toBe(false);
  }
  // A detail pulled to its widest leaves the columns 200 px: they scroll, they do not shrink to nothing.
  await app.setViewportSize({ width: 1440, height: 900 });
  const thin = await board.locator('.wcols').evaluate((el: HTMLElement) => {
    el.style.flex = 'none';
    el.style.width = '200px';
    return Math.min(...[...el.querySelectorAll('.wcol')].map((c) => c.getBoundingClientRect().width));
  });
  expect(thin).toBeGreaterThanOrEqual(120);
});

test('every roadmap card shows one state mark before its title, including task cards with Change, and none is doubled', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 't1@2', title: 'Mend the fence' },
    { id: 't2@3', title: 'Repair crates' },
    { id: 'i1', title: 'Pick pears' },
  ] }]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Repair crates', created: 3, closed: { at: Date.now(), how: 'done', open_work: false } },
  ]);
  const board = await pick(app, core);
  const card = (title: string) => board.locator('.road-card').filter({ has: app.locator('.wtt, .road-open', { hasText: title }) });
  const fence = card('Mend the fence');
  await expect(fence.getByRole('button', { name: 'Change' })).toBeVisible();
  for (const target of [fence, card('Pick pears')]) {
    const mark = target.locator('.wt > .bcol-ic[data-col-icon="todo"], .road-open > .bcol-ic[data-col-icon="todo"]');
    await expect(mark).toHaveCount(1);
    await expect(mark).toHaveAttribute('aria-hidden', 'true');
    await expect(target.locator('.wt > :is(.bdot, .st, .bcol-ic), .road-open > :is(.bdot, .st, .bcol-ic)')).toHaveCount(1);
  }
  const order = await fence.evaluate((el) => {
    const mark = el.querySelector('.wt > .bcol-ic')!.getBoundingClientRect();
    const title = el.querySelector('.wt > .wtt')!.getBoundingClientRect();
    return { markRight: mark.right, titleLeft: title.left };
  });
  expect(order.markRight).toBeLessThanOrEqual(order.titleLeft + 1);
  await expect(fence.getByRole('button', { name: 'Mend the fence, To do', exact: true })).toBeVisible();
  await expect(card('Repair crates').locator('.wt > :is(.bdot, .st, .bcol-ic)')).toHaveCount(1);
  await expect(board.locator('.wcol[data-bucket="working"] .wcard .wt > :is(.bdot, .st, .bcol-ic)')).toHaveCount(1);
  // In All projects, a project with a roadmap keeps its state circle; a project without one keeps WatchCard unchanged from main.
  const meadow = core.project('meadow');
  core.shell(meadow, 'quiet');
  const ledgerPath = path.join(core.home, 'ledger.json');
  const ledger = JSON.parse(fs.readFileSync(ledgerPath, 'utf8'));
  ledger.tasks.push({ id: 't3', title: 'Mow grass', created: 4, place: meadow, updated: Date.now() });
  fs.writeFileSync(ledgerPath, JSON.stringify(ledger));
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'All projects' }).click();
  await expect(board.locator('.road')).toHaveCount(0);
  await expect(board.locator('.wcard').filter({ has: app.locator('.wtt', { hasText: 'Mend the fence' }) }).locator('.wt > .bcol-ic')).toHaveCount(1);
  await expect(board.locator('.wcard').filter({ has: app.locator('.wtt', { hasText: 'Mow grass' }) }).locator('.wt > .bcol-ic')).toHaveCount(0);
});

test('All projects shows project lanes with pin, fold, small road, empty projects, stage jump and hides Lanes options', async ({ app, core }) => {
  const orchard = core.project('orchard');
  const meadow = core.project('meadow');
  const nursery = core.project('nursery');
  busyShell(core, orchard, 'Orchard work');
  busyShell(core, meadow, 'Meadow work');
  core.cli('task', 'road', '--project', orchard, '--json', 'stage', 'add', 'Harvest');
  fs.writeFileSync(file(core), JSON.stringify({
    v: 1,
    stages: [
      { name: 'Harvest', cards: [{ id: 'i1', title: 'Pick pears' }, { id: 'i2', title: 'Pick cherries', not_now: 'Rain' }] },
      { name: 'Someday', kind: 'later', cards: [{ id: 'i3', title: 'New tractor' }] },
    ],
  }));
  expect(core.windowAsk({ op: 'tree_edit', edit: { op: 'add', project: nursery, added: true } }).Ok).toBeTruthy();
  expect(core.windowAsk({ op: 'tree_edit', edit: { op: 'pin', project: orchard, pinned: true } }).Ok).toBeTruthy();
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const board = await openBoard(app, core);
  const lanes = board.locator('.wlane');
  await expect(lanes).toHaveCount(3);
  await expect(lanes.first().locator('.blname')).toHaveText('orchard');
  await expect(lanes.first().locator('.road-pin')).toHaveAttribute('title', 'Pinned, as in the project tree');
  await expect(lanes.first()).toContainText('0 of 2 done');
  const laneRoad = lanes.first().getByRole('group', { name: 'Stages of orchard' });
  await expect(laneRoad.getByRole('button', { name: 'Harvest, 0 of 2 done' })).toBeVisible();
  await expect(laneRoad.getByRole('button', { name: 'Someday, 1 idea' })).toBeVisible();
  const meadowLane = lanes.filter({ has: app.locator('.blname', { hasText: /^meadow$/ }) });
  await expect(meadowLane).toContainText('1 card, no stages');
  const nurseryLane = lanes.filter({ has: app.locator('.blname', { hasText: /^nursery$/ }) });
  await expect(nurseryLane).toContainText('0 cards, no stages');
  // Project picker lists pinned first with "pinned" mark.
  await board.locator('.bproj').click();
  await expect(board.getByRole('option').nth(1)).toContainText(/orchard.*pinned/);
  await app.keyboard.press('Escape');
  // View options hides the three Lanes choices when a roadmap is present.
  await board.getByRole('button', { name: 'View options' }).click();
  const menu = app.getByRole('menu', { name: 'View options' });
  await expect(menu.getByRole('menuitemradio', { name: /Lanes:/ })).toHaveCount(0);
  await app.keyboard.press('Escape');
  // Fold and unfold by keyboard.
  const foldBtn = board.getByRole('button', { name: 'Fold orchard' });
  await foldBtn.focus();
  await app.keyboard.press('Enter');
  await expect(board.getByRole('button', { name: 'Unfold orchard' })).toHaveAttribute('aria-expanded', 'false');
  await expect(board.locator('.road-card').filter({ hasText: 'Pick pears' })).toHaveCount(0);
  await app.keyboard.press('Space');
  await expect(board.locator('.road-card').filter({ hasText: 'Pick pears' })).toBeVisible();
  // Clicking a stop opens that project directly on that stage.
  await laneRoad.getByRole('button', { name: /^Harvest/ }).click();
  await expect(board.locator('.bproj')).toContainText('orchard');
  await expect(stopOf(board, 'Harvest')).toHaveAttribute('aria-pressed', 'true');
  // Back to All projects, clicking a project name opens only that project.
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'All projects' }).click();
  await board.locator('.wlane .road-lane-name', { hasText: /^meadow$/ }).click();
  await expect(board.locator('.bproj')).toContainText('meadow');
});

test('All projects shows clear linked-Mac states (shared, remote online, remote offline) and never asks this core for remote roads', async ({ app, core }) => {
  const orchard = core.project('orchard');
  plan(core, [{ name: 'Harvest', cards: [{ id: 'i1', title: 'Pick pears' }] }]);
  const asked: string[] = [];
  await overlay(app, {
    board: (b) => ({
      ...b,
      cards: [
        ...(b.cards as object[]),
        { ...(b.cards as object[])[0], id: 'far-up', title: 'Far online work', project: '/srv/far/meadow', session_id: null },
        { ...(b.cards as object[])[0], id: 'far-down', title: 'Far offline work', project: '/srv/far/barn', session_id: null },
      ],
    }),
    ops: {
      machine_status: () => ({
        type: 'machines',
        local: { display_name: 'Studio' },
        machines: [
          { machine: 'portable', channel: { state: 'up' }, projects: { [orchard]: '/remote/orchard' }, folders: { '/srv/far/meadow': { path: '/srv/far/meadow', state: 'ok', source: 'owner', checked_at_ms: 1 } } },
          { machine: 'mini', channel: { state: 'down' }, projects: {}, folders: { '/srv/far/barn': { path: '/srv/far/barn', state: 'ok', source: 'owner', checked_at_ms: 1 } } },
        ],
      }),
    },
    forward: { task: (r) => (r.operation === 'road' && asked.push(r.project as string), r) },
  });
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const board = await openBoard(app, core);
  const lane = (name: string) => board.locator('.wlane').filter({ has: app.locator('.blname', { hasText: new RegExp(`^${name}$`) }) });
  await expect(lane('orchard')).toContainText('Studio · linked to portable');
  await expect(lane('orchard').locator('.road-lane-mac')).toHaveAttribute('title', 'The stages here are kept on Studio. A plan on portable is not shown.');
  await expect(lane('orchard').getByRole('group', { name: 'Stages of orchard' })).toBeVisible();
  await expect(lane('meadow').locator('.road-lane-mac')).toHaveText('On portable');
  await expect(lane('meadow').locator('.road-lane-mac')).toHaveAttribute('data-state', 'remote');
  await expect(lane('barn').locator('.road-lane-mac')).toHaveText('On mini · offline');
  await expect(lane('barn').locator('.road-lane-mac')).toHaveAttribute('data-state', 'offline');
  expect(asked.filter((p) => p.startsWith('/srv/far/'))).toEqual([]);
});

test('adding a card on a roadmap puts it in a chosen stage with Undo, and opens its detail', async ({ app, core }) => {
  const road = garden(core);
  const board = await pick(app, core);
  await press(board, '+ Card').click();
  const input = board.getByRole('textbox', { name: 'New card' });
  await expect(input).toBeFocused();
  await input.fill('Pick apricots');
  await input.press('Enter');
  const stage = board.getByRole('combobox', { name: 'Stage' });
  await stage.selectOption('Market');
  await input.fill('   ');
  await press(board, 'Put it there').click();
  await expect(board.locator('.road-add [role="alert"]')).toBeVisible();
  await input.fill('Pick apricots');
  road('stage', 'rename', 'Market', 'Sale');
  await press(board, 'Put it there').click();
  await expect(board.locator('.road-add [role="alert"]')).toBeVisible();
  await expect(input).toHaveValue('Pick apricots');
  await stage.selectOption('Sale');
  await press(board, 'Put it there').click();
  await expect(detail(board).locator('h2')).toContainText('Pick apricots');
  await expect.poll(() => road('show').stages[1].cards.map((e: { card: { title: string } }) => e.card.title)).toEqual(['Rent a stall', 'Pick apricots']);
  await undo(app);
  await expect.poll(() => road('show').stages[1].cards.map((e: { card: { title: string } }) => e.card.title)).toEqual(['Rent a stall']);
});

test('adding a card as a part creates a child task linked into its parent stage', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Harvest fruit' }] }]);
  tasks(core, [{ id: 't1', title: 'Harvest fruit', created: 2 }]);
  const road = (...args: string[]) => core.cli('task', 'road', '--project', core.project('orchard'), '--json', ...args);
  const board = await pick(app, core);
  await stopOf(board, 'Harvest').click();
  await press(board, '+ Card').click();
  const input = board.getByRole('textbox', { name: 'New card' });
  await input.fill('Wash baskets');
  await press(board, 'Add').click();
  await board.getByRole('combobox', { name: 'Part of' }).selectOption({ label: 'Harvest fruit' });
  await press(board, 'Add it there as a part').click();
  await expect.poll(() => road('show').stages[0].cards.map((e: { card: { title: string } }) => e.card.title)).toContain('Wash baskets');
  await board.locator('.wcard').filter({ hasText: 'Harvest fruit' }).first().click();
  await expect(detail(board).getByRole('region', { name: 'Parts' })).toContainText('Wash baskets');
});

test('adding a card on a roadmap can be left with Escape and keeps today dialog without stages', async ({ app, core }) => {
  garden(core);
  const board = await pick(app, core);
  await press(board, '+ Card').click();
  const input = board.getByRole('textbox', { name: 'New card' });
  await input.fill('Never mind');
  await input.press('Escape');
  await expect(input).toHaveCount(0);
  await expect(press(board, '+ Card')).toBeFocused();
});

test('a project without stages still opens today New card dialog', async ({ app, core }) => {
  project(core);
  const board = await pick(app, core);
  await expect(board.locator('.road')).toContainText('No stages yet');
  await press(board, '+ Card').click();
  await expect(app.getByRole('dialog', { name: 'New card' })).toBeVisible();
});

async function intercept(app: Page, handle: (req: Record<string, unknown>) => Record<string, unknown> | undefined) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg !== 'string') return server.send(msg);
      const frame = JSON.parse(msg);
      const ok = frame.request && handle(frame.request);
      if (ok) return void ws.send(JSON.stringify({ id: frame.id, response: { Ok: ok } }));
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });
}

test('roadmap Conversation shows project room messages with count and strips control characters', async ({ app, core }) => {
  garden(core);
  const now = Date.now();
  await intercept(app, (req) => {
    if (req.op !== 'room_read') return;
    return {
      messages: [
        { id: 'm1', kind: 'message', from: 'lead', to: 'coder', thread: 't1', body: 'Check \x1b[31mthe resume\u202e once more.', created_by: 'agent', ts: now - 26 * 60_000 },
        { id: 'm2', kind: 'message', from: 'coder', to: 'person', thread: 't1', body: 'Review is done.', created_by: 'agent', ts: now - 2 * 60_000 },
      ],
      log: 1,
      pins: [],
      names: { lead: 'Lead', coder: 'Coder' },
      delivery: {},
    };
  });
  const board = await pick(app, core);
  const btn = board.getByRole('button', { name: /^Conversation\b/ });
  await expect(btn).toHaveText('Conversation 1');
  await btn.click();
  const panel = board.getByRole('region', { name: 'Conversation' });
  await expect(panel).toContainText(/Lead.*→ Coder.*Check the resume once more\..*Coder.*→ You.*Review is done\./s);
  await app.keyboard.press('Escape');
  await expect(panel).toHaveCount(0);
  await expect(btn).toHaveText('Conversation');
  await expect(btn).toBeFocused();
});

test('roadmap Activity lists this window road edits and only this project Digest lines', async ({ app, core }) => {
  garden(core);
  const dir = core.project('orchard');
  const now = Date.now();
  await intercept(app, (req) => {
    if (req.op !== 'task' || req.operation !== 'daily') return;
    return {
      digest: {
        since: 0,
        modes: {},
        shows: 'off',
        counts: { merged: 1, reviews: 0, passed: 0, schedules: 0, wrong: 0 },
        lines: [
          { at: now - 5 * 60_000, group: 'merged', text: 'Three small repairs landed', place: dir },
          { at: now - 4 * 60_000, group: 'merged', text: 'Other project line', place: '/other/project' },
        ],
        cards: 0,
      },
    };
  });
  const board = await pick(app, core);
  await press(board, '+ Card').click();
  const input = board.getByRole('textbox', { name: 'New card' });
  await input.fill('Pick apricots');
  await input.press('Enter');
  await press(board, 'Put it there').click();
  await expect(detail(board).locator('h2')).toContainText('Pick apricots');
  await board.getByRole('button', { name: /^Activity\b/ }).click();
  const panel = board.getByRole('region', { name: 'Activity' });
  await expect(panel).toContainText(/You: Pick apricots is on the plan, in Harvest\..*Three small repairs landed/s);
  await expect(panel).not.toContainText('Other project line');
  await expect(panel).toContainText('until this window closes');
});

test('a failed scheduled run appears in Needs you on a roadmap Board without Open the log when it has no session', async ({ app, core }) => {
  garden(core);
  const dir = core.project('orchard');
  const now = Date.now();
  await intercept(app, (req) => {
    if (req.op === 'schedule_list') {
      return {
        schedules: [{
          id: 's1',
          run: { kind: 'claude', project: dir, label: 'Nightly check' },
          at: '03:00',
          daily: true,
          next_ms: now + 3_600_000,
          last: { at: now - 60_000, result: 'failed', reason: 'no network' },
        }],
      };
    }
    if (req.op === 'task' && req.operation === 'digest') return { failed_runs: [{ schedule: 's1' }] };
  });
  const board = await pick(app, core);
  const runCard = board.locator('.wcol[data-bucket="attention"] .wcard[data-source="run"]').filter({ hasText: 'Nightly check' });
  await expect(runCard).toContainText('no network');
  await runCard.click();
  await expect(press(detail(board), 'Run again')).toBeVisible();
  await expect(detail(board).getByRole('button', { name: /Open the log/ })).toHaveCount(0);
});

test('deferred cards all show pause icon and muted title; Safety omits done; expanded road mutes other stops with Show less in goal; single-stage replaces circle with number', async ({ app, core }) => {
  plan(core, [
    { name: 'Harvest', cards: [
      { id: 't1@2', title: 'Mend the fence' },
      { id: 'i1', title: 'Pick pears' },
      { id: 'i2', title: 'Pick cherries', not_now: 'Wait for sun' },
      { id: 't2@3', title: 'Paint the barn', not_now: 'After harvest' },
    ] },
    { name: 'Market', cards: [{ id: 'i3', title: 'Rent a stall' }] },
    { name: 'Safety', kind: 'safety', cards: [
      { id: 'i4', title: 'Check ladder' },
      { id: 'i5', title: 'Check gloves' },
    ] },
  ]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Paint the barn', created: 3 },
  ]);
  const board = await pick(app, core);
  const card = (title: string) => board.locator('.road-card').filter({ has: app.locator('.road-open, .wtt', { hasText: title }) });

  // Safety shows "Safety 0 of 2" (without "done").
  await expect(board.locator('.road-safety')).toHaveText('Safety 0 of 2');

  // Every deferred card (1st idea and 2nd live task) has pause icon, muted regular title, and tint.
  await board.getByRole('button', { name: /^Not now 2/ }).click();
  for (const title of ['Pick cherries', 'Paint the barn']) {
    const c = card(title);
    await expect(c).toHaveAttribute('data-deferred', 'true');
    await expect(c.locator('[data-col-icon="deferred"]')).toHaveCount(1);
    await expect(c.locator('[data-col-icon="todo"]')).toHaveCount(0);
    const weight = await c.locator('.road-open, .wtt').evaluate((el) => getComputedStyle(el).fontWeight);
    expect(weight).toBe('400');
  }
  const bg1 = await card('Pick cherries').evaluate((el) => getComputedStyle(el).backgroundColor);
  const bg2 = await card('Paint the barn').evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(bg2).toBe(bg1);

  // Expanded road moves "Show less" into .road-goal and mutes unselected stop titles when a stage is selected.
  await press(board, 'See all').click();
  await expect(board.locator('.road-path .road-expand')).toHaveCount(0);
  await expect(board.locator('.road-goal .road-expand')).toHaveText('Show less');
  await stopOf(board, 'Harvest').click();
  const selStyle = await stopOf(board, 'Harvest').locator('.road-label').evaluate((el) => {
    const s = getComputedStyle(el);
    return { weight: s.fontWeight, color: s.color };
  });
  const dimStyle = await stopOf(board, 'Market').locator('.road-label').evaluate((el) => {
    const s = getComputedStyle(el);
    return { weight: s.fontWeight, color: s.color };
  });
  expect(Number(selStyle.weight)).toBeGreaterThan(Number(dimStyle.weight));
  expect(dimStyle.color).not.toBe(selStyle.color);

  // Single-stage To do cards (live task and idea) replace the circle icon with numbered circles and drop .road-meta.
  for (const [title, num] of [['Mend the fence', '1'], ['Pick pears', '2']] as const) {
    const c = card(title);
    await expect(c.locator('.road-meta')).toHaveCount(0);
    await expect(c.locator('[data-col-icon="todo"]')).toHaveCount(0);
    await expect(c.locator('.road-num')).toHaveText(num);
  }
});

test('a non-failed Needs you card on the plan can go to Not now and come back, while a failed one hides Not now', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 't1@2', title: 'Answer design' },
    { id: 't2@3', title: 'Broken checks' },
  ] }]);
  const road = (...args: string[]) => core.cli('task', 'road', '--project', core.project('orchard'), '--json', ...args);
  const why = () => road('show').stages[0].cards[0].card.not_now;
  tasks(core, [
    { id: 't1', title: 'Answer design', created: 2 },
    { id: 't2', title: 'Broken checks', created: 3 },
  ]);
  await overlay(app, {
    board: (b) => ({
      ...b,
      cards: (b.cards as { id: string; task?: string }[]).map((c) => {
        if (c.id === 't1' || c.task === 't1') return { ...c, source: 'item', id: 't1', is_code_item: true, item_status: 'needs_you' };
        if (c.id === 't2' || c.task === 't2') return { ...c, source: 'item', id: 't2', is_code_item: true, item_status: 'needs_you', receipt: { sha: 'abc1234', command: 'test', result: '2 failed' } };
        return c;
      }),
    }),
  });
  const board = await pick(app, core);
  const attn = board.locator('.wcol[data-bucket="attention"]');
  await expect(attn).toContainText('Answer design');
  await expect(attn).toContainText('Broken checks');

  // Failed Needs you card hides Not now.
  await attn.locator('.wcard').filter({ hasText: 'Broken checks' }).click();
  await expect(press(detail(board), 'Not now')).toHaveCount(0);

  // Non-failed Needs you card offers Not now, defers into Not now, and Take it back returns it to Needs you.
  await attn.locator('.wcard').filter({ hasText: 'Answer design' }).click();
  await press(detail(board), 'Not now').click();
  await press(detail(board), 'With a new case').click();
  await expect.poll(why).toBe('With a new case');
  await expect(attn).not.toContainText('Answer design');
  await expect(board.getByRole('button', { name: /^Not now 1/ })).toBeVisible();
  await board.getByRole('button', { name: /^Not now 1/ }).click();
  const deferredCard = board.locator('.wcol[data-bucket="next"] .road-card').filter({ hasText: 'Answer design' });
  await expect(deferredCard).toHaveAttribute('data-deferred', 'true');
  await expect(deferredCard.locator('[data-col-icon="deferred"]')).toHaveCount(1);
  await press(detail(board), 'Take it back').click();
  await expect.poll(why).toBeUndefined();
  await expect(attn).toContainText('Answer design');
});

test('goal-line hint switches with Relations, Relations button has branch icon, and off state shows after and waiter counts', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 'i1', title: 'Prep soil' },
    { id: 'i2', title: 'Plant trees', needs: ['i1'] },
    { id: 'i3', title: 'Water trees', needs: ['i1', 'i2'] },
  ] }]);
  const board = await pick(app, core);
  const card = (title: string) => board.locator('.road-card').filter({ has: app.locator('.road-open, .wtt', { hasText: title }) });
  const relBtn = press(board, 'Relations');

  await expect(board.locator('.road-purpose')).toHaveText('Above a title: needed first. Below: waits for it.');
  await expect(relBtn.locator('svg.road-rel-ic')).toHaveCount(1);

  await relBtn.click();
  await expect(board.locator('.road-purpose')).toHaveText('Press a stop to see only its cards');
  await expect(card('Prep soil').locator('.road-waiters')).toHaveText('2 cards wait for it');
  await expect(card('Prep soil').locator('.road-waiters svg.road-rel-ic')).toHaveCount(1);
  await expect(card('Plant trees').locator('.road-after')).toHaveText('after Prep soil');
  await expect(card('Plant trees').locator('.road-waiters')).toHaveText('1 card waits for it');
  await expect(card('Water trees').locator('.road-after')).toHaveText('after Prep soil and Plant trees');
});

test('Working cards show PR status from existing window data without a per-card pr_chip request', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 't1@2', title: 'Ship parser' },
    { id: 't2@3', title: 'Fix checks' },
  ] }]);
  tasks(core, [
    { id: 't1', title: 'Ship parser', created: 2 },
    { id: 't2', title: 'Fix checks', created: 3 },
  ]);
  const prAsked: string[] = [];
  await overlay(app, {
    board: (b) => ({
      ...b,
      cards: [
        ...(b.cards as { id: string; task?: string }[]).map((c) => {
          if (c.id === 't1' || c.task === 't1') {
            return { ...c, source: 'item', id: 't1', is_code_item: true, item_status: 'working', links: [{ kind: 'pr', repo: 'o/r', number: 901, seen: 'open', seen_at: 1, now: { state: 'open', checks: 'pending', head: 'abc' } }] };
          }
          if (c.id === 't2' || c.task === 't2') {
            return { ...c, source: 'item', id: 't2', is_code_item: true, item_status: 'working', links: [{ kind: 'pr', repo: 'o/r', number: 903, seen: 'open', seen_at: 1, now: { state: 'open', checks: 'fail', head: 'def' } }] };
          }
          return c;
        }),
        { id: 'm1', source: 'manual', title: 'Draft manual', note: '', session_id: null, project: core.project('orchard'), column: 'working', state: null, stale: false, updated_at: Date.now(), ref: 'https://github.com/o/r/pull/902' },
      ],
    }),
    ops: {
      pr_chip: (r) => {
        prAsked.push(String(r.id));
        return { type: 'pr_chip', chip: { url: 'https://github.com/o/r/pull/905', state: 'checks_pass', at: null } };
      },
    },
  });
  const board = await pick(app, core);
  const working = board.locator('.wcol[data-bucket="working"]');
  await expect(working.locator('.wcard').filter({ hasText: 'Ship parser' }).locator('.wpr')).toHaveText('#901 Checks running');
  const failPr = working.locator('.wcard').filter({ hasText: 'Fix checks' }).locator('.wpr');
  await expect(failPr).toHaveText('#903 Checks fail');
  const okColor = await working.locator('.wcard').filter({ hasText: 'Ship parser' }).locator('.wpr').evaluate((el) => getComputedStyle(el).color);
  const badColor = await failPr.evaluate((el) => getComputedStyle(el).color);
  expect(badColor).not.toBe(okColor);
  await expect(working.locator('.wcard').filter({ hasText: 'Draft manual' }).locator('.wpr')).toHaveText('#902');
  expect(prAsked).toEqual([]);

  // Once the detail reads pr_chip for a working session, its card reflects the cached chip with no extra request.
  await working.locator('.wcard').filter({ hasText: 'Loose work' }).click();
  await expect(working.locator('.wcard').filter({ hasText: 'Loose work' }).locator('.wpr')).toHaveText('#905 Checks pass');
  expect(prAsked).toHaveLength(1);
});

test('at 700 px wide the open card overlays the columns without squeezing them', async ({ app, core }) => {
  await app.setViewportSize({ width: 700, height: 700 });
  plan(core, [{ name: 'Harvest', cards: [
    { id: 'i1', title: 'Pick pears' },
    { id: 't1@2', title: 'Mend the fence' },
  ] }]);
  tasks(core, [{ id: 't1', title: 'Mend the fence', created: 2 }]);
  const board = await pick(app, core);
  const cols = board.locator('.wcols');
  const split = board.locator('.bsplit');
  const before = (await cols.boundingBox())!;

  for (const open of [
    () => press(board, 'Pick pears').click(),
    () => board.locator('.wcard').filter({ hasText: 'Mend the fence' }).click(),
  ]) {
    await open();
    const panel = detail(board);
    await expect(panel).toBeVisible();
    const pos = await panel.evaluate((el) => getComputedStyle(el).position);
    expect(pos).toBe('absolute');
    const after = (await cols.boundingBox())!;
    expect(Math.abs(after.width - before.width)).toBeLessThanOrEqual(1);
    const panelBox = (await panel.boundingBox())!;
    const splitBox = (await split.boundingBox())!;
    expect(Math.abs(panelBox.y - splitBox.y)).toBeLessThanOrEqual(1);
    await press(panel, 'Close').click();
  }
});

test('See all and Show less keep keyboard focus, Escape clears focused relation lines, and adding a part pushes no Undo', async ({ app, core }) => {
  plan(core, [
    { name: 'Harvest', cards: [{ id: 't1@2', title: 'Harvest fruit' }, { id: 'i1', title: 'Pick pears', needs: ['t1@2'] }] },
    { name: 'Market', cards: [{ id: 'i2', title: 'Rent a stall' }] },
  ]);
  tasks(core, [{ id: 't1', title: 'Harvest fruit', created: 2 }]);
  const board = await pick(app, core);

  await press(board, 'See all').focus();
  await app.keyboard.press('Enter');
  await expect(press(board, 'Show less')).toBeFocused();
  await app.keyboard.press('Space');
  await expect(press(board, 'See all')).toBeFocused();

  await press(board, 'Pick pears').focus();
  await expect(board.locator('.road-lines path')).toHaveCount(1);
  await app.keyboard.press('Escape');
  await expect(board.locator('.road-lines')).toHaveCount(0);
  await expect(board).toBeVisible();

  await press(board, 'Rent a stall').focus();
  await press(board, 'Pick pears').hover();
  await expect(board.locator('.road-lines path')).toHaveCount(1);
  await app.keyboard.press('Escape');
  await expect(board.locator('.road-lines')).toHaveCount(0);
  await expect(board).toBeVisible();
  await app.mouse.move(2, 2);

  await press(board, '+ Card').click();
  await expect(board.locator('.road-add')).toContainText('orchard');
  const input = board.getByRole('textbox', { name: 'New card' });
  await input.fill('Wash baskets');
  await input.press('Enter');
  await expect(board.locator('.road-prop')).toContainText(/Project.*orchard/);
  await press(board, 'Add it there as a part').click();
  await expect(board.locator('.wcard').filter({ hasText: 'Wash baskets' })).toBeVisible();
  await expect(undoLine(app).getByRole('button', { name: /Undo/ })).toHaveCount(0);
});

test('a narrow Board overrides a saved wide detail width and fits below 240 px without overflow', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.setItem('nunchiro.board.watch.detailWidth', '240'));
  plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Mend the fence' }] }]);
  tasks(core, [{ id: 't1', title: 'Mend the fence', created: 2 }]);
  const board = await pick(app, core);
  await app.setViewportSize({ width: 700, height: 700 });
  await board.locator('.wcard').filter({ hasText: 'Mend the fence' }).click();
  const panel = detail(board);
  await expect(panel).toBeVisible();
  const at700 = (await panel.boundingBox())!;
  expect(at700.width).toBeGreaterThan(260);
  await board.evaluate((el) => { el.style.maxWidth = '200px'; });
  await expect.poll(async () => (await panel.boundingBox())!.width).toBeLessThanOrEqual(201);
});

test('a ready task shows its state word on the card, and the open card can hold it and make it ready again', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Mend the fence' }] }]);
  tasks(core, [{ id: 't1', title: 'Mend the fence', created: 2 }]);
  core.cli('task', 'release', 't1', '--project', core.project('orchard'), '--json');
  const readyOf = () =>
    JSON.parse(fs.readFileSync(path.join(core.home, 'ledger.json'), 'utf8')).tasks.find((t: { id: string }) => t.id === 't1')?.ready ?? null;
  const board = await pick(app, core);
  const card = board.locator('.wcard').filter({ hasText: 'Mend the fence' });
  await expect(card.locator('[data-ready]')).toHaveText('Ready');
  await card.click();
  await expect(press(detail(board), 'Hold')).toHaveAttribute('aria-pressed', 'true');
  await expect(press(detail(board), 'Make ready')).toHaveCount(0);
  await press(detail(board), 'Hold').click();
  await expect(press(detail(board), 'Make ready')).toHaveAttribute('aria-pressed', 'false');
  await expect(card.locator('[data-ready]')).toHaveCount(0);
  expect(readyOf()).toBeNull();
  await press(detail(board), 'Make ready').press('Enter');
  await expect(press(detail(board), 'Hold')).toHaveAttribute('aria-pressed', 'true');
  await expect(card.locator('[data-ready]')).toHaveText('Ready');
  expect(readyOf()?.role).toBe('Builder');
});

test('cards without builder work show no ready word and no Ready or Hold control', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 'i1', title: 'Pick pears' },
    { id: 't1@2', title: 'Mend the fence', not_now: 'Rain' },
    { id: 't2@3', title: 'Paint the shed' },
    { id: 't3@4', title: 'Prune trees' },
  ] }]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Paint the shed', created: 3, closed: { at: Date.now(), how: 'done', open_work: false } },
    { id: 't3', title: 'Prune trees', created: 4 },
  ]);
  core.cli('task', 'take', 't3', '--json');
  const board = await pick(app, core);
  const noControl = async () => {
    await expect(press(detail(board), 'Make ready')).toHaveCount(0);
    await expect(press(detail(board), 'Hold')).toHaveCount(0);
  };
  await expect(board.locator('[data-ready]')).toHaveCount(0);
  await press(board, 'Pick pears').click();
  await noControl();
  await press(detail(board), 'Close').click();
  await board.locator('.wcard').filter({ hasText: 'Loose work' }).click();
  await noControl();
  await press(detail(board), 'Close').click();
  await board.locator('.wcard').filter({ hasText: 'Paint the shed' }).click();
  await noControl();
  await press(detail(board), 'Close').click();
  await board.locator('.wcard').filter({ hasText: 'Prune trees' }).click();
  await noControl();
  await press(detail(board), 'Close').click();
  await expect(detail(board)).toHaveCount(0);
  await board.getByRole('button', { name: /^Not now 1/ }).click();
  await board.locator('.wcard').filter({ hasText: 'Mend the fence' }).click();
  await expect(detail(board).locator('h2')).toContainText('Mend the fence');
  await noControl();
});

test('a "Not now" task shows neither Ready nor Make ready in Columns view', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 't1@2', title: 'Mend the fence', not_now: 'Rain' },
    { id: 't2@3', title: 'Paint the shed', not_now: 'Wind' },
  ] }]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Paint the shed', created: 3, ready: { at: 1, by: 'owner', role: 'Builder' } },
  ]);
  const board = await pick(app, core);
  await board.getByRole('button', { name: 'View options' }).click();
  await board.getByRole('menuitemradio', { name: 'View: columns' }).click();
  const c1 = board.locator('.bcard').filter({ hasText: 'Mend the fence' });
  const c2 = board.locator('.bcard').filter({ hasText: 'Paint the shed' });
  await expect(c1).toBeVisible();
  await expect(c2).toBeVisible();
  await expect(board.locator('[data-ready]')).toHaveCount(0);
  await c1.click();
  await expect(press(detail(board), 'Make ready')).toHaveCount(0);
  await expect(press(detail(board), 'Hold')).toHaveCount(0);
  await press(detail(board), 'Close').click();
  await c2.click();
  await expect(press(detail(board), 'Make ready')).toHaveCount(0);
  await expect(press(detail(board), 'Hold')).toHaveAttribute('aria-pressed', 'true');
});

test('an older core hides the ready word and the Ready or Hold control', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Mend the fence' }] }]);
  tasks(core, [{ id: 't1', title: 'Mend the fence', created: 2 }]);
  core.cli('task', 'release', 't1', '--project', core.project('orchard'), '--json');
  await overlay(app, {
    board: (b) => ({
      ...b,
      cards: (b.cards as Record<string, unknown>[]).map((c) => {
        const { ready: _r, ready_now: _rn, not_now: _n, can_ready: _c, ...rest } = c;
        return rest;
      }),
    }),
  });
  const board = await pick(app, core);
  const card = board.locator('.wcard').filter({ hasText: 'Mend the fence' });
  await expect(card).toBeVisible();
  await expect(board.locator('[data-ready]')).toHaveCount(0);
  await card.click();
  await expect(press(detail(board), 'Make ready')).toHaveCount(0);
  await expect(press(detail(board), 'Hold')).toHaveCount(0);
});

test('a blocked task can be made ready ahead of time, shows its wait and starts-after text, and shows Ready when its blocker closes', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 't1@2', title: 'Mend the fence' },
    { id: 't2@3', title: 'Paint the shed' },
    { id: 't3@4', title: 'Prune trees' },
  ] }]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Paint the shed', created: 3, after: ['t1'], worktrees: [path.join(core.project('orchard'), 'wt-paint')] },
    { id: 't3', title: 'Prune trees', created: 4, after: ['t1'] },
  ]);
  const board = await pick(app, core);
  for (const title of ['Paint the shed', 'Prune trees']) {
    const card = board.locator('.wcard').filter({ hasText: title });
    await card.click();
    await press(detail(board), 'Make ready').click();
    await expect(press(detail(board), 'Hold')).toHaveAttribute('aria-pressed', 'true');
    await expect(detail(board)).toContainText('Starts after “Mend the fence” finishes.');
    await expect(card.locator('[data-ready]')).toHaveCount(0);
    await press(detail(board), 'Close').click();
  }
  await board.getByRole('button', { name: 'View options' }).click();
  await board.getByRole('menuitemradio', { name: 'View: columns' }).click();
  await app.keyboard.press('Escape');
  const c2 = board.locator('.bcard').filter({ hasText: 'Paint the shed' });
  const c3 = board.locator('.bcard').filter({ hasText: 'Prune trees' });
  await expect(c2.locator('[data-chip="waiting"]')).toContainText('after t1');
  await expect(c3.locator('[data-chip="waiting"]')).toContainText('after t1');
  await expect(board.locator('[data-ready]')).toHaveCount(0);
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await app.mouse.move(2, 2);
  await expect(board).toHaveAttribute('data-held', 'false');
  core.cli('task', 'done', 't1', '--project', core.project('orchard'), '--json');
  await expect(c2.locator('[data-ready]')).toHaveText('Ready', { timeout: 5000 });
  await expect(c3.locator('[data-ready]')).toHaveText('Ready', { timeout: 5000 });
  await expect(c2.locator('[data-chip="waiting"]')).toHaveCount(0);
  await expect(c3.locator('[data-chip="waiting"]')).toHaveCount(0);
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemradio', { name: 'View: watch' }).click();
  await expect(board.locator('.wcard').filter({ hasText: 'Paint the shed' }).locator('[data-ready]')).toHaveText('Ready');
  await expect(board.locator('.wcard').filter({ hasText: 'Prune trees' }).locator('[data-ready]')).toHaveText('Ready');
});

test('List view shows Ready, a held Board counts a newly ready task, and a damaged road hides Ready', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [
    { id: 't1@2', title: 'Mend the fence' },
    { id: 't2@3', title: 'Paint the shed' },
  ] }]);
  tasks(core, [
    { id: 't1', title: 'Mend the fence', created: 2 },
    { id: 't2', title: 'Paint the shed', created: 3, after: ['t1'] },
  ]);
  core.cli('task', 'release', 't2', '--project', core.project('orchard'), '--json');
  const board = await pick(app, core);
  const w2 = board.locator('.wcard').filter({ hasText: 'Paint the shed' });
  await expect(w2).toBeVisible();
  await expect(board.locator('[data-ready]')).toHaveCount(0);
  await board.locator('.bproj').focus();
  await expect(board).toHaveAttribute('data-held', 'true');
  core.cli('task', 'done', 't1', '--project', core.project('orchard'), '--json');
  await expect(board.locator('.bnew')).toHaveText('new 2', { timeout: 5000 });
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await app.mouse.move(2, 2);
  await expect(board).toHaveAttribute('data-held', 'false');
  await expect(w2.locator('[data-ready]')).toHaveText('Ready');
  await board.getByRole('button', { name: 'View options' }).click();
  await board.getByRole('menuitemradio', { name: 'View: columns' }).click();
  await board.getByRole('button', { name: 'Edit board widget' }).click();
  await press(board, 'one-line list').click();
  await press(board, 'Done').click();
  await expect(board.locator('.bli').filter({ hasText: 'Paint the shed' }).locator('[data-ready]')).toHaveText('Ready');
  fs.writeFileSync(file(core) + '.v1.x.aside', '{}');
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await app.mouse.move(2, 2);
  await expect(board).toHaveAttribute('data-held', 'false');
  await expect(board.locator('[data-ready]')).toHaveCount(0, { timeout: 5000 });
});
