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
  await expect(board.getByRole('button', { name: /^Not now/ })).toHaveCount(0);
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
  await expect(deferred).toHaveCount(0);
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
  await expect(detail(board)).toBeFocused(); // its card is not drawn among the cards to do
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

  // With relations shown, raw "waits on #t1" is hidden; turning relations off restores it.
  const harvest = card('Harvest fruit');
  await expect(harvest.getByRole('button', { name: 'Needed first: Mend the fence, To do' })).toBeVisible();
  await expect(harvest.locator('.bwo')).toHaveCount(0);
  await press(board, 'Relations').click();
  await expect(board.locator('.road-rel')).toHaveCount(0);
  await expect(harvest.locator('.bwo')).toHaveText('waits on #t1');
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
  await expect(harvest.locator('.bwo')).toHaveText(['waits on #t1', 'waits on #t2']);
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
  // Without a roadmap (All projects), WatchCard stays unchanged from main.
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'All projects' }).click();
  await expect(board.locator('.road')).toHaveCount(0);
  await expect(board.locator('.wcard').filter({ has: app.locator('.wtt', { hasText: 'Mend the fence' }) }).locator('.wt > .bcol-ic')).toHaveCount(0);
});
