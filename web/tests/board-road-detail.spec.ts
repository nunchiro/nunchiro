// Open roadmap card: Parts, Decided, "Write a decision", picture with enlarge, Conversation tab, and idea-to-task conversion.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { expect, test, type Core } from './fixtures';
import { busyShell, openBoard, overlay } from './fixtures/board/coord';

const PNG_1X1 = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');

function project(core: Core, name = 'orchard') {
  const dir = core.project(name);
  const shell = busyShell(core, dir, 'Loose work');
  const road = (...args: string[]) => core.cli('task', 'road', '--project', dir, '--json', ...args);
  return { dir, shell, road };
}

function roadFile(core: Core) {
  const dir = path.join(core.home, 'roads');
  return path.join(dir, fs.readdirSync(dir).find((f) => f.endsWith('.json') && !f.endsWith('.previous.json'))!);
}

function plan(core: Core, stages: unknown[]) {
  const p = project(core);
  p.road('stage', 'add', 'Original');
  fs.writeFileSync(roadFile(core), JSON.stringify({ v: 1, stages }));
  return p;
}

function tasks(core: Core, list: object[], name = 'orchard') {
  const place = core.project(name);
  fs.writeFileSync(path.join(core.home, 'ledger.json'), JSON.stringify({ version: 1, next: 9, tasks: list.map((t) => ({ place, updated: Date.now(), ...t })) }));
}

async function pick(app: Page, core: Core, name = 'orchard') {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const board = await openBoard(app, core);
  await board.locator('.bproj').click();
  await board.getByRole('option', { name }).click();
  await app.mouse.move(2, 2);
  return board;
}

const detail = (board: Locator) => board.getByRole('complementary', { name: 'Card detail' });

test('open roadmap card shows Parts under Goal (including unplaced child) and Decided with Write a decision', async ({ app, core }) => {
  plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Harvest fruit' }, { id: 't2@3', title: 'Pick apples' }, { id: 't4@5', title: 'Store cider' }] }]);
  const now = Date.now();
  tasks(core, [
    { id: 't1', title: 'Harvest fruit', created: 2, lines: { goal: { text: 'Fill the cellar', by: 'user', name: 'user', role: 'owner', at: now } } },
    { id: 't2', title: 'Pick apples', created: 3, parent: 't1' },
    { id: 't3', title: 'Wash crates', created: 4, parent: 't1' }, // unplaced child of t1
    { id: 't4', title: 'Store cider', created: 5, closed: { at: now, how: 'done', open_work: false } },
  ]);
  const board = await pick(app, core);
  await board.locator('.wcard').filter({ hasText: 'Harvest fruit' }).first().click();
  const d = detail(board);
  const parts = d.getByRole('region', { name: 'Parts' });
  await expect(parts).toBeVisible();
  await expect(parts.getByRole('button', { name: /Pick apples/ })).toBeVisible();
  await expect(parts.getByRole('button', { name: /Wash crates/ })).toBeVisible();

  const decided = d.getByRole('region', { name: 'Decided' });
  await expect(decided).toContainText('Nothing yet');
  const writeBtn = decided.getByRole('button', { name: 'Write a decision' });
  await writeBtn.click();
  const input = decided.getByRole('textbox', { name: 'Write a decision' });
  await expect(input).toBeFocused();
  // Escape cancels composer and restores focus without closing the detail panel.
  await input.press('Escape');
  await expect(d).toBeVisible();
  await expect(writeBtn).toBeFocused();

  await writeBtn.click();
  await decided.getByRole('textbox', { name: 'Write a decision' }).fill('Use wooden crates only');
  await decided.getByRole('button', { name: 'Keep' }).click();
  await expect(decided).toContainText('Use wooden crates only');
  await expect(decided).not.toContainText('Nothing yet');

  const bounds = await parts.boundingBox();
  const chip = await parts.getByRole('button', { name: /Pick apples/ }).boundingBox();
  expect(chip!.width).toBeLessThan(bounds!.width);
  expect.soft(chip!.y).toBeGreaterThanOrEqual(bounds!.y);
  expect.soft(chip!.y + chip!.height).toBeLessThanOrEqual(bounds!.y + bounds!.height);
  const date = await decided.locator('time').boundingBox();
  const text = await decided.locator('.road-dec-body').boundingBox();
  expect(text!.x - date!.x - date!.width).toBeGreaterThanOrEqual(4);

  // Unplaced child jumps cleanly when clicked.
  await parts.getByRole('button', { name: /Wash crates/ }).click();
  await expect(d.locator('h2')).toContainText('Wash crates');

  // Closed task hides "Write a decision".
  await board.locator('.wcard').filter({ hasText: 'Store cider' }).first().click();
  await expect(d.getByRole('region', { name: 'Decided' }).getByRole('button', { name: 'Write a decision' })).toHaveCount(0);
});

test('writing a decision on an idea converts it into a task and keeps the card open', async ({ app, core }) => {
  const { road } = plan(core, [{ name: 'Harvest', cards: [
    { id: 'i1', title: 'Press juice', note: 'Cold press first' },
    { id: 'i2', title: 'Bottle juice', needs: ['i1'] },
  ] }]);
  const board = await pick(app, core);
  await board.getByRole('button', { name: 'Press juice', exact: true }).click();
  const d = detail(board);
  await expect(d.getByRole('tablist')).toBeVisible();
  await expect(d.getByRole('tab', { name: 'Conversation' })).toBeVisible();
  const decided = d.getByRole('region', { name: 'Decided' });
  await decided.getByRole('button', { name: 'Write a decision' }).click();
  // A blank decision is refused before converting the idea.
  await decided.getByRole('textbox', { name: 'Write a decision' }).fill('   ');
  await decided.getByRole('button', { name: 'Keep' }).click();
  await expect(decided.getByRole('alert')).toBeVisible();
  expect(road('show').stages[0].cards[0].card.id).toBe('i1');

  await decided.getByRole('textbox', { name: 'Write a decision' }).fill('Filter through linen');
  await decided.getByRole('button', { name: 'Keep' }).click();

  await expect(d.locator('h2')).toContainText('Press juice');
  await expect(d.getByRole('region', { name: 'Decided' })).toContainText('Filter through linen');
  await expect(d).toContainText('Cold press first');
  const after = road('show').stages[0].cards;
  expect(after[0].card.id).toMatch(/^t\d+@\d+$/);
  expect(after[1].card.needs).toEqual([after[0].card.id]);
});

test('open card shows linked session-readable picture with enlarge lightbox and card face icon', async ({ app, core }) => {
  const { dir, shell } = plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Design label' }] }]);
  fs.writeFileSync(path.join(dir, 'label.png'), PNG_1X1);
  tasks(core, [{
    id: 't1',
    title: 'Design label',
    created: 2,
    links: [{ kind: 'file', path: 'label.png' }],
    seats: [{ session: shell.id, name: 'Loose work', role: 'builder', writes: true, at: Date.now() }],
  }]);
  const board = await pick(app, core);
  const card = board.locator('.wcard').filter({ hasText: 'Design label' }).first();
  await expect(card.getByLabel('Has a mockup')).toBeVisible();
  await card.click();

  const d = detail(board);
  const preview = d.getByRole('button', { name: /Mockup.*enlarge|Design label/i });
  await expect(preview).toBeVisible();
  await expect(preview.locator('img')).toBeVisible();
  await preview.click();

  const dialog = app.locator('dialog.iview[open]');
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('img')).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  await expect(d).toBeVisible();
  await expect(preview).toBeFocused();
});

test('Conversation tab lists only messages of an exclusive worker and hides shared workers', async ({ app, core }) => {
  const { dir } = plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Mend fence' }, { id: 't2@3', title: 'Paint gate' }] }]);
  const solo = busyShell(core, dir, 'Builder Solo');
  const shared = busyShell(core, dir, 'Shared Helper');
  const now = Date.now();
  tasks(core, [
    {
      id: 't1',
      title: 'Mend fence',
      created: 2,
      seats: [
        { session: solo.id, name: 'Builder Solo', role: 'builder', writes: true, at: now },
        { session: shared.id, name: 'Shared Helper', role: 'reviewer', writes: false, at: now },
      ],
    },
    {
      id: 't2',
      title: 'Paint gate',
      created: 3,
      seats: [{ session: shared.id, name: 'Shared Helper', role: 'reviewer', writes: false, at: now }],
    },
  ]);
  await overlay(app, {
    ops: {
      room_read: () => ({
        type: 'room',
        log: 1,
        pins: [],
        names: { [solo.id]: 'Builder Solo', [shared.id]: 'Shared Helper', lead: 'Lead' },
        delivery: { m1: now, m2: null, m3: now },
        messages: [
          { id: 'm1', kind: 'message', from: 'lead', to: solo.id, thread: 't', body: 'Replace the north post', created_by: 'agent', ts: now - 2000 },
          { id: 'm2', kind: 'message', from: solo.id, to: 'lead', thread: 't', body: 'Post replaced and checked', created_by: 'agent', ts: now - 1000 },
          { id: 'm3', kind: 'message', from: 'lead', to: shared.id, thread: 't', body: 'Secret shared worker note', created_by: 'agent', ts: now - 500 },
        ],
      }),
    },
  });
  const board = await pick(app, core);
  await board.locator('.wcard').filter({ hasText: 'Mend fence' }).first().click();
  const d = detail(board);
  await d.getByRole('tab', { name: 'Conversation' }).click();
  const panel = d.getByRole('tabpanel', { name: 'Conversation' });
  await expect(panel).toContainText('Replace the north post');
  await expect(panel).toContainText('Post replaced and checked');
  await expect(panel).toContainText(/waiting/i);
  await expect(panel).not.toContainText('Secret shared worker note');

  // Task with only a shared worker shows empty state.
  await board.locator('.wcard').filter({ hasText: 'Paint gate' }).first().click();
  await d.getByRole('tab', { name: 'Conversation' }).click();
  await expect(d.getByRole('tabpanel', { name: 'Conversation' })).toContainText('No messages yet');
});

test('project without a roadmap keeps today three-tab detail without Write a decision', async ({ app, core }) => {
  project(core, 'plain');
  tasks(core, [{ id: 't1', title: 'Ordinary task', created: 2 }], 'plain');
  const board = await pick(app, core, 'plain');
  await board.locator('.wcard').filter({ hasText: 'Ordinary task' }).first().click();
  const d = detail(board);
  await expect(d.getByRole('tab')).toHaveCount(3);
  await expect(d.getByRole('tab', { name: 'Conversation' })).toHaveCount(0);
  await expect(d.getByRole('button', { name: 'Write a decision' })).toHaveCount(0);
});

test('a task picture outside its project shows only its name and never reads through another project session', async ({ app, core }) => {
  const { dir: meadowDir } = project(core, 'meadow');
  const secret = path.join(meadowDir, 'private.png');
  fs.writeFileSync(secret, PNG_1X1);
  plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Design label' }] }]);
  tasks(core, [{
    id: 't1',
    title: 'Design label',
    created: 2,
    links: [{ kind: 'file', path: secret }],
  }]);
  const roots: string[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg === 'string') {
        const req = JSON.parse(msg).request;
        if (req?.op === 'file_read') roots.push(String(req.root));
      }
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });
  const board = await pick(app, core, 'orchard');
  await board.locator('.wcard').filter({ hasText: 'Design label' }).first().click();
  const d = detail(board);
  await expect(d.locator('.road-im-name')).toHaveText('private.png');
  await expect(d.locator('img')).toHaveCount(0);
  expect(roots.length).toBeGreaterThan(0);
  expect(roots.every((r) => r === 'task:t1')).toBe(true);
});

for (const mode of ['stay', 'close during refresh', 'missing task', 'missing task in All projects']) test(`first decision refused on an idea: ${mode}`, async ({ app, core }) => {
  const all = mode === 'missing task in All projects';
  const { road } = plan(core, [{ name: 'Harvest', cards: [{ id: 'i1', title: 'Press juice', note: 'Cold press first' }] }]);
  let failNote = true;
  let release: (() => void) | undefined;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg === 'string') {
        const frame = JSON.parse(msg);
        const req = frame.request;
        if (mode.startsWith('missing task') && req?.operation === 'road' && req.accept.includes('convert')) {
          const text = all ? '{"stages":[{"name":"Autumn","landed":0,"cards":[]}]}' : '{"stages":[]}';
          ws.send(JSON.stringify({ id: frame.id, response: { Ok: { text } } }));
          return;
        }
        if (mode === 'close during refresh' && !failNote && !release && req?.op === 'board_snapshot') {
          release = () => server.send(msg);
          return;
        }
        if (failNote && req?.op === 'task' && req?.operation === 'note') {
          failNote = false;
          ws.send(JSON.stringify({ id: frame.id, response: { Err: 'note refused for test' } }));
          return;
        }
      }
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });
  if (all) await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const board = all ? await openBoard(app, core) : await pick(app, core);
  await board.getByRole('button', { name: 'Press juice', exact: true }).click();
  const d = detail(board);
  const decided = d.getByRole('region', { name: 'Decided' });
  await decided.getByRole('button', { name: 'Write a decision' }).click();
  await decided.getByRole('textbox', { name: 'Write a decision' }).fill('Filter through linen');
  await decided.getByRole('button', { name: 'Keep' }).click();

  if (mode.startsWith('missing task')) {
    if (all) {
      await expect(board.locator('.road-lane-stops [data-stage="Autumn"]')).toBeVisible();
      await expect(board.getByRole('button', { name: 'Press juice', exact: true })).toHaveCount(0);
      await expect(decided.getByRole('button', { name: 'Keep' })).toBeDisabled();
    }
    await expect(decided.getByRole('alert')).toBeVisible();
    await expect(decided.getByRole('textbox')).toHaveValue('Filter through linen');
    expect(failNote).toBe(true);
    return;
  }
  if (mode === 'close during refresh') {
    await expect.poll(() => !!release).toBe(true);
    await d.getByRole('button', { name: 'Close' }).click();
    release!();
    await expect(board.getByText('The decision for Press juice was not saved. Open it to try again.', { exact: true })).toBeVisible();
    await expect(d).toHaveCount(0);
    await board.locator('.wcard').filter({ hasText: 'Press juice' }).click();
  }
  await expect(d).toHaveAttribute('data-detail', /^item::t\d+$/);
  await expect(d.locator('h2')).toContainText('Press juice');
  await expect(decided.getByRole('textbox', { name: 'Write a decision' })).toHaveValue('Filter through linen');
  await expect(decided.getByRole('alert')).toBeVisible();
  expect(road('show').stages[0].cards[0].card.id).toMatch(/^t\d+@\d+$/);

  await decided.getByRole('button', { name: 'Keep' }).click();
  await expect(decided).toContainText('Filter through linen');
  await expect(decided.getByRole('alert')).toHaveCount(0);
});

test('reading a card Conversation tab leaves unrelated project room messages unread', async ({ app, core }) => {
  const { dir } = plan(core, [{ name: 'Harvest', cards: [{ id: 't1@2', title: 'Mend fence' }] }]);
  const solo = busyShell(core, dir, 'Builder Solo');
  const other = busyShell(core, dir, 'Other Worker');
  const now = Date.now();
  tasks(core, [{
    id: 't1',
    title: 'Mend fence',
    created: 2,
    seats: [{ session: solo.id, name: 'Builder Solo', role: 'builder', writes: true, at: now }],
  }]);
  await overlay(app, {
    ops: {
      room_read: () => ({
        type: 'room',
        log: 1,
        pins: [],
        names: { [solo.id]: 'Builder Solo', [other.id]: 'Other Worker', lead: 'Lead' },
        delivery: { m1: now, m2: now },
        messages: [
          { id: 'm1', kind: 'message', from: 'lead', to: solo.id, thread: 't', body: 'Replace the north post', created_by: 'agent', ts: now - 2000 },
          { id: 'm2', kind: 'message', from: other.id, to: 'person', thread: 't2', body: 'Unrelated message for you', created_by: 'agent', ts: now - 1000 },
        ],
      }),
    },
  });
  const board = await pick(app, core);
  await board.locator('.wcard').filter({ hasText: 'Mend fence' }).first().click();
  const d = detail(board);
  await d.getByRole('tab', { name: 'Conversation' }).click();
  const panel = d.getByRole('tabpanel', { name: 'Conversation' });
  await expect(panel).toContainText('Replace the north post');
  await expect(panel).not.toContainText('Unrelated message for you');
  const seen = await app.evaluate((key) => localStorage.getItem(key), `nunchiro.room.seen:${dir}#1`);
  expect(seen).toBeNull();
});

for (const late of ['first refusal', 'refusal', 'success']) test(`late ${late} keeps newer draft after reopening the card`, async ({ app, core }) => {
  const orchard = plan(core, [{
    name: 'Harvest',
    cards: [{ id: 't1@2', title: 'Draft card' }, { id: 't2@3', title: 'Other card' }, { id: 't3@4', title: 'Missing task' }],
  }]);
  tasks(core, [
    { id: 't1', title: 'Draft card', place: orchard.dir, created: 2 },
    { id: 't2', title: 'Other card', place: orchard.dir, created: 3 },
  ]);
  let holdNote = late === 'first refusal';
  let releaseNote: (() => void) | null = null;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (typeof msg === 'string') {
        const frame = JSON.parse(msg);
        if (frame.request?.op === 'task' && frame.request?.operation === 'note') {
          const reply = () => ws.send(JSON.stringify({ id: frame.id, response: { Err: holdNote ? 'ledger unavailable' : 'no task t9' } }));
          if (holdNote) {
            releaseNote = late === 'success' ? () => server.send(msg) : reply;
            return;
          }
          reply();
          return;
        }
      }
      server.send(msg);
    });
    server.onMessage((msg) => ws.send(msg));
  });

  const board = await pick(app, core);
  await board.locator('.wcard').filter({ hasText: 'Draft card' }).click();
  const dec = detail(board).getByRole('region', { name: 'Decided' });
  await dec.getByRole('button', { name: 'Write a decision' }).click();
  await dec.getByRole('textbox', { name: 'Write a decision' }).fill('Use oak');
  await dec.getByRole('button', { name: 'Keep' }).click();
  if (!holdNote) {
    await expect(dec.getByRole('alert')).toContainText('That item is not there anymore');
    holdNote = true;
    await dec.getByRole('button', { name: 'Keep' }).click();
  }
  await expect.poll(() => !!releaseNote).toBe(true);
  await detail(board).getByRole('button', { name: 'Close' }).click();
  await board.locator('.wcard').filter({ hasText: 'Draft card' }).click();
  const reopened = detail(board).getByRole('region', { name: 'Decided' });
  const write = reopened.getByRole('button', { name: 'Write a decision' });
  if (await write.isVisible()) await write.click();
  await reopened.getByRole('textbox', { name: 'Write a decision' }).fill('Use steel');
  releaseNote!();
  if (late !== 'success') await expect(reopened.getByRole('alert')).toContainText('Something inside Nunchiro is not ready');
  else await expect(reopened.locator('.road-dl')).toContainText('Use oak');
  await expect(reopened.getByRole('textbox', { name: 'Write a decision' })).toHaveValue('Use steel');
  await detail(board).getByRole('button', { name: 'Close' }).click();
  await board.locator('.wcard').filter({ hasText: 'Draft card' }).click();
  await expect(reopened.getByRole('textbox', { name: 'Write a decision' })).toHaveValue('Use steel');
});

for (const scenario of ['reopen', 'late snapshot']) test(`missing roadmap task: ${scenario}`, async ({ app, core }) => {
  const orchard = plan(core, [{
    name: 'Harvest',
    cards: [{ id: 't1@2', title: 'Other card' }, { id: 't3@4', title: 'Missing task' }],
  }]);
  tasks(core, [{ id: 't1', title: 'Other card', place: orchard.dir, created: 2 }]);
  // Pause the regular poll: only a detail request or an explicit refresh may supply a snapshot.
  await app.clock.install();
  let armed = false;
  let requests = 0;
  let heldId: number | undefined;
  let release: (() => void) | undefined;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => {
      if (armed && typeof msg === 'string') {
        const frame = JSON.parse(msg);
        if (frame.request?.op === 'board_snapshot') {
          requests++;
          if (scenario === 'reopen') {
            ws.send(JSON.stringify({ id: frame.id, response: { Err: 'offline' } }));
            return;
          }
          if (requests === 1) heldId = frame.id;
        }
      }
      server.send(msg);
    });
    server.onMessage((msg) => {
      if (heldId !== undefined && typeof msg === 'string' && JSON.parse(msg).id === heldId) {
        release = () => ws.send(msg);
        return;
      }
      ws.send(msg);
    });
  });
  const board = await pick(app, core);
  const missing = board.getByRole('button', { name: 'Missing task', exact: true });
  const other = board.locator('.wcard').filter({ hasText: 'Other card' });
  await expect(missing).toBeVisible();
  await app.clock.pauseAt(await app.evaluate(() => Date.now() + 100));
  armed = true;
  await missing.click();
  await expect.poll(() => requests).toBe(1);
  await other.click();
  await expect(detail(board).locator('h2')).toContainText('Other card');
  if (scenario === 'reopen') {
    await missing.click();
    await expect.poll(() => requests).toBe(2);
    return;
  }
  await expect.poll(() => !!release).toBe(true);
  const decided = detail(board).getByRole('region', { name: 'Decided' });
  await decided.getByRole('button', { name: 'Write a decision' }).click();
  await decided.getByRole('textbox').fill('Pick on Friday');
  await decided.getByRole('button', { name: 'Keep' }).click();
  await expect(decided.locator('.road-dl')).toContainText('Pick on Friday');
  expect(requests).toBe(2);
  release!();
  // Read the card afresh after delivery, with no poll to repair a stale reply.
  await detail(board).getByRole('button', { name: 'Close' }).click();
  await other.click();
  await expect(decided.locator('.road-dl')).toContainText('Pick on Friday');
  expect(requests).toBe(2);
});
