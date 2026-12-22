// The Edit and Delete icons of a waiting message: a row the core holds, the window's own list, and the first message held
// in the window. A real core and a fake agent; a filter on the window's socket stands in for the rows the fake cannot make
// and for the core's answer to `cancel_send` (said, refused, late or lost).
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test } from './fixtures';

type Snap = { id: string; machine?: string; resumed_from?: string[]; pending: unknown[]; send_log?: unknown[]; send_queue?: unknown[]; send_waits?: Record<string, string>; attention: Record<string, unknown> };
type Req = { op: string; [k: string]: unknown };
type Frame = { event?: string; sessions?: Snap[]; id?: number; request?: Req };
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=', 'base64');
/** `cancel`: the core's answer to cancel_send. 'hold' keeps it for `release`; 'lose' drops the connection instead.
 *  `uploads`: set to a list, it holds each image_put back. `steer`: the answer to steer_now (the fake has no turn to break). */
async function wire(app: Page) {
  const again = new Map<object, () => void>();
  const w = { edit: null as ((s: Snap) => void) | null, sent: [] as Req[], cancel: 'ok' as 'ok' | 'hold' | 'lose' | { err: string }, release: [] as (() => void)[], uploads: null as (() => void)[] | null, steer: { Ok: { type: 'send', send: { id: 'st1', status: 'delivered' } } } as object, again: () => again.forEach((f) => f()), ops: (op: string) => w.sent.filter((r) => r.op === op) };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = (typeof m === 'string' ? JSON.parse(m) : null) as Frame | null;
      if (msg?.request) w.sent.push(msg.request);
      if (msg?.request?.op === 'image_put' && w.uploads) return void w.uploads.push(() => server.send(m));
      if (msg?.request?.op === 'steer_now') return ws.send(JSON.stringify({ id: msg.id, response: w.steer }));
      if (msg?.request?.op !== 'cancel_send') return server.send(m);
      const ok = () => ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'ack' } } }));
      if (w.cancel === 'ok') return ok();
      if (w.cancel === 'hold') return void w.release.push(ok);
      if (w.cancel === 'lose') return (again.delete(ws), void ws.close());
      ws.send(JSON.stringify({ id: msg.id, response: { Err: w.cancel.err } }));
    });
    server.onMessage((m) => {
      if (typeof m !== 'string') return ws.send(m);
      if ((JSON.parse(m) as Frame).event !== 'snapshot') return ws.send(m);
      const replay = () => {
        const copy = JSON.parse(m) as Frame;
        if (w.edit) for (const s of copy.sessions ?? []) w.edit(s);
        ws.send(JSON.stringify(copy));
      };
      again.set(ws, replay);
      replay();
    });
  });
  return w;
}
const row = (id: string, content: string, at = 1) => ({ id, sender: 'user', content, status: 'queued', at, completion_seq: 0, last_activity: 0, keys: [], submit: true });
const box = (app: Page) => app.locator('.composer textarea');
const held = (app: Page) => app.locator('.composer .queued.held');
const button = (app: Page, name: string, n = 0) => held(app).nth(n).getByRole('button', { name, exact: true });
const undoLine = (app: Page) => app.locator('.undoline');
const tab = (app: Page, id: string) => app.locator(`.tab[data-tab="${id}"]`);
/** Session `id` with these rows waiting in the core. */
const holds = (w: Awaited<ReturnType<typeof wire>>, id: string, rows: ReturnType<typeof row>[], more: (s: Snap) => void = () => {}) => {
  w.edit = (s) => {
    if (s.id !== id) return;
    s.send_queue = rows;
    s.send_log = rows;
    more(s);
  };
  w.again();
};
async function start(app: Page, core: Core) {
  fs.writeFileSync(path.join(core.home, 'bin', 'claude'), fs.readFileSync(path.join(REPO, 'crates/nunchiro-core/tests/fixtures/claude-mode')), { mode: 0o700 });
  const p = core.project('p');
  const s = core.agent(p, 'alpha', 'x');
  await openWindow(app);
  await tab(app, s.id).click();
  await expect(box(app)).toBeEnabled();
  return { id: s.id, project: p };
}
/** No request that hands words to an agent. */
const nothingSent = (w: Awaited<ReturnType<typeof wire>>) => expect(w.sent.filter((r) => ['send_text', 'agent_prompt', 'steer_now', 'agent_send'].includes(r.op))).toEqual([]);

test('held_row_has_edit_then_delete: icons with a name, and a tooltip by pointer and by keyboard; no word button', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [row('m1', 'first words'), row('m2', 'second words', 2)]);
  await expect(held(app)).toHaveCount(2);
  await expect(held(app).first().getByRole('button')).toHaveCount(2);
  expect(await held(app).first().getByRole('button').evaluateAll((els) => els.map((e) => [e.getAttribute('aria-label'), e.querySelector('svg')?.getAttribute('data-icon'), e.textContent]))).toEqual([
    ['Edit', 'pencil', ''],
    ['Delete', 'x-circle', ''],
  ]);
  await expect(app.locator('.composer')).not.toContainText('Cancel send');
  for (const b of await held(app).first().getByRole('button').all()) {
    const r = (await b.boundingBox())!;
    expect(Math.min(r.width, r.height)).toBeGreaterThanOrEqual(24);
  }
  // Both icons on one line, at the right edge of every row.
  const lefts = await held(app).evaluateAll((els) => els.map((e) => [...e.querySelectorAll('button')].map((b) => Math.round(b.getBoundingClientRect().left))));
  expect(lefts[0]).toEqual(lefts[1]);
  await button(app, 'Edit').hover();
  await expect(app.locator('#app-tip')).toContainText('Edit');
  await app.mouse.move(0, 0);
  await button(app, 'Edit').focus();
  await app.keyboard.press('Tab');
  await expect(button(app, 'Delete')).toBeFocused();
  await expect(app.locator('#app-tip')).toContainText('Delete');
});

test('edit_waits_for_the_answer: the words come only after the core took the row back, above the draft; ⌘Z takes them out', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [row('m1', 'waiting words')]);
  await box(app).fill('my draft');
  w.cancel = 'hold';
  await button(app, 'Edit').click();
  await button(app, 'Edit').click(); // a second press asks nothing more
  await expect.poll(() => w.release.length).toBe(1);
  await expect(box(app)).toHaveValue('my draft');
  holds(w, id, []);
  w.release[0]();
  await expect(box(app)).toHaveValue('waiting words\nmy draft');
  expect(w.ops('cancel_send')).toEqual([{ op: 'cancel_send', id, send: 'm1' }]);
  await box(app).press('Meta+KeyZ');
  await expect(box(app)).toHaveValue('my draft');
  nothingSent(w);
});

test('delete_then_undo: the words go nowhere until Undo, which puts them above the draft and sends nothing', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [row('m1', 'waiting words')]);
  await box(app).fill('my draft');
  w.cancel = 'hold';
  await button(app, 'Delete').click();
  await button(app, 'Delete').click();
  await expect.poll(() => w.release.length).toBe(1);
  await expect(undoLine(app)).toHaveCount(0); // not confirmed yet
  holds(w, id, []);
  w.release[0]();
  await expect(undoLine(app)).toContainText('Message deleted');
  await expect(box(app)).toHaveValue('my draft');
  await undoLine(app).getByRole('button').click();
  await expect(box(app)).toHaveValue('waiting words\nmy draft');
  await expect(held(app)).toHaveCount(0);
  expect(w.ops('cancel_send')).toHaveLength(1);
  nothingSent(w);
});

test('undo_goes_home: Undo pressed over another session puts the words in the draft of their own', async ({ app, core }) => {
  const w = await wire(app);
  const { id, project } = await start(app, core);
  const other = core.agent(project, 'beta', 'x');
  await box(app).fill('alpha draft');
  holds(w, id, [row('m1', 'alpha words')]);
  await button(app, 'Delete').click();
  await expect(undoLine(app)).toBeVisible();
  holds(w, id, []);
  await tab(app, other.id).click();
  await box(app).fill('beta draft');
  await undoLine(app).getByRole('button').click();
  await expect(box(app)).toHaveValue('beta draft');
  await tab(app, id).click();
  await expect(box(app)).toHaveValue('alpha words\nalpha draft');
  nothingSent(w);
});

test('undo_follows_the_session: after the session went on under a new id, Undo puts the words in the draft there', async ({ app, core }) => {
  const w = await wire(app);
  const { id, project } = await start(app, core);
  const next = core.agent(project, 'beta', 'x');
  holds(w, id, [row('m1', 'alpha words')]);
  await button(app, 'Delete').click();
  await expect(undoLine(app)).toBeVisible();
  w.edit = (s) => void (s.id === next.id && (s.resumed_from = [id]));
  w.again();
  await tab(app, next.id).click();
  await box(app).fill('beta draft');
  await undoLine(app).getByRole('button').click();
  await expect(box(app)).toHaveValue('alpha words\nbeta draft');
  nothingSent(w);
});

test('another_window_won: a refused cancel puts nothing in the box, offers no Undo and says so', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [row('m1', 'waiting words')]);
  await box(app).fill('my draft');
  w.cancel = { err: 'send not found' };
  for (const name of ['Edit', 'Delete']) {
    await button(app, name).click();
    await expect(app.locator('.status')).toContainText('That item is not there anymore.');
    await expect(box(app)).toHaveValue('my draft');
    await expect(undoLine(app)).toHaveCount(0);
  }
  w.cancel = { err: 'send may already be with the agent; wait a moment, then try again' };
  await button(app, 'Delete').click();
  await expect(app.locator('.status')).toContainText('The agent may already have this message.');
  await expect(undoLine(app)).toHaveCount(0);
  expect(w.ops('cancel_send')).toHaveLength(3); // a refused press can be made again
});

const LIST = 'nunchiro.composer.queue.v1';
/** The window's own list of session `id`. */
const seedList = (app: Page, id: string, rows: object[], paused?: boolean) =>
  app.evaluate(([key, i, q]) => {
    localStorage.setItem(key, JSON.stringify({ [i]: JSON.parse(q) }));
    window.dispatchEvent(new StorageEvent('storage', { key }));
  }, [LIST, id, JSON.stringify({ rows, paused })] as const);
const readList = (app: Page, id: string) => app.evaluate(([key, i]) => JSON.parse(localStorage.getItem(key) ?? '{}')[i] as { rows: { id: string; sent?: object }[]; paused?: boolean } | undefined, [LIST, id] as const);
const steered = () => ({ id: 'r1', text: 'steered words', sent: { send: 'm1', seq: 0, at: Date.now(), base: 0 } });
/** The core took `m1` back; a turn still runs, so the list waits by itself. */
const canceled = (id: string) => (s: Snap) => void (s.id === id && ((s.send_queue = []), (s.send_log = [{ ...row('m1', 'steered words'), status: 'canceled' }]), (s.attention = { ...s.attention, working: true })));

test('lost_answer: nothing comes back by itself; the line offers to copy the words, changes no draft, and goes away', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  await app.evaluate(() => {
    const copied: string[] = ((window as unknown as { __copied: string[] }).__copied = []);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (s: string) => void copied.push(s) } });
  });
  await box(app).fill('my draft');
  holds(w, id, [row('m1', 'waiting words')]);
  w.cancel = 'lose';
  const note = app.locator('.status');
  await button(app, 'Edit').click();
  await expect(note).toContainText('No answer came');
  await expect(note.getByRole('button', { name: /in the box/ })).toHaveCount(0);
  await note.getByRole('button', { name: 'Copy its words', exact: true }).click();
  await expect.poll(() => app.evaluate(() => (window as unknown as { __copied: string[] }).__copied)).toEqual(['waiting words']);
  await expect(box(app)).toHaveValue('my draft');
  await expect(undoLine(app)).toHaveCount(0);
  expect(await readList(app, id)).toBeUndefined();
  await expect(button(app, 'Edit')).toBeEnabled();
  await button(app, 'Edit').click();
  await expect(note).toContainText('No answer came');
  await expect(note).not.toContainText('No answer came', { timeout: 14_000 }); // a note about a session fades
  nothingSent(w);
});

test("lost_answer_with_a_copy: the window's own copy comes back once, paused, and the line offers no second one", async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [row('m1', 'steered words')], (s) => void (s.attention = { ...s.attention, working: true }));
  await seedList(app, id, [steered(), { id: 'r2', text: 'next one' }]);
  await expect(held(app)).toHaveCount(1);
  w.cancel = 'lose';
  await button(app, 'Delete').click();
  w.edit = canceled(id); // the core did it; only its answer was lost
  await expect(app.locator('.status')).toContainText('No answer came');
  await expect(app.locator('.status').getByRole('button', { name: /words/ })).toHaveCount(0);
  await expect.poll(async () => (await readList(app, id))?.paused, { timeout: 10_000 }).toBe(true);
  await expect(app.locator('.composer .qt')).toHaveText(['steered words', 'next one']);
  await expect(app.locator('.composer .qsent')).toHaveCount(0);
  await expect(box(app)).toHaveValue('');
  nothingSent(w);
});

test('slow_answer: a snapshot quicker than the reply neither gives the copy back nor pauses the list', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [row('m1', 'steered words')], (s) => void (s.attention = { ...s.attention, working: true }));
  await seedList(app, id, [steered(), { id: 'r2', text: 'next one' }]);
  w.cancel = 'hold';
  await button(app, 'Delete').click();
  await expect.poll(() => w.release.length).toBe(1);
  w.edit = canceled(id);
  w.again();
  await expect(held(app)).toHaveCount(0);
  await app.waitForTimeout(2500); // longer than one look at the transcript
  expect(await readList(app, id)).toMatchObject({ rows: [{ id: 'r1', sent: { send: 'm1' } }, { id: 'r2' }] });
  expect((await readList(app, id))?.paused).toBeFalsy();
  w.release[0]();
  await expect(app.locator('.composer .qt')).toHaveText(['next one']);
  await app.waitForTimeout(1500);
  expect((await readList(app, id))?.paused).toBeFalsy();
  nothingSent(w);
});

/** A deleted message with its Undo on offer, and a draft with an image whose upload is held back after `key`. */
async function uploading(app: Page, w: Awaited<ReturnType<typeof wire>>, id: string, key: string, send = 'm1') {
  const working = (s: Snap) => void (s.attention = { ...s.attention, working: true });
  holds(w, id, [row(send, 'deleted words')], working);
  await app.locator('.composer input[type=file]').setInputFiles({ name: 'p.png', mimeType: 'image/png', buffer: PNG });
  await expect(app.locator('.composer .ichip')).toHaveCount(1);
  await box(app).fill('outgoing');
  await button(app, 'Delete').click();
  await expect(undoLine(app)).toBeVisible();
  holds(w, id, [], working);
  await expect(held(app)).toHaveCount(0);
  w.uploads = [];
  await box(app).press(key);
  await expect.poll(() => w.uploads!.length).toBe(1);
}
const finish = (w: Awaited<ReturnType<typeof wire>>) => (w.uploads!.forEach((go) => go()), (w.uploads = null));

test('undo_during_an_upload_queue: Enter sends what the box held at the press; words that came back meanwhile stay', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  await uploading(app, w, id, 'Enter');
  await undoLine(app).getByRole('button').click();
  await expect(box(app)).toHaveValue('deleted words\noutgoing');
  finish(w);
  await expect(app.locator('.composer .qt')).toHaveText(['outgoing']);
  await expect(box(app)).toHaveValue('deleted words');
  await expect(app.locator('.composer .ichip')).toHaveCount(0);
});

test('undo_during_an_upload_steer: the send-now key does the same, and a refusal gives the text back above them', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  await uploading(app, w, id, 'Control+Enter');
  await undoLine(app).getByRole('button').click();
  finish(w);
  await expect.poll(() => w.ops('steer_now').length).toBe(1);
  expect(w.ops('steer_now')[0].text).toMatch(/^outgoing\n\/.*\.png$/);
  await expect(box(app)).toHaveValue('deleted words');

  w.steer = { Err: 'send not found' };
  await box(app).fill('');
  await uploading(app, w, id, 'Control+Enter', 'm2');
  await undoLine(app).getByRole('button').click();
  finish(w);
  await expect.poll(() => w.ops('steer_now').length).toBe(2);
  await expect(box(app)).toHaveValue('outgoing\ndeleted words');
});

test('upload_ends_over_another_session: the draft of the session now in front stays', async ({ app, core }) => {
  const w = await wire(app);
  const { id, project } = await start(app, core);
  const other = core.agent(project, 'beta', 'x');
  await expect(tab(app, other.id)).toBeVisible();
  await uploading(app, w, id, 'Enter');
  await tab(app, other.id).click();
  await box(app).fill('beta draft');
  finish(w);
  await expect.poll(async () => (await readList(app, id))?.rows.length).toBe(1);
  await expect(box(app)).toHaveValue('beta draft');
  await tab(app, id).click();
  await expect(box(app)).toHaveValue('');
});

test('undo_in_a_pinned_composer: every box of the session shows the words, and typing keeps them', async ({ app, core }) => {
  const w = await wire(app);
  const s = core.agent(core.project('p'), 'alpha', 'x');
  const zone = (zid: string, widget: string) => `[[root.children.children]]\nid = "${zid}"\nwidgets = ["${widget}"]\n`;
  fs.writeFileSync(path.join(core.home, 'layout.toml'), `version = 1\nlocked = false\n[root]\nid = "centre"\nsplit = "column"\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal"]\n[[root.children]]\nid = "composers"\nsplit = "row"\n${zone('composer', 'composer')}${zone('pinned-composer', `composer@${s.id}`)}`);
  await openWindow(app);
  await tab(app, s.id).click();
  const [front, pinned] = [app.locator('.composer:not([data-pinned])'), app.locator('.composer[data-pinned]')];
  holds(w, s.id, [row('m1', 'deleted words')]);
  await pinned.locator('textarea').fill('pinned draft');
  await pinned.locator('.queued.held').getByRole('button', { name: 'Delete' }).click();
  await expect(undoLine(app)).toBeVisible();
  holds(w, s.id, []);
  await undoLine(app).getByRole('button').click();
  await expect(pinned.locator('textarea')).toHaveValue('deleted words\npinned draft');
  await expect(front.locator('textarea')).toHaveValue(/^deleted words/);
  await pinned.locator('textarea').press('End');
  await pinned.locator('textarea').pressSequentially('!');
  await expect(pinned.locator('textarea')).toHaveValue(/^deleted words\n/);
  await expect.poll(() => app.evaluate((i) => JSON.parse(localStorage.getItem('nunchiro.composer.drafts.v1') ?? '{}')[i], s.id)).toMatch(/^deleted words\npinned draft/);
  nothingSent(w);
});

test('undo_with_images: a deleted row comes back with its images; one with images only adds no blank line', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  const pic = `${core.home}/images/${id}/a.png`;
  await seedList(app, id, [{ id: 'r1', text: `look at this\n${pic}` }, { id: 'r2', text: pic }], true);
  const del = app.locator('.composer .qrow').first().getByRole('button', { name: '1 Delete' });
  await del.click();
  await undoLine(app).getByRole('button').click();
  await expect(box(app)).toHaveValue(`look at this\n${pic}`);
  await box(app).fill('my draft');
  await del.click();
  await undoLine(app).getByRole('button').click();
  await expect(box(app)).toHaveValue(`${pic}\nmy draft`);
  nothingSent(w);
});

test('words_never_become_a_command: in an empty shell-mode box, words that come back leave shell mode and no stray "!"', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  for (const how of ['Undo', 'Edit']) {
    await box(app).fill('');
    holds(w, id, [row(`m-${how}`, 'check tests')]);
    await box(app).pressSequentially('!');
    await expect(app.locator('.composer .cbox')).toHaveAttribute('data-shell', '');
    await button(app, how === 'Edit' ? 'Edit' : 'Delete').click();
    if (how === 'Undo') await undoLine(app).getByRole('button').click();
    await expect(box(app)).toHaveValue('check tests');
    await expect(app.locator('.composer .cbox')).not.toHaveAttribute('data-shell');
  }
  nothingSent(w);
});

test('delete_skips_a_disabled_neighbour: the keyboard goes to the next Delete that works, else to the box', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [], (s) => void (s.attention = { ...s.attention, working: true }));
  await seedList(app, id, [{ id: 'a', text: 'one' }, steered(), { id: 'b', text: 'three' }], true);
  const rows = app.locator('.composer .qrow');
  await expect(rows).toHaveCount(3);
  await rows.nth(0).getByRole('button', { name: '1 Delete' }).focus();
  await app.keyboard.press('Enter');
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(1).getByRole('button', { name: '2 Delete' })).toBeFocused();
  await app.keyboard.press('Enter');
  await expect(rows).toHaveCount(1);
  await expect(box(app)).toBeFocused();
});

for (const name of ['Edit', 'Delete'])
  test(`no_second_copy_after_${name.toLowerCase()}: the window's own copy of a message sent into the turn goes with the core's row`, async ({ app, core }) => {
    const w = await wire(app);
    const { id } = await start(app, core);
    holds(w, id, [row('m1', 'steered words')]);
    await app.evaluate((i) => {
      localStorage.setItem('nunchiro.composer.queue.v1', JSON.stringify({ [i]: { rows: [{ id: 'r1', text: 'steered words', sent: { send: 'm1', seq: 0, at: Date.now(), base: 0 } }, { id: 'r2', text: 'next one' }], paused: true } }));
      window.dispatchEvent(new StorageEvent('storage', { key: 'nunchiro.composer.queue.v1' }));
    }, id);
    const list = app.locator('.composer .qt');
    await expect(list).toHaveText(['steered words', 'next one']);
    w.cancel = 'hold';
    await button(app, name).click();
    await expect.poll(() => w.release.length).toBe(1);
    // The core's snapshot is quicker than its answer.
    const gone = { ...row('m1', 'steered words'), status: 'canceled' };
    w.edit = (s) => void (s.id === id && ((s.send_queue = []), (s.send_log = [gone])));
    w.again();
    await expect(held(app)).toHaveCount(0);
    w.release[0]();
    await expect(list).toHaveText(['next one']);
    await app.waitForTimeout(1500); // the look at the transcript that turned it into a plain row again
    await expect(list).toHaveText(['next one']);
    await expect(box(app)).toHaveValue(name === 'Edit' ? 'steered words' : '');
  });

test('own_list_has_the_same_icons: Edit and Delete with Undo on a message the window still holds', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  await app.evaluate((i) => {
    localStorage.setItem('nunchiro.composer.queue.v1', JSON.stringify({ [i]: { rows: [{ id: 'r1', text: 'one' }, { id: 'r2', text: 'two' }], paused: true } }));
    window.dispatchEvent(new StorageEvent('storage', { key: 'nunchiro.composer.queue.v1' }));
  }, id);
  const rows = app.locator('.composer .qrow');
  await expect(rows).toHaveCount(2);
  expect(await rows.first().getByRole('button').evaluateAll((els) => els.map((e) => [e.getAttribute('aria-label'), e.querySelector('svg')?.getAttribute('data-icon') ?? null]))).toEqual([['1 Edit', 'pencil'], ['1 Delete', 'x-circle'], ['1 Send', null]]);
  await rows.first().getByRole('button', { name: '1 Edit' }).focus();
  await app.keyboard.press('Tab');
  await expect(app.locator('#app-tip')).toContainText('Delete');
  await app.keyboard.press('Enter');
  await expect(app.locator('.composer .qt')).toHaveText(['two']);
  await expect(rows.first().getByRole('button', { name: '1 Delete' })).toBeFocused(); // the keyboard keeps its place
  await box(app).fill('my draft');
  await undoLine(app).getByRole('button').click();
  await expect(box(app)).toHaveValue('one\nmy draft');
  await expect(app.locator('.composer .qt')).toHaveText(['two']);
  nothingSent(w);
});

test('other_mac_has_no_buttons: a row of a session on another Mac offers neither, and Esc takes nothing back', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [row('m1', 'far away')], (s) => void (s.machine = 'studio'));
  await expect(held(app)).toContainText('far away');
  await expect(held(app).getByRole('button')).toHaveCount(0);
  await box(app).press('Escape');
  await app.waitForTimeout(300);
  expect(w.ops('cancel_send')).toEqual([]);
  await expect(held(app)).toHaveCount(1);
  holds(w, id, [row('m1', 'far away')], (s) => void Object.assign(s, { machine: 'studio', stopped_sends: ['m1'] }));
  await expect(held(app).locator('b')).toContainText('will not be pasted again');
  await expect(held(app).locator('b')).not.toContainText('Edit');
});

test('idle_reason: with no turn running and no reason given, the row waits for the input box, not for a turn', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [row('m1', 'why')]);
  await expect(held(app).locator('b')).toHaveText("Waiting for the agent's input box:");
  holds(w, id, [row('m1', 'why')], (s) => void (s.send_waits = { m1: 'turn' }));
  await expect(held(app).locator('b')).toHaveText('Waiting for the agent to finish its turn:');
});

test('waiting_message_looks: two rows, the tooltip by keyboard and the Undo line, light and dark @shots', async ({ app, core }) => {
  const dir = process.env.SHOTS ?? path.join(REPO, '.scratch/waiting-message');
  fs.mkdirSync(dir, { recursive: true });
  const w = await wire(app);
  const { id } = await start(app, core);
  await app.evaluate((i) => {
    localStorage.setItem('nunchiro.composer.queue.v1', JSON.stringify({ [i]: { rows: [{ id: 'r1', text: 'Then update the changelog' }], paused: true } }));
    window.dispatchEvent(new StorageEvent('storage', { key: 'nunchiro.composer.queue.v1' }));
  }, id);
  for (const scheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme: scheme });
    holds(w, id, [row('m1', 'Run the tests again and tell me which ones fail on a slow machine'), row(`d-${scheme}`, 'Also check the logs from last night', 2)]);
    await expect(held(app)).toHaveCount(2);
    await button(app, 'Edit', 1).focus();
    await app.keyboard.press('Tab');
    await expect(app.locator('#app-tip')).toContainText('Delete');
    await app.waitForTimeout(400); // the tooltip's fade
    await app.screenshot({ path: path.join(dir, `rows-tooltip-${scheme}.png`) });
    await app.keyboard.press('Enter');
    await expect(undoLine(app)).toBeVisible();
    holds(w, id, [row('m1', 'Run the tests again and tell me which ones fail on a slow machine')]);
    await expect(held(app)).toHaveCount(1);
    await expect(button(app, 'Delete')).toBeFocused();
    await app.waitForTimeout(400);
    await app.screenshot({ path: path.join(dir, `undo-${scheme}.png`) });
  }
});
