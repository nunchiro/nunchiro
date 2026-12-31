// Roadmaps in All projects and switching between projects.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import type { CoreClient } from '../src/api';
import { onPlanUpdated, recoverPlan, withWriteLock, writePlan, writing } from '../src/board/road';
import { expect, test, type Core } from './fixtures';
import { busyShell, openBoard, overlay } from './fixtures/board/coord';

const PNG_1X1 = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');

function setupProject(core: Core, name: string, stages: unknown[]) {
  const dir = core.project(name);
  const shell = busyShell(core, dir, `${name} work`);
  const roadDir = path.join(core.home, 'roads');
  const before = new Set(fs.existsSync(roadDir) ? fs.readdirSync(roadDir) : []);
  const road = (...args: string[]) => core.cli('task', 'road', '--project', dir, '--json', ...args);
  road('stage', 'add', 'Init');
  const created = fs.readdirSync(roadDir).find((f) => f.endsWith('.json') && !f.endsWith('.previous.json') && !before.has(f))!;
  fs.writeFileSync(path.join(roadDir, created), JSON.stringify({ v: 1, stages }));
  return { dir, shell, road };
}

function writeTasks(core: Core, list: object[]) {
  fs.writeFileSync(path.join(core.home, 'ledger.json'), JSON.stringify({ version: 1, next: 20, tasks: list.map((t) => ({ updated: Date.now(), ...t })) }));
}

async function openAll(app: Page, core: Core) {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const board = await openBoard(app, core);
  await expect(board.locator('.bproj')).toContainText('All projects');
  await app.mouse.move(2, 2);
  return board;
}

async function openSingle(app: Page, core: Core, name: string) {
  const board = await openAll(app, core);
  await board.locator('.bproj').click();
  await board.getByRole('option', { name }).click();
  await app.mouse.move(2, 2);
  return board;
}

const detail = (board: Locator) => board.getByRole('complementary', { name: 'Card detail' });
const undo = (app: Page) => app.locator('footer.status .undoline').getByRole('button', { name: /Undo/ }).click();
const laneCols = (board: Locator, dir: string, bucket?: string) =>
  board.locator(`.wcol[data-lane="p:${dir}"]${bucket ? `[data-bucket="${bucket}"]` : ''}`);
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

test('All projects open card shows Conversation, Parts, Decided, Write a decision, mockup preview and icon for each card own project, and none for a remote Mac', async ({ app, core }) => {
  const orchard = setupProject(core, 'orchard', [{
    name: 'Harvest',
    cards: [{ id: 't1@2', title: 'Harvest fruit' }, { id: 't2@3', title: 'Pick apples' }, { id: 'i1', title: 'Press juice' }],
  }]);
  const meadow = setupProject(core, 'meadow', [{
    name: 'Spring',
    cards: [{ id: 'i1', title: 'Cut hay' }], // same idea id as orchard
  }]);
  fs.writeFileSync(path.join(orchard.dir, 'mockup.png'), PNG_1X1);
  writeTasks(core, [
    {
      id: 't1',
      title: 'Harvest fruit',
      place: orchard.dir,
      created: 2,
      links: [{ kind: 'file', path: 'mockup.png' }],
      seats: [{ session: orchard.shell.id, name: 'orchard work', role: 'builder', writes: true, at: Date.now() }],
    },
    { id: 't2', title: 'Pick apples', place: orchard.dir, created: 3, parent: 't1' },
  ]);
  const asked: string[] = [];
  await overlay(app, {
    board: (b) => ({
      ...b,
      cards: [
        ...(b.cards as object[]),
        { ...(b.cards as object[])[0], id: 'far-1', source: 'manual', title: 'Far barn work', project: '/srv/far/barn', session_id: null, attachments: [] },
      ],
    }),
    forward: { task: (r) => (r.operation === 'road' && asked.push(r.project as string), r) },
  });
  const board = await openAll(app, core);
  const harvestCard = laneCols(board, orchard.dir).locator('.wcard').filter({ hasText: 'Harvest fruit' }).first();
  await expect(harvestCard.getByLabel('Has a mockup')).toBeVisible();
  await harvestCard.click();

  const d = detail(board);
  await expect(d.getByRole('tab', { name: 'Conversation' })).toBeVisible();
  await expect(d.getByRole('region', { name: 'Parts' })).toContainText('Pick apples');
  await expect(d.getByRole('button', { name: /Mockup.*enlarge/i })).toBeVisible();
  const decided = d.getByRole('region', { name: 'Decided' });
  await decided.getByRole('button', { name: 'Write a decision' }).click();
  await decided.getByRole('textbox', { name: 'Write a decision' }).fill('Use oak crates');
  await decided.getByRole('button', { name: 'Keep' }).click();
  await expect(decided).toContainText('Use oak crates');

  // Opening meadow's i1 converts meadow's idea only; orchard's i1 stays untouched.
  await laneCols(board, meadow.dir).getByRole('button', { name: 'Cut hay', exact: true }).click();
  await expect(d.locator('h2')).toContainText('Cut hay');
  await d.getByRole('region', { name: 'Decided' }).getByRole('button', { name: 'Write a decision' }).click();
  await d.getByRole('region', { name: 'Decided' }).getByRole('textbox', { name: 'Write a decision' }).fill('Bale before noon');
  await d.getByRole('region', { name: 'Decided' }).getByRole('button', { name: 'Keep' }).click();
  await expect(d.getByRole('region', { name: 'Decided' })).toContainText('Bale before noon');
  expect(meadow.road('show').stages[0].cards[0].card.id).toMatch(/^t\d+@\d+$/);
  expect(orchard.road('show').stages[0].cards[2].card.id).toBe('i1');

  // Remote Mac card has no roadmap controls and triggers zero road requests.
  await board.locator('.wcard').filter({ hasText: 'Far barn work' }).first().click();
  await expect(d.getByRole('tab', { name: 'Conversation' })).toHaveCount(0);
  await expect(d.getByRole('region', { name: 'Decided' })).toHaveCount(0);
  expect(asked.filter((p) => p.startsWith('/srv/far/'))).toEqual([]);
});

test('All projects top bar shows Conversation, Activity and inline + Card for the active local project with Undo on its own road', async ({ app, core }) => {
  const orchard = setupProject(core, 'orchard', [{ name: 'Harvest', cards: [{ id: 'i1', title: 'Pick pears' }] }]);
  const meadow = setupProject(core, 'meadow', [{ name: 'Spring', cards: [{ id: 'i1', title: 'Sow oats' }] }]);
  expect(core.windowAsk({ op: 'tree_edit', edit: { op: 'pin', project: orchard.dir, pinned: true } }).Ok).toBeTruthy();
  const now = Date.now();
  await intercept(app, (req) => {
    if (req.op === 'room_read') {
      const name = path.basename(String(req.project ?? ''));
      return {
        messages: [{ id: 'm1', kind: 'message', from: 'lead', to: 'coder', thread: 't1', body: `Note for ${name}`, created_by: 'agent', ts: now - 60_000 }],
        log: 1,
        pins: [],
        names: { lead: 'Lead', coder: 'Coder' },
        delivery: {},
      };
    }
    if (req.op === 'task' && req.operation === 'daily') {
      return {
        digest: {
          since: 0,
          modes: {},
          shows: 'off',
          counts: { merged: 2, reviews: 0, passed: 0, schedules: 0, wrong: 0 },
          lines: [
            { at: now - 120_000, group: 'merged', text: 'Orchard daily line', place: orchard.dir },
            { at: now - 120_000, group: 'merged', text: 'Meadow daily line', place: meadow.dir },
          ],
          cards: 0,
        },
      };
    }
  });
  const board = await openAll(app, core);

  // Pinned orchard is active first.
  const convBtn = board.getByRole('button', { name: 'Conversation 1' });
  await expect(convBtn).toBeVisible();
  await convBtn.click();
  await expect(board.getByRole('region', { name: 'Conversation' })).toContainText(/Conversation · orchard.*Note for orchard/s);
  await app.keyboard.press('Escape');

  // Opening a card in meadow switches the active project to meadow.
  await laneCols(board, meadow.dir).getByRole('button', { name: 'Sow oats', exact: true }).click();
  await convBtn.click();
  await expect(board.getByRole('region', { name: 'Conversation' })).toContainText(/Conversation · meadow.*Note for meadow/s);
  await app.keyboard.press('Escape');

  // Inline + Card defaults to meadow, lets the user pick orchard, writes to orchard only, logs in orchard Activity and undoes cleanly.
  await board.getByRole('button', { name: '+ Card', exact: true }).click();
  const input = board.getByRole('textbox', { name: 'New card' });
  await input.fill('First draft');
  await input.press('Enter');
  await input.fill('Build greenhouse');
  const projSelect = board.getByRole('combobox', { name: 'Project' });
  await expect(projSelect).toHaveValue(meadow.dir);
  await projSelect.selectOption(orchard.dir);
  await board.getByRole('button', { name: 'Put it there', exact: true }).click();
  await expect(detail(board).locator('h2')).toContainText('Build greenhouse');
  await expect.poll(() => orchard.road('show').stages[0].cards.map((e: { card: { title: string } }) => e.card.title)).toContain('Build greenhouse');
  expect(meadow.road('show').stages[0].cards.map((e: { card: { title: string } }) => e.card.title)).not.toContain('Build greenhouse');

  await board.getByRole('button', { name: 'Activity', exact: true }).click();
  const act = board.getByRole('region', { name: 'Activity' });
  await expect(act).toContainText(/Activity · orchard.*You: Build greenhouse is on the plan, in Harvest\..*Orchard daily line/s);
  await expect(act).not.toContainText('Meadow daily line');

  await undo(app);
  await expect.poll(() => orchard.road('show').stages[0].cards.map((e: { card: { title: string } }) => e.card.title)).not.toContain('Build greenhouse');
});

test('a hidden deferred card appears while open or related to the open card even with Not now off, in single and All projects', async ({ app, core }) => {
  const orchard = setupProject(core, 'orchard', [{
    name: 'Harvest',
    cards: [
      { id: 'i1', title: 'Pick pears' },
      { id: 'i2', title: 'Pick cherries', not_now: 'Rain', needs: ['i1'] },
      { id: 'i3', title: 'Trim hedge', not_now: 'Wind' },
    ],
  }]);
  const meadow = setupProject(core, 'meadow', [{
    name: 'Spring',
    cards: [
      { id: 'i1', title: 'Sow oats' },
      { id: 'i2', title: 'Cut hay', not_now: 'Frost', needs: ['i1'] },
    ],
  }]);
  const board = await openAll(app, core);
  const cardIn = (scope: Locator, title: string) =>
    scope.locator('.road-card').filter({ has: app.locator('.road-open, .wtt', { hasText: title }) });
  const orchardNext = laneCols(board, orchard.dir, 'next');
  const meadowNext = laneCols(board, meadow.dir, 'next');
  await expect(board.getByRole('button', { name: /^Not now/ })).toHaveText('Not now 3');
  await expect(cardIn(orchardNext, 'Pick cherries')).toHaveCount(0);
  await expect(cardIn(meadowNext, 'Cut hay')).toHaveCount(0);

  // In All projects, opening orchard's Pick pears reveals only orchard's related deferred Pick cherries.
  await orchardNext.getByRole('button', { name: 'Pick pears', exact: true }).click();
  await expect(orchardNext.locator('.road-divider')).toHaveText('Not now');
  await expect(cardIn(orchardNext, 'Pick cherries')).toBeVisible();
  await expect(cardIn(orchardNext, 'Trim hedge')).toHaveCount(0);
  await expect(cardIn(meadowNext, 'Cut hay')).toHaveCount(0);

  // Jumping to Pick cherries from Order keeps it visible in orchard's lane, and Close hides it again.
  await detail(board).getByRole('region', { name: 'Order' }).getByRole('button', { name: /Pick cherries/ }).click();
  await expect(detail(board).locator('h2')).toContainText('Pick cherries');
  await expect(cardIn(orchardNext, 'Pick cherries')).toBeVisible();
  await detail(board).getByRole('button', { name: 'Close' }).click();
  await expect(cardIn(orchardNext, 'Pick cherries')).toHaveCount(0);

  // Single-project view follows the same rule.
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'orchard' }).click();
  const next = board.locator('.wcol[data-bucket="next"]');
  await expect(board.getByRole('button', { name: /^Not now/ })).toHaveText('Not now 2');
  await expect(cardIn(next, 'Pick cherries')).toHaveCount(0);
  await board.getByRole('button', { name: 'Pick pears', exact: true }).click();
  await expect(next.locator('.road-divider')).toHaveText('Not now');
  await expect(cardIn(next, 'Pick cherries')).toBeVisible();
  await expect(cardIn(next, 'Trim hedge')).toHaveCount(0);
  await detail(board).getByRole('button', { name: 'Close' }).click();
  await expect(cardIn(next, 'Pick cherries')).toHaveCount(0);
});

test('All projects skips empty plans on timer ticks and rediscovers them on focus', async ({ app, core }) => {
  const empty = core.project('empty');
  busyShell(core, empty, 'Empty');
  const live = setupProject(core, 'orchard', [{ name: 'Harvest', cards: [] }]);
  await app.clock.install();
  const reads: unknown[] = [];
  await intercept(app, (req) => {
    if (req.operation === 'road') reads.push(req.project);
    return undefined;
  });
  const board = await openAll(app, core);
  await expect(board.locator('.road-lane-stops')).toHaveCount(1);
  expect(reads).toContain(empty);
  live.road('stage', 'rename', 'Harvest', 'Autumn');
  reads.length = 0;
  await app.clock.fastForward(5500);
  await expect(board.locator('.road-lane-stops [data-stage="Autumn"]')).toBeVisible();
  expect(reads).toEqual([live.dir]);
  core.cli('task', 'road', '--project', empty, '--json', 'stage', 'add', 'First');
  await app.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect(board.locator('.road-lane-stops')).toHaveCount(2);
});

test('a narrow toolbar keeps its actions inside the Board when new work arrives', async ({ app, core }) => {
  const name = 'orchard-with-a-long-project-name';
  const orchard = setupProject(core, name, [{ name: 'Harvest', cards: [{ id: 'i1', title: 'Pears' }] }]);
  await app.setViewportSize({ width: 648, height: 780 });
  const board = await openSingle(app, core, name);
  await board.locator('.road-safety, .road-stop').first().hover();
  writeTasks(core, [{ id: 't1', title: 'Harvest fruit', place: orchard.dir, created: 2 }]);
  await expect(board.locator('.bnew')).toHaveText('new 1');
  const toolbar = board.locator('.bhead');
  expect(await toolbar.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
});

test('addPart failure recovers the plan from the end of the write and refreshes the Board while polling is held', async ({ app, core }) => {
  const orchard = setupProject(core, 'orchard', [{
    name: 'Harvest',
    cards: [{ id: 't1@2', title: 'Harvest fruit' }],
  }]);
  writeTasks(core, [{ id: 't1', title: 'Harvest fruit', place: orchard.dir, created: 2 }]);
  let creates = 0;
  await intercept(app, (req) => {
    if (req.operation === 'new') creates++;
    return undefined;
  });
  const board = await openSingle(app, core, 'orchard');

  await board.getByRole('button', { name: '+ Card', exact: true }).click();
  const input = board.getByRole('textbox', { name: 'New card' });
  await input.fill('First draft');
  await input.press('Enter');
  await input.fill('Wash baskets');
  await expect(board).toHaveAttribute('data-held', 'true');

  orchard.road('stage', 'rename', 'Harvest', 'Autumn');
  await board.getByRole('button', { name: 'Add it there as a part', exact: true }).click();
  await expect(board.locator('.road-add [role="alert"]')).toBeVisible();
  await expect(board.locator('.road-stop[data-stage="Autumn"]')).toBeVisible();
  await expect(board.locator('.wcard').filter({ hasText: 'Wash baskets' })).toBeVisible();
  await board.getByRole('button', { name: 'Add it there as a part', exact: true }).click();
  await expect(board.locator('.road-add')).toHaveCount(0);
  expect(creates).toBe(1);
  expect(orchard.road('show').stages[0].cards[1].card.id).toMatch(/^t20@/);
});

test('road write lock requires the holder token for nested writes and refuses concurrent callers', async () => {
  let calls = 0;
  let releaseHold!: () => void;
  const fakeCore = {
    scopeMachine: null,
    request: async (req: { accept?: string[] }) => {
      calls++;
      if (req.accept?.[0] === 'hold') await new Promise<void>((r) => (releaseHold = r));
      return { text: JSON.stringify({ stages: [{ name: req.accept?.[0] ?? 'show', goal: null, kind: null, landed: 0, cards: [] }] }) };
    },
  } as unknown as CoreClient;

  let leakedToken!: Parameters<Parameters<typeof withWriteLock>[0]>[0];
  await withWriteLock(async (token) => {
    leakedToken = token;
    expect(writing()).toBe(true);
    await expect(writePlan(fakeCore, '/p', ['bypass'])).rejects.toThrow(/another write/);
    await expect(writePlan(fakeCore, '/p', ['forged'], Symbol('other'))).rejects.toThrow(/token/);
    expect(calls).toBe(0);
    const plan = await writePlan(fakeCore, '/p', ['nested'], token);
    expect(plan.stages[0].name).toBe('nested');
    expect(calls).toBe(1);
  });

  expect(writing()).toBe(false);
  await expect(writePlan(fakeCore, '/p', ['after'], leakedToken)).rejects.toThrow(/token/);

  const first = writePlan(fakeCore, '/p', ['hold']);
  await expect(writePlan(fakeCore, '/p', ['second'])).rejects.toThrow(/another write/);
  expect(calls).toBe(2);
  releaseHold();
  await first;

  const seen: string[] = [];
  const off = onPlanUpdated((_c, _p, plan) => seen.push(plan.stages[0]?.name ?? ''));
  try {
    recoverPlan(fakeCore, '/p');
    await expect.poll(() => seen).toEqual(['show']);
  } finally {
    off();
  }
});

test('a stage draft closes when switching directly to another cached project', async ({ app, core }) => {
  setupProject(core, 'orchard', [{ name: 'Harvest', cards: [{ id: 'i1', title: 'Pick pears' }] }]);
  const meadow = setupProject(core, 'meadow', [{ name: 'Spring', cards: [{ id: 'i1', title: 'Sow oats' }] }]);
  const board = await openAll(app, core);
  await expect(laneCols(board, meadow.dir, 'next')).toContainText('Sow oats');

  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'orchard' }).click();
  await board.getByRole('button', { name: '+ Stage', exact: true }).click();
  const stageInput = board.getByRole('textbox', { name: 'Name of the stage' });
  await stageInput.fill('Orchard only');

  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'meadow' }).click();
  await expect(board.locator('.road-stop[data-stage="Spring"]')).toBeVisible();
  await expect(stageInput).toHaveCount(0);
  await expect(board.getByRole('button', { name: '+ Stage', exact: true })).toBeVisible();
  expect(meadow.road('show').stages.map((s: { name: string }) => s.name)).toEqual(['Spring']);
});

test('an older core returning no created idea id closes + Card with confirmation, opens no card and prevents duplicates', async ({ app, core }) => {
  const orchard = setupProject(core, 'orchard', [{ name: 'Harvest', cards: [{ id: 'i1', title: 'Pick pears' }] }]);
  const addIds = new Set<number>();
  let addCalls = 0;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg === 'string') {
        const frame = JSON.parse(msg);
        const req = frame.request;
        if (req?.op === 'task' && req?.operation === 'road' && Array.isArray(req.accept) && req.accept[0] === 'idea' && req.accept[1] === 'add') {
          addCalls++;
          addIds.add(frame.id);
        }
      }
      server.send(msg);
    });
    server.onMessage((msg) => {
      if (typeof msg === 'string') {
        const frame = JSON.parse(msg);
        if (addIds.delete(frame.id) && frame.response?.Ok?.text) {
          const plan = JSON.parse(frame.response.Ok.text);
          delete plan.id;
          ws.send(JSON.stringify({ ...frame, response: { Ok: { ...frame.response.Ok, text: JSON.stringify(plan) } } }));
          return;
        }
      }
      ws.send(msg);
    });
  });

  const board = await openSingle(app, core, 'orchard');
  await board.getByRole('button', { name: '+ Card', exact: true }).click();
  const input = board.getByRole('textbox', { name: 'New card' });
  await input.fill('New trellis');
  await input.press('Enter');
  await board.getByRole('button', { name: 'Put it there', exact: true }).click();

  await expect(board.locator('.road-add')).toHaveCount(0);
  await expect(board.locator('.road-notice')).toHaveText('New trellis is on the plan, in Harvest.');
  await expect(detail(board)).toHaveCount(0);
  expect(addCalls).toBe(1);
  expect(orchard.road('show').stages[0].cards.map((e: { card: { title: string } }) => e.card.title)).toEqual(['Pick pears', 'New trellis']);
});

test('switching project while a converted idea decision is in flight notices once and keeps the draft for that card', async ({ app, core }) => {
  const orchard = setupProject(core, 'orchard', [{ name: 'Harvest', cards: [{ id: 'i1', title: 'Press juice' }] }]);
  setupProject(core, 'meadow', [{ name: 'Spring', cards: [{ id: 'i1', title: 'Sow oats' }] }]);
  let failHeldNote: (() => void) | null = null;
  let failOnce = true;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg === 'string') {
        const frame = JSON.parse(msg);
        const req = frame.request;
        if (failOnce && req?.op === 'task' && req?.operation === 'note') {
          failOnce = false;
          failHeldNote = () => ws.send(JSON.stringify({ id: frame.id, response: { Err: 'note refused for test' } }));
          return;
        }
      }
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });

  const board = await openSingle(app, core, 'orchard');
  await board.getByRole('button', { name: 'Press juice', exact: true }).click();
  const decided = detail(board).getByRole('region', { name: 'Decided' });
  await decided.getByRole('button', { name: 'Write a decision' }).click();
  await decided.getByRole('textbox', { name: 'Write a decision' }).fill('Filter through linen');
  await decided.getByRole('button', { name: 'Keep' }).click();
  await expect.poll(() => !!failHeldNote).toBe(true);

  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'meadow' }).click();
  await expect(board.locator('.bproj')).toContainText('meadow');

  failHeldNote!();
  await expect(board.locator('.road-notice')).toHaveText('The decision for Press juice was not saved. Open it to try again.');
  await expect(detail(board)).toHaveCount(0);

  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'orchard' }).click();
  await expect(board.locator('.road-notice')).toHaveCount(0);
  await board.locator('.wcard').filter({ hasText: 'Press juice' }).first().click();
  const reopened = detail(board).getByRole('region', { name: 'Decided' });
  await expect(reopened.getByRole('textbox', { name: 'Write a decision' })).toHaveValue('Filter through linen');
  await expect(reopened.getByRole('alert')).toBeVisible();
  await reopened.getByRole('button', { name: 'Keep' }).click();
  await expect(reopened).toContainText('Filter through linen');
  expect(orchard.road('show').stages[0].cards[0].card.id).toMatch(/^t\d+@\d+$/);
});

test('refused decision survives failed refresh, updates on second refusal, refused picture title hides path, and split notes read in order', async ({ app, core }) => {
  const orchard = setupProject(core, 'orchard', [{
    name: 'Harvest',
    cards: [{ id: 'i1', title: 'Press juice' }, { id: 't2@2', title: 'Linked shot' }],
  }]);
  setupProject(core, 'meadow', [{ name: 'Spring', cards: [{ id: 'i1', title: 'Sow oats' }] }]);
  const now = Date.now();
  writeTasks(core, [{
    id: 't2',
    title: 'Linked shot',
    place: orchard.dir,
    created: 2,
    links: [{ kind: 'file', path: '../outside.png' }],
    notes: [
      { text: 'First piece', by: 'user', name: 'user', role: 'owner', at: now - 1000 },
      { text: 'Second piece', by: 'user', name: 'user', role: 'owner', at: now - 1000 },
      { text: 'Latest note', by: 'user', name: 'user', role: 'owner', at: now },
    ],
  }]);
  let noteErr = 'no task t9';
  let noteFailed = false;
  let failSnap = true;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg === 'string') {
        const frame = JSON.parse(msg);
        if (frame.request?.op === 'task' && frame.request?.operation === 'note') {
          noteFailed = true;
          ws.send(JSON.stringify({ id: frame.id, response: { Err: noteErr } }));
          return;
        }
        if (failSnap && noteFailed && frame.request?.op === 'board_snapshot') {
          failSnap = false;
          ws.send(JSON.stringify({ id: frame.id, response: { Err: 'snapshot lost' } }));
          return;
        }
      }
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });

  const board = await openSingle(app, core, 'orchard');
  await board.locator('.wcard').filter({ hasText: 'Linked shot' }).click();
  await expect(detail(board).locator('.road-im-name')).toHaveText('outside.png');
  await expect(detail(board).locator('.road-im-name')).toHaveAttribute('title', 'outside.png');
  await expect(detail(board).locator('.road-dl-row .road-dec-body span')).toHaveText(['Latest note', 'First piece', 'Second piece']);
  await detail(board).getByRole('button', { name: 'Close' }).click();

  await board.getByRole('button', { name: 'Press juice', exact: true }).click();
  const dec = detail(board).getByRole('region', { name: 'Decided' });
  await dec.getByRole('button', { name: 'Write a decision' }).click();
  await dec.getByRole('textbox', { name: 'Write a decision' }).fill('Use oak');
  await dec.getByRole('button', { name: 'Keep' }).click();
  await expect(board.locator('.road-notice')).toHaveText('The decision for Press juice was not saved. Open it to try again.');

  // Let the regular poll find the converted task before opening its placeholder in the held grid.
  await expect(board.locator('.bnew')).toHaveText('new 1');
  await board.getByRole('button', { name: 'Press juice', exact: true }).first().click();
  const reopened = detail(board).getByRole('region', { name: 'Decided' });
  await expect(reopened.getByRole('textbox', { name: 'Write a decision' })).toHaveValue('Use oak');
  await expect(reopened.getByRole('alert')).toContainText('That item is not there anymore');
  noteErr = 'ledger unavailable';
  await reopened.getByRole('textbox', { name: 'Write a decision' }).fill('Use steel');
  await reopened.getByRole('button', { name: 'Keep' }).click();
  await expect(reopened.getByRole('alert')).toContainText('Something inside Nunchiro is not ready');

  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'meadow' }).click();
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'orchard' }).click();
  await board.locator('.wcard').filter({ hasText: 'Press juice' }).first().click();
  const again = detail(board).getByRole('region', { name: 'Decided' });
  await expect(again.getByRole('textbox', { name: 'Write a decision' })).toHaveValue('Use steel');
  await expect(again.getByRole('alert')).toContainText('Something inside Nunchiro is not ready');
});

for (const colorScheme of ['light', 'dark'] as const) test(`roadmap geometry and interactions in ${colorScheme}`, async ({ app, core }, info) => {
  await app.emulateMedia({ colorScheme });
  const orchard = setupProject(core, 'orchard', [
    { name: 'Harvest', goal: 'Fill the baskets', cards: [
      { id: 't1@2', title: 'Harvest fruit' }, { id: 't2@3', title: 'Pick apples' },
      { id: 'i1', title: 'Pick pears', note: 'Morning\nStart on the north side.' },
    ] },
    { name: 'Market', cards: [{ id: 'i2', title: 'Sell pears', needs: ['i1'] }] },
    { name: 'Safety', kind: 'safety', cards: [{ id: 'i3', title: 'Inspect ladder' }] },
    { name: 'Later', kind: 'later', cards: [{ id: 'i4', title: 'Replace barrow', not_now: 'When the wheel breaks' }] },
  ]);
  setupProject(core, 'meadow', [{ name: 'Spring', cards: [{ id: 'i1', title: 'Sow oats' }] }]);
  writeTasks(core, [
    { id: 't1', title: 'Harvest fruit', place: orchard.dir, created: 2,
      notes: [{ text: 'Use oak crates', by: 'user', name: 'user', role: 'owner', at: Date.now() }],
      seats: [{ session: orchard.shell.id, name: 'orchard work', role: 'builder', writes: true, at: Date.now() }] },
    { id: 't2', title: 'Pick apples', place: orchard.dir, created: 3, parent: 't1' },
  ]);
  const board = await openAll(app, core);
  const shot = async (name: string) => {
    if (process.env.BOARD_SHOTS) await app.screenshot({ path: path.join(process.env.BOARD_SHOTS, `${info.project.name}-${colorScheme}-${name}.png`), animations: 'disabled' });
  };
  const aligned = async () => {
    for (const selector of ['.bprojt', '.bsummary']) {
      const clipped = await board.locator(selector).evaluate((el) => el.scrollWidth - el.clientWidth);
      expect.soft(clipped, selector).toBeLessThanOrEqual(1);
    }
    await expect(board.getByRole('button', { name: 'View options' })).toBeVisible();
    const gaps = await board.locator('.wcols').evaluate((grid) => {
      const heads = [...grid.querySelectorAll<HTMLElement>('.wch')];
      return [...grid.querySelectorAll<HTMLElement>('.wcol:not([data-archive-cell])')].map((col) => {
        const head = heads.find((h) => h.dataset.bucket === col.dataset.bucket)!;
        const { left, right } = head.getBoundingClientRect();
        const box = col.getBoundingClientRect();
        return Math.max(Math.abs(left - box.left), Math.abs(right - box.right));
      });
    });
    expect(gaps.length).toBeGreaterThanOrEqual(4);
    expect(Math.max(...gaps)).toBeLessThanOrEqual(1);
  };
  for (const width of [1440, 700]) {
    await app.setViewportSize({ width, height: width === 700 ? 760 : 900 });
    await expect(board.locator('.road-lane-name')).toHaveCount(2);
    await expect(laneCols(board, orchard.dir).getByRole('button', { name: 'Pick pears', exact: true })).toBeVisible();
    await aligned();
    await shot(`all-${width}`);
    await board.locator('.bproj').click();
    await board.getByRole('option', { name: 'orchard' }).click();
    await app.mouse.move(2, 2);
    await expect(board.locator('.road-safety')).toBeVisible();
    await aligned();
    await shot(`one-${width}`);
    await board.locator('.wcard').filter({ hasText: 'Harvest fruit' }).first().click();
    await expect(detail(board).getByRole('region', { name: 'Parts' })).toContainText('Pick apples');
    await expect(detail(board).getByRole('region', { name: 'Decided' })).toContainText('Use oak crates');
    await shot(`card-${width}`);
    await detail(board).getByRole('button', { name: 'Close' }).click();
    await board.locator('.bproj').click();
    await board.getByRole('option', { name: 'All projects' }).click();
    await app.mouse.move(2, 2);
  }
});
