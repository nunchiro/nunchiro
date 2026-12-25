// Ticket 990 slice h (scorecard L12; team-j.html views ③ and ④): the merge card keeps the lessons the user chose as
// notes, each in its scope, before the yes; Settings > Notes lists, edits, removes and adds notes. A real core behind a
// proxied socket: the merge item and the note and task replies are the proxy's (the core's shapes from notes.rs,
// ledger.rs and queue/mod.rs `OwnerAsk::Merge`), and every request the window sends is recorded.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { icon, sidebar } from './d5b';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

type Req = { op: string; [k: string]: unknown };
const MERGE = (place: string) => ({
  id: 'own-merge-1',
  session_id: 'lead-seat',
  scope: 'owner',
  kind: 'owner',
  text: 'merge task t1 (discount), reviewed at 9c1e04a',
  choices: [],
  observed_at: Date.now(),
  actionable: true,
  owner: {
    type: 'merge',
    task: 't1',
    title: 'discount',
    place,
    revision: '9c1e04abcdef',
    learned: [
      { id: 'l1', text: 'A test must fail without the fix before it counts as proof.', name: 'Reviewer · discount', role: 'reviewer', at: 1 },
      { id: 'l2', text: 'Discount codes are stored lower-case: compare lower-case.', name: 'Builder · discount', role: 'builder', cites: 'shop/codes.py', at: 2 },
    ],
  },
});

async function mock(app: Page, reply: (r: Req) => unknown, owner: () => unknown[] = () => []) {
  const sent: Req[] = [];
  const patch = (raw: string) => JSON.stringify({ ...JSON.parse(raw), owner_decisions: owner() });
  // What the core does by itself when `owner` changed: it sends its snapshot again.
  let push = () => {};
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      const r = f?.request as Req | undefined;
      if (r && ['note', 'answer', 'task'].includes(r.op)) {
        sent.push(r);
        const got = reply(r);
        return ws.send(JSON.stringify({ id: f.id, response: got instanceof Error ? { Err: got.message } : { Ok: got } }));
      }
      server.send(m);
    });
    server.onMessage((m) => {
      if (typeof m !== 'string' || !m.includes('"event":"snapshot"')) return ws.send(m);
      push = () => ws.send(patch(m));
      push();
    });
  });
  return { sent, push: () => push() };
}

const card = (app: Page) => sidebar(app, 'right').locator('.mcard');
async function openCard(app: Page) {
  await openWindow(app);
  await icon(app, 'right', 'Decisions').click();
  await expect(card(app)).toBeVisible();
  return card(app);
}

function mergeMock(app: Page, core: Core) {
  const place = core.project('demo-shop');
  let items = [MERGE(place)];
  return mock(
    app,
    (r) => {
      if (r.op === 'task') return { type: 'tasks', tasks: [{ id: 't1', review: { revision: '9c1e04abcdef', pass: true, name: 'Reviewer · discount' }, seats: [] }] };
      if (r.op === 'answer') return (items = []), 'Ack';
      return { type: 'notes', notes: [] };
    },
    () => items,
  );
}

test('notes_merge_keep_one: change one scope, drop one, "Merge and keep 1 note" keeps exactly that one, then the yes', async ({ app, core }) => {
  const { sent } = await mergeMock(app, core);
  const c = await openCard(app);
  await expect(c).toContainText('Merge discount into the project?');
  await expect(c).toContainText('reviewed at 9c1e04a by Reviewer · discount');
  await expect(c).toContainText('Learned in this task · 2');
  await expect(c).not.toContainText('no test command'); // only a card asked for want of a judge says so
  await expect(c).toContainText('cites shop/codes.py');
  const lessons = c.locator('.mc-lesson');
  // The default is This project; the second lesson's cited folder narrows it.
  const scope = (n: number) => lessons.nth(n).getByRole('combobox', { name: 'Where the note applies' }); // look 1117 v11 B N11-S3-4: a closed choice
  await expect(scope(0).locator('option:checked')).toHaveText('This project');
  await expect(scope(1).locator('option:checked')).toHaveText('This project · shop/');
  await expect(c.getByRole('button', { name: 'Merge and keep 2 notes' })).toBeVisible();
  await scope(0).selectOption({ label: 'Reviewer everywhere' });
  await lessons.nth(1).getByRole('button', { name: /^Do not keep: Discount codes/ }).click();
  await c.getByRole('button', { name: 'Merge and keep 1 note' }).click();
  await expect.poll(() => sent.filter((r) => r.op !== 'task')).toEqual([
    { op: 'note', operation: 'keep', id: 'l1', scope: { kind: 'role', role: 'reviewer' } },
    { op: 'answer', item: 'own-merge-1', answer: { type: 'allow_once' }, confirmed: true },
  ]);
});

test('notes_merge_only: "Merge only" keeps nothing and sends the yes', async ({ app, core }) => {
  const m = await mergeMock(app, core);
  const c = await openCard(app);
  await c.getByRole('button', { name: 'Merge only' }).click();
  await expect.poll(() => m.sent.filter((r) => r.op !== 'task')).toEqual([{ op: 'answer', item: 'own-merge-1', answer: { type: 'allow_once' }, confirmed: true }]);
});

test('notes_merge_no_judge: a card asked because the place has no test command says so and where to set one', async ({ app, core }) => {
  const item = MERGE(core.project('demo-shop'));
  await mock(app, (r) => (r.op === 'task' ? { type: 'tasks', tasks: [] } : { type: 'notes', notes: [] }), () => [{ ...item, owner: { ...item.owner, reason: 'no_judge' } }]);
  const c = await openCard(app);
  await expect(c).toContainText('no test command is set for this project, so this merge still asks you. Set one in Settings > Projects, on the page of the project, under Lead and rules (Test command).');
  await expect(c).not.toContainText('remote on a host is gone');
});

test('notes_merge_host_gone: a card asked because the project lost its remote on a host says so', async ({ app, core }) => {
  const item = MERGE(core.project('demo-shop'));
  await mock(app, (r) => (r.op === 'task' ? { type: 'tasks', tasks: [] } : { type: 'notes', notes: [] }), () => [{ ...item, owner: { ...item.owner, reason: 'host_gone' } }]);
  const c = await openCard(app);
  await expect(c).toContainText("this project's remote on a host is gone, so this merge asks you");
});

test('notes_merge_not_yet: "Not yet" asks for an optional reason and sends a deny with it', async ({ app, core }) => {
  const n = await mergeMock(app, core);
  const c = await openCard(app);
  await c.getByRole('button', { name: 'Not yet' }).click();
  await c.getByRole('textbox', { name: 'Why not yet (optional)' }).fill('tests first');
  await c.getByRole('textbox', { name: 'Why not yet (optional)' }).press('Enter');
  await expect.poll(() => n.sent.filter((r) => r.op !== 'task')).toEqual([{ op: 'answer', item: 'own-merge-1', answer: { type: 'deny_with', text: 'tests first' }, confirmed: false }]);
});

test('notes_merge_keep_fails: a refused keep shows the error and sends no yes', async ({ app, core }) => {
  const place = core.project('demo-shop');
  const { sent } = await mock(app, (r) => (r.op === 'note' ? new Error('no such lesson on this task') : r.op === 'task' ? new Error('no task t1') : 'Ack'), () => [MERGE(place)]);
  const c = await openCard(app);
  await expect(c).toContainText('reviewed at 9c1e04a');
  await c.getByRole('button', { name: 'Merge and keep 2 notes' }).click();
  await expect(c).toContainText('no such lesson on this task');
  expect(sent.filter((r) => r.op === 'answer')).toEqual([]);
});

test('notes_merge_keep_says_what_is_true: three lines for a refused change, whatever reason stands at the end', async () => {
  const { explainError } = await import('../src/errors');
  const { en } = await import('../src/i18n/areas/notes');
  const t = (key: string, args?: Record<string, string | number>) => ((en as Record<string, string>)[key] ?? key).replace('{reason}', `${args?.reason}`);
  expect(explainError(t, 'this lesson no longer waits')).toMatchObject({ what: 'This lesson no longer waits.' });
  for (const why of ['No space left on device (os error 28)', 'Permission denied (os error 13)', 'a role note names its role', 'notes unavailable']) {
    expect(explainError(t, `not kept, the lesson still waits: ${why}`)).toMatchObject({ what: `Not kept, the lesson still waits: ${why}.` });
    expect(explainError(t, `it is not known whether this was saved; look at the notes: ${why}`)).toMatchObject({ what: 'It is not known whether this was saved. Look at the notes.' });
  }
});

test('notes_merge_lesson_gone: the card is made of what waits now; a refused yes says so and "Merge only" goes on', async ({ app, core }) => {
  const item = MERGE(core.project('demo-shop'));
  const [first, second] = item.owner.learned;
  let items = [item];
  const { sent, push } = await mock(
    app,
    (r) => {
      if (r.op === 'note' && r.id === 'l2') return { type: 'notes', notes: [] };
      if (r.op === 'note') return new Error('this lesson no longer waits');
      if (r.op === 'answer') return (items = []), 'Ack';
      return new Error('no task t1');
    },
    () => items,
  );
  const c = await openCard(app);
  const lessons = c.locator('.mc-lesson');
  await lessons.nth(1).getByRole('combobox', { name: 'Where the note applies' }).selectOption({ label: 'About me' });
  await c.getByRole('button', { name: 'Merge and keep 2 notes' }).click();
  await expect(c.getByRole('alert')).toContainText('This lesson no longer waits.');
  expect(sent.filter((r) => r.op === 'answer')).toEqual([]);
  // The next look has the second and a new one: the choice made for the second stays with it.
  items = [{ ...item, owner: { ...item.owner, learned: [second, { ...first, id: 'l5', text: 'Name the unit in the test.' }] } }];
  push();
  await expect(c).toContainText('Name the unit in the test.');
  await expect(lessons.nth(0).getByRole('combobox').locator('option:checked')).toHaveText('About me');
  await expect(lessons.nth(1).getByRole('combobox').locator('option:checked')).toHaveText('This project');
  await c.getByRole('button', { name: /^Do not keep: Name the unit/ }).click();
  await c.getByRole('button', { name: 'Merge and keep 1 note' }).click();
  await expect.poll(() => sent.filter((r) => r.op !== 'task')).toEqual([
    { op: 'note', operation: 'keep', id: 'l1', scope: { kind: 'project', project: item.owner.place, area: null } },
    { op: 'note', operation: 'keep', id: 'l2', scope: { kind: 'me' } },
    { op: 'answer', item: 'own-merge-1', answer: { type: 'allow_once' }, confirmed: true },
  ]);
});

test('notes_merge_press: a press that began on one list of lessons does not answer for another', async ({ app, core }) => {
  const item = MERGE(core.project('demo-shop'));
  const [first, second] = item.owner.learned;
  let items = [item];
  const lists = [[first, second], [second, { ...first, id: 'l5', text: 'Name the unit in the test.' }]];
  const { sent, push } = await mock(app, (r) => (r.op === 'answer' ? 'Ack' : r.op === 'note' ? { type: 'notes', notes: [] } : new Error('no task t1')), () => items);
  const c = await openCard(app);
  let now = 0;
  const change = async () => {
    now = 1 - now;
    items = [{ ...item, owner: { ...item.owner, learned: lists[now] } }];
    push();
    await expect(c.locator('.mc-lesson').nth(1)).toContainText(lists[now][1].text);
  };
  const asked = () => sent.filter((r) => r.op !== 'task');
  // A request would go out at once, with the click.
  const none = async (how: string) => {
    await app.evaluate(() => new Promise((r) => requestAnimationFrame(() => setTimeout(r, 100))));
    expect.soft(asked(), how).toEqual([]);
    sent.length = 0;
  };
  for (const act of ['merge', 'merge-only']) {
    const button = c.locator(`[data-act="${act}"]`);
    await button.focus();
    await app.keyboard.down('Space');
    await change();
    const focus = await app.evaluate(() => document.activeElement?.tagName);
    await app.keyboard.up('Space');
    await none(`${act}, Space`);
    expect.soft(focus, 'no other control took the focus').toBe('BODY');
    await button.hover();
    await app.mouse.down();
    await change();
    await app.mouse.up();
    await none(`${act}, mouse`);
  }
  await change();
  await c.locator('[data-act="merge"]').click();
  await expect.poll(asked).toEqual([
    ...['l2', 'l5'].map((id, i) => ({ op: 'note', operation: 'keep', id, scope: { kind: 'project', project: item.owner.place, area: i ? null : 'shop' } })),
    { op: 'answer', item: 'own-merge-1', answer: { type: 'allow_once' }, confirmed: true },
  ]);
});

test('notes_merge_on_task: a lesson of an older core has no id, so its yes names the card and the place on it', async ({ app, core }) => {
  const item = MERGE(core.project('demo-shop'));
  const [waits, old] = item.owner.learned;
  const learned = [{ ...old, id: undefined }, waits];
  const { sent } = await mock(app, (r) => (r.op === 'answer' ? 'Ack' : r.op === 'note' ? { type: 'notes', notes: [] } : new Error('no task t1')), () => [{ ...item, owner: { ...item.owner, learned } }]);
  const c = await openCard(app);
  await c.getByRole('button', { name: 'Merge and keep 2 notes' }).click();
  await expect.poll(() => sent.filter((r) => r.op === 'note')).toEqual([
    { op: 'note', operation: 'keep', task: 't1', card: 'own-merge-1', lesson: 0, scope: { kind: 'project', project: item.owner.place, area: 'shop' } },
    { op: 'note', operation: 'keep', id: 'l1', scope: { kind: 'project', project: item.owner.place, area: null } },
  ]);
});

test('notes_list: rows with scope and the missing-file warning; edit, remove and add send their operations', async ({ app, core }) => {
  const place = core.project('demo-shop');
  let notes = [
    { id: 'n3', text: 'Discount codes are stored lower-case.', scope: { kind: 'project', project: place, area: 'shop' }, source: 'Builder · discount, task t1: discount', cites: 'shop/codes.py', at: Date.now() },
    { id: 'n2', text: 'Use the legacy tax table.', scope: { kind: 'project', project: place }, source: 'Builder · tax, task t0: tax', cites: 'tax/old.py', at: Date.now(), missing: true },
    { id: 'n1', text: 'Reports are short; ask before a push.', scope: { kind: 'me' }, source: 'the user', at: Date.now() },
  ];
  const { sent } = await mock(app, (r) => {
    if (r.operation === 'remove') notes = notes.filter((n) => n.id !== r.id);
    if (r.operation === 'edit') notes = notes.map((n) => (n.id === r.id ? { ...n, text: r.text as string, scope: r.scope as never } : n));
    if (r.operation === 'keep') notes = [{ id: 'n4', text: r.text as string, scope: r.scope as never, source: 'the user', at: Date.now() }, ...notes];
    return { type: 'notes', notes };
  });
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'notes');
  const body = app.locator('.spage > .sbody');
  const row = (id: string) => body.locator(`[data-row="note:${id}"]`);
  await expect(row('n3')).toContainText('demo-shop · shop/ · from Builder · discount, task t1: discount');
  await expect(row('n3')).toContainText('cites shop/codes.py');
  await expect(row('n3')).toContainText('Project');
  await expect(row('n2')).toContainText('The file named in this note is missing. Is the note still true?');
  await expect(row('n3')).not.toContainText('still true?');
  await expect(row('n1')).toContainText('About me · you wrote this');

  await row('n1').getByRole('button', { name: 'Edit note: Reports are short; ask before a push.' }).click();
  const form = body.getByRole('group', { name: 'Note', exact: true });
  await form.getByRole('textbox', { name: 'Note text' }).fill('Reports are short.');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(row('n1')).toContainText('Reports are short.');

  await row('n2').getByRole('button', { name: 'Remove note: Use the legacy tax table.' }).click();
  await row('n2').getByRole('group', { name: 'Remove this note?' }).getByRole('button', { name: 'Remove' }).click();
  await expect(row('n2')).toHaveCount(0);

  await body.getByRole('button', { name: 'Add a note' }).click();
  await form.getByRole('textbox', { name: 'Note text' }).fill('Ask before touching the payments folder.');
  await form.getByRole('radio', { name: 'role' }).check();
  await form.getByRole('textbox', { name: 'Role' }).fill('builder');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(row('n4')).toContainText('Builder everywhere · you wrote this');

  // The section's other pages read the daily digest (a task request) while Notes is open.
  expect(sent.filter((r) => r.op !== 'task' && r.operation !== 'list')).toEqual([
    { op: 'note', operation: 'edit', id: 'n1', text: 'Reports are short.', scope: { kind: 'me' } },
    { op: 'note', operation: 'remove', id: 'n2' },
    { op: 'note', operation: 'keep', text: 'Ask before touching the payments folder.', scope: { kind: 'role', role: 'builder' } },
  ]);
});

test('notes_empty: the palette opens Notes, and no notes says what a note is', async ({ app }) => {
  await mock(app, () => ({ type: 'notes', notes: [] }));
  await openWindow(app);
  await app.keyboard.press('Meta+KeyK');
  await app.locator('.palette input').fill('Notes');
  await app.locator('#palette-list [data-command="settings.notes.notes"]').click();
  await expect(app.locator('#snav-notes')).toHaveAttribute('aria-current', 'page');
  await expect(app.locator('.spage > .sbody')).toContainText('A note is a lesson you accepted on a card; agents never add one by themselves.');
});


for (const [reason, caption] of [
  ['reviewed', 'reviewed at 9c1e04a'],
  ['proved', 'verified at 9c1e04a'],
  ['manual', 'Not reviewed. Not verified. 9c1e04a'],
] as const) {
  test(`merge evidence caption for ${reason}`, async ({ app, core }) => {
    const item = MERGE(core.project('shop'));
    const ask = { ...item.owner, learned: [], reason };
    await mock(app, () => ({ type: 'tasks', tasks: [] }), () => [{ ...item, owner: ask }]);
    const c = await openCard(app);
    await expect(c.locator('.mc-meta')).toHaveText(caption);
    await expect(c.locator('b').first()).toHaveText('Merge discount into the project?');
  });
}
