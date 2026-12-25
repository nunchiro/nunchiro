// The Edit and Delete icons of a waiting message: a row the core holds, the window's own list, and the first message held
// in the window. A real core and a fake agent; a filter on the window's socket stands in for the rows the fake cannot make
// and for the core's answer to `cancel_send` (said, refused, late or lost).
import fs from 'node:fs';
import path from 'node:path';
import type { BrowserContext, Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test } from './fixtures';

type Snap = { id: string; machine?: string; resumed_from?: string[]; completion_seq?: number; pending: unknown[]; send_log?: unknown[]; send_queue?: unknown[]; send_waits?: Record<string, string>; attention: Record<string, unknown> };
type Req = { op: string; [k: string]: unknown };
type Frame = { event?: string; sessions?: Snap[]; id?: number; request?: Req };
/** `cancel`: the core's answer to cancel_send. 'hold' keeps it for `release`; 'lose' drops the connection instead.
 *  `steer`: set to a list, it holds the replies to steer_now, each `m1` waiting in the core.
 *  `gone`: sessions the snapshot leaves out. `takes`: the agent takes every send (or refuses it with these words), and none reaches the fake. */
async function wire(app: Page) {
  const again = new Map<object, () => void>();
  const w = { edit: null as ((s: Snap) => void) | null, sent: [] as Req[], cancel: 'ok' as 'ok' | 'hold' | 'lose' | { err: string }, release: [] as (() => void)[], gone: new Set<string>(), takes: false as boolean | string, steer: null as (() => void)[] | null, again: () => again.forEach((f) => f()), ops: (op: string) => w.sent.filter((r) => r.op === op) };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = (typeof m === 'string' ? JSON.parse(m) : null) as Frame | null;
      if (msg?.request) w.sent.push(msg.request);
      if (w.steer && msg?.request?.op === 'steer_now') return void w.steer.push(() => ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'send', send: { id: 'm1', status: 'queued' } } } })));
      if (w.takes && ['send_text', 'send_keys', 'steer_now'].includes(msg?.request?.op ?? '')) return ws.send(JSON.stringify({ id: msg!.id, response: typeof w.takes === 'string' ? { Err: w.takes } : { Ok: { type: 'ack' } } }));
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
        copy.sessions = copy.sessions?.filter((s) => !w.gone.has(s.id));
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
const undo = (app: Page) => undoLine(app).getByRole('button').click();
const qrows = (app: Page) => app.locator('.composer .qrow');
const texts = (app: Page) => app.locator('.composer .qt');
const qhead = (app: Page) => app.locator('.composer .qhead');
const act = (app: Page, n: number, name: string) => qrows(app).nth(n).getByRole('button', { name: `${n + 1} ${name}`, exact: true });
/** Lines that say "Not sent", by their words. */
const notSent = (app: Page) => qrows(app).filter({ has: app.locator('.qkept') }).locator('.qt');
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
/** A second window on session `id`, with the same storage; `set` prepares its socket before it opens. */
async function second(context: BrowserContext, core: Core, id: string, set: (w: Awaited<ReturnType<typeof wire>>) => void) {
  const other = await context.newPage();
  const w = await wire(other);
  set(w);
  await other.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
    localStorage.setItem('nunchiro.firstrun.started', '1');
    localStorage.setItem('nunchiro.layout.strip-left-chat.v1', '1');
  }, core.boot());
  await openWindow(other);
  await tab(other, id).click();
  return { other, w };
}
// WebKit's Tab skips buttons, as Safari's does with "Tab to links" off; Alt+Tab stops at them.
const tabToButton = (app: Page) => app.keyboard.press(app.context().browser()?.browserType().name() === 'webkit' ? 'Alt+Tab' : 'Tab');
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
  await tabToButton(app);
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

test('delete_then_undo: the words go nowhere until Undo, which brings the message back as a line that is not sent', async ({ app, core }) => {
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
  await undo(app);
  await expect(notSent(app)).toHaveText(['waiting words']);
  expect(await qrows(app).getByRole('button').evaluateAll((els) => els.map((e) => e.getAttribute('aria-label')))).toEqual(['1 Edit', '1 Delete', '1 Send']);
  await expect(qhead(app)).toHaveText('Not sentNothing is sent automatically. Press the message you want to send.');
  await expect(box(app)).toHaveValue('my draft');
  await expect(held(app)).toHaveCount(0);
  expect(w.ops('cancel_send')).toHaveLength(1);
  nothingSent(w);
});

test('undo_goes_home: Undo pressed over another session brings the line back in its own', async ({ app, core }) => {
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
  await undo(app);
  await expect(box(app)).toHaveValue('beta draft');
  await expect(qrows(app)).toHaveCount(0);
  await tab(app, id).click();
  await expect(notSent(app)).toHaveText(['alpha words']);
  await expect(box(app)).toHaveValue('alpha draft');
  nothingSent(w);
});

test('undo_follows_the_session: after the session went on under a new id, Undo brings the line back there', async ({ app, core }) => {
  const w = await wire(app);
  const { id, project } = await start(app, core);
  const next = core.agent(project, 'beta', 'x');
  await expect(tab(app, next.id)).toBeVisible();
  holds(w, id, [row('m1', 'alpha words')]);
  await button(app, 'Delete').click();
  await expect(undoLine(app)).toBeVisible();
  w.gone.add(id);
  w.edit = (s) => void (s.id === next.id && (s.resumed_from = [id]));
  w.again();
  await expect(tab(app, id)).toHaveCount(0);
  await tab(app, next.id).click();
  await box(app).fill('beta draft');
  await undo(app);
  await expect(notSent(app)).toHaveText(['alpha words']);
  await expect(box(app)).toHaveValue('beta draft');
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
/** The window shows that a turn runs. Before that a waiting row, or a typed message, goes out at once, as at rest. */
const busy = (app: Page) => expect(app.locator('.shead')).toContainText('working');
/** The window's own list of session `id`. A row that waits for a turn is put in only once the window shows that turn. */
const seedList = async (app: Page, id: string, rows: { sent?: object; kept?: boolean; [k: string]: unknown }[], paused?: boolean) => {
  if (!paused && rows.some((r) => !r.sent && !r.kept)) await busy(app);
  await app.evaluate(([key, i, q]) => {
    localStorage.setItem(key, JSON.stringify({ [i]: JSON.parse(q) }));
    window.dispatchEvent(new StorageEvent('storage', { key }));
  }, [LIST, id, JSON.stringify({ rows, paused })] as const);
};
const readList = (app: Page, id: string) => app.evaluate(([key, i]) => JSON.parse(localStorage.getItem(key) ?? '{}')[i] as { rows: { id: string; text: string; sent?: object; kept?: boolean }[]; paused?: boolean } | undefined, [LIST, id] as const);
const steered = () => ({ id: 'r1', text: 'steered words', sent: { send: 'm1', seq: 0, at: Date.now(), base: 0 } });
const working = (s: Snap) => void (s.attention = { ...s.attention, working: true });
/** The core took `m1` back; a turn still runs, so the list waits by itself. */
const canceled = (id: string) => (s: Snap) => void (s.id === id && ((s.send_queue = []), (s.send_log = [{ ...row('m1', 'steered words'), status: 'canceled' }]), working(s)));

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
  holds(w, id, [row('m1', 'steered words')], working);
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
  holds(w, id, [row('m1', 'steered words')], working);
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
  await expect(texts(app)).toHaveText(['next one']);
  await app.waitForTimeout(1500);
  expect((await readList(app, id))?.paused).toBeFalsy();
  nothingSent(w);
});

for (const first of ['cancel', 'send'])
  test(`late_send_reply_${first}_first: Delete pressed before Send now has its reply leaves no copy, and Undo brings one line`, async ({ app, core }) => {
    const w = await wire(app);
    const { id } = await start(app, core);
    holds(w, id, [], working);
    await seedList(app, id, [{ id: 'r1', text: 'steered words' }, { id: 'r2', text: 'next one' }]);
    w.steer = [];
    await act(app, 0, 'Send now').click();
    await expect.poll(() => w.steer!.length).toBe(1);
    holds(w, id, [row('m1', 'steered words')], working); // the snapshot is quicker than the reply
    w.cancel = 'hold';
    await button(app, 'Delete').click();
    await expect.poll(() => w.release.length).toBe(1);
    const [one, two] = first === 'cancel' ? [w.release[0], w.steer[0]] : [w.steer[0], w.release[0]];
    one();
    await app.waitForTimeout(300);
    w.edit = canceled(id);
    w.again();
    await app.waitForTimeout(300);
    two();
    await expect(texts(app)).toHaveText(['next one']);
    await app.waitForTimeout(2500); // longer than one look at the transcript
    await expect(texts(app)).toHaveText(['next one']);
    expect((await readList(app, id))?.paused).toBeFalsy();
    await undo(app);
    await expect(texts(app)).toHaveText(['steered words', 'next one']);
    await expect(notSent(app)).toHaveText(['steered words']);
  });

test('sent_line_leaves_with_no_news: the agent has it and rests, and no other snapshot comes; one timer looks again', async ({ app, core }) => {
  await app.addInitScript(() => {
    const [set, clear] = [window.setTimeout.bind(window), window.clearTimeout.bind(window)];
    const open = ((window as unknown as { __looks: Set<number> }).__looks = new Set<number>());
    window.setTimeout = ((f: () => void, ms?: number, ...rest: unknown[]) => {
      const n = set(() => (open.delete(n), f()), ms, ...rest) as unknown as number;
      if (ms && ms > 500 && ms < 1200) open.add(n);
      return n;
    }) as typeof window.setTimeout;
    window.clearTimeout = ((n?: number) => (open.delete(n!), clear(n))) as typeof window.clearTimeout;
  });
  const w = await wire(app);
  const { id } = await start(app, core);
  const log = [{ ...row('m1', 'steered words'), status: 'delivered' }];
  let n = 0;
  w.edit = (s) => void (s.id === id && Object.assign(s, { send_log: log, send_queue: [], attention: { ...s.attention, working: true }, completion_seq: n }));
  await seedList(app, id, [{ ...steered(), sent: { send: 'm1', seq: 0, at: Date.now() - 9_000, base: 0 } }]);
  await expect(qrows(app)).toHaveCount(1);
  for (n = 1; n <= 40; n++) w.again();
  await app.waitForTimeout(200);
  expect(await app.evaluate(() => (window as unknown as { __looks: Set<number> }).__looks.size)).toBeLessThan(10);
  w.edit = (s) => void (s.id === id && Object.assign(s, { send_log: log, send_queue: [], completion_seq: 41 }));
  w.again();
  await expect(qrows(app)).toHaveCount(0, { timeout: 12_000 });
  nothingSent(w);
});

test('delete_skips_a_disabled_neighbour: the keyboard goes to the next Delete that works, else to the box', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [], working);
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
  await tabToButton(app);
  await expect(app.locator('#app-tip')).toContainText('Delete');
  await app.keyboard.press('Enter');
  await expect(app.locator('.composer .qt')).toHaveText(['two']);
  await expect(rows.first().getByRole('button', { name: '1 Delete' })).toBeFocused(); // the keyboard keeps its place
  await box(app).fill('my draft');
  await undo(app);
  await expect(texts(app)).toHaveText(['one', 'two']); // its old place
  await expect(notSent(app)).toHaveText(['one']);
  await expect(box(app)).toHaveValue('my draft');
  nothingSent(w);
});

/** A turn as the snapshot tells it: `end` finishes it, `begin` starts the next. */
const turns = (w: Awaited<ReturnType<typeof wire>>, id: string) => {
  const now = { working: true, seq: 1 };
  w.edit = (s) => {
    if (s.id !== id) return;
    s.completion_seq = now.seq;
    s.attention = { ...s.attention, working: now.working };
  };
  const say = (working: boolean, seq: number) => (Object.assign(now, { working, seq }), w.again());
  return { begin: () => say(true, now.seq), end: () => say(false, now.seq + 1) };
};
const sentTexts = (w: Awaited<ReturnType<typeof wire>>) => w.ops('send_text').map((r) => String(r.text).replace(/\x1b\[20[01]~/g, ''));

test('the_others_go_on: with one of three brought back, the two others go out in their order and the line stays', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  w.takes = true;
  const turn = turns(w, id);
  turn.begin();
  await seedList(app, id, [{ id: 'a', text: 'one' }, { id: 'b', text: 'two' }, { id: 'c', text: 'three' }]);
  await act(app, 1, 'Delete').click();
  await expect(texts(app)).toHaveText(['one', 'three']);
  await undo(app);
  await expect(texts(app)).toHaveText(['one', 'two', 'three']);
  await expect(notSent(app)).toHaveText(['two']);
  await expect(qhead(app)).toContainText('2 queued');
  turn.end();
  await expect.poll(() => sentTexts(w)).toEqual(['one']);
  turn.begin();
  turn.end();
  await expect.poll(() => sentTexts(w)).toEqual(['one', 'three']);
  turn.begin();
  turn.end();
  await app.waitForTimeout(700);
  expect(sentTexts(w)).toEqual(['one', 'three']);
  await expect(notSent(app)).toHaveText(['two']);
  await expect(qhead(app)).not.toContainText('queued');
});

for (const name of ['Edit', 'Delete'])
  test(`other_window_sees_it_first_${name.toLowerCase()}: a copy that another window made plain before the answer came goes all the same`, async ({ app, core, context }) => {
    const w = await wire(app);
    const { id } = await start(app, core);
    holds(w, id, [row('m1', 'steered words')], working);
    await seedList(app, id, [{ id: 'r0', text: 'first one' }, steered(), { id: 'r2', text: 'next one' }]);
    const { other, w: w2 } = await second(context, core, id, (w2) => holds(w2, id, [row('m1', 'steered words')], working));
    try {
      await expect(other.locator('.composer .qsent')).toHaveCount(1);
      w.cancel = 'hold';
      await button(app, name).click();
      await expect.poll(() => w.release.length).toBe(1);
      w2.edit = canceled(id);
      w2.again();
      await expect(app.locator('.composer .qsent')).toHaveCount(0, { timeout: 10_000 }); // the other window took the mark away
      await expect(texts(app)).toHaveText(['first one', 'steered words', 'next one']);
      w.edit = canceled(id);
      w.again();
      w.release[0]();
      await expect(texts(app)).toHaveText(['first one', 'next one']);
      if (name === 'Edit') await expect(box(app)).toHaveValue('steered words');
      else {
        await undo(app);
        await expect(texts(app)).toHaveText(['first one', 'steered words', 'next one']);
        await expect(notSent(app)).toHaveText(['steered words']);
      }
      nothingSent(w);
      nothingSent(w2);
    } finally {
      await other.close();
    }
  });

test("undo_of_a_held_row_keeps_its_place: the window's copy stood between two others, and stands there again", async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [row('m1', 'steered words')], working);
  await seedList(app, id, [{ id: 'a', text: 'one' }, steered(), { id: 'c', text: 'three' }]);
  await button(app, 'Delete').click();
  w.edit = canceled(id);
  w.again();
  await expect(texts(app)).toHaveText(['one', 'three']);
  await undo(app);
  await expect(texts(app)).toHaveText(['one', 'steered words', 'three']);
  await expect(notSent(app)).toHaveText(['steered words']);
  expect((await readList(app, id))?.rows.map((r) => r.id)).toEqual(['a', 'r1', 'c']); // the same line, not a new one
  nothingSent(w);
});

// The window deletes the line at `mine`, then the second window the first line left; the second undoes, then the window.
for (const [mine, left] of [[1, ['A', 'C']], [0, ['B', 'C']]] as const)
  test(`two_windows_undo_${mine ? 'the_line_before' : 'the_line_after'}: two lines deleted in two windows come back in the old order`, async ({ app, core, context }) => {
    const w = await wire(app);
    const { id } = await start(app, core);
    turns(w, id).begin();
    await seedList(app, id, [{ id: 'a', text: 'A' }, { id: 'b', text: 'B' }, { id: 'c', text: 'C' }]);
    const { other } = await second(context, core, id, (w2) => turns(w2, id).begin());
    try {
      await expect(texts(other)).toHaveText(['A', 'B', 'C']);
      await act(app, mine, 'Delete').click();
      await expect(texts(other)).toHaveText([...left]);
      await act(other, 0, 'Delete').click();
      await expect(texts(app)).toHaveText(['C']);
      const [one, two] = mine ? [other, app] : [app, other];
      await undo(one);
      await expect(texts(two)).toHaveText(['A', 'C']);
      await undo(two);
      await expect(texts(app)).toHaveText(['A', 'B', 'C']);
      await expect(texts(other)).toHaveText(['A', 'B', 'C']);
      await expect(notSent(app)).toHaveText(['A', 'B']);
      nothingSent(w);
    } finally {
      await other.close();
    }
  });

test('never_by_itself: a line that came back is not sent by a finished turn, a reload, a second window or a model switch', async ({ app, core, context }) => {
  const w = await wire(app);
  const { id, project } = await start(app, core);
  const next = core.agent(project, 'beta', 'x');
  await expect(tab(app, next.id)).toBeVisible();
  w.takes = true;
  const turn = turns(w, id);
  turn.begin();
  await seedList(app, id, [{ id: 'a', text: 'only one' }]);
  await act(app, 0, 'Delete').click();
  await undo(app);
  await expect(notSent(app)).toHaveText(['only one']);
  turn.end();
  await app.waitForTimeout(700);
  await box(app).press('Control+Enter'); // an empty box sends the row that waits; this one does not wait
  await app.reload();
  await tab(app, id).click();
  await expect(notSent(app)).toHaveText(['only one']);
  const { other, w: w2 } = await second(context, core, id, (w2) => (w2.takes = true));
  try {
    await expect(notSent(other)).toHaveText(['only one']);
    await other.waitForTimeout(700);
    nothingSent(w2);
  } finally {
    await other.close();
  }
  w.gone.add(id);
  w.edit = (s) => void (s.id === next.id && (s.resumed_from = [id]));
  w.again();
  await tab(app, next.id).click();
  await expect(notSent(app)).toHaveText(['only one']);
  await app.waitForTimeout(700);
  nothingSent(w);
});

test('send_sends_it_once: a deleted line that came back goes at a double press on Send, at rest and into a running turn, and never before it', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  w.takes = true;
  const turn = turns(w, id);
  const comesBack = async (text: string) => {
    turn.begin();
    await seedList(app, id, [{ id: text, text }]);
    await act(app, 0, 'Delete').click();
    await expect(qrows(app)).toHaveCount(0);
    await undo(app);
    await expect(notSent(app)).toHaveText([text]);
  };
  await comesBack('press me');
  turn.end();
  await expect(act(app, 0, 'Send')).toBeEnabled();
  await app.waitForTimeout(700);
  nothingSent(w); // the turn ended, and it waits for the press
  await act(app, 0, 'Send').dblclick();
  await expect(qrows(app)).toHaveCount(0);
  await expect.poll(() => sentTexts(w)).toEqual(['press me']);
  await comesBack('now please');
  await app.waitForTimeout(700);
  expect(w.ops('steer_now')).toEqual([]);
  await act(app, 0, 'Send now').dblclick();
  await expect.poll(() => w.ops('steer_now').map((r) => r.text)).toEqual(['now please']);
  await expect(qrows(app)).toHaveCount(0);
  turn.end();
  turn.begin();
  turn.end();
  await app.waitForTimeout(700);
  expect(sentTexts(w)).toEqual(['press me']);
  expect(w.ops('steer_now')).toHaveLength(1);
});

const REFUSED = 'model switch in progress';
/** The press on line `n` is refused and changes nothing in the list; what waits behind it is not sent then either. */
const refusedSend = async (app: Page, w: Awaited<ReturnType<typeof wire>>, id: string, n: number, name: string) => {
  const before = await readList(app, id);
  const op = name === 'Send' ? 'send_text' : 'steer_now';
  const asked = w.ops(op).length;
  w.takes = REFUSED;
  await act(app, n, name).click();
  await expect(app.locator('.status')).toContainText('Not sent');
  w.takes = true;
  w.again();
  await app.waitForTimeout(700);
  expect(w.ops(op).slice(asked).map((r) => String(r.text).replace(/\x1b\[20[01]~/g, ''))).toEqual([before!.rows[n].text]);
  expect(await readList(app, id)).toEqual(before);
};

test('refused_send_keeps_the_mark: the line is there again, not sent, and the rows behind it wait for the turn that runs, then go', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  w.takes = true;
  const turn = turns(w, id);
  turn.begin();
  await seedList(app, id, [{ id: 'a', text: 'first' }, { id: 'b', text: 'came back', kept: true }, { id: 'c', text: 'next one' }]);
  turn.end();
  await expect.poll(() => sentTexts(w)).toEqual(['first']); // its turn has not begun in this window yet
  await expect.poll(() => w.ops('send_keys').length).toBe(1); // its Enter too: only the next press is refused
  await expect(texts(app)).toHaveText(['came back', 'next one']);
  await refusedSend(app, w, id, 0, 'Send');
  await expect(notSent(app)).toHaveText(['came back']);
  await expect(qhead(app)).toContainText('1 queued');
  turn.begin();
  await busy(app);
  await box(app).fill('typed later');
  await box(app).press('Enter');
  await expect(texts(app)).toHaveText(['came back', 'next one', 'typed later']);
  turn.end();
  await expect.poll(() => sentTexts(w)).toEqual(['first', 'came back', 'next one']);
  turn.begin();
  turn.end();
  await expect.poll(() => sentTexts(w)).toEqual(['first', 'came back', 'next one', 'typed later']);
  await expect(notSent(app)).toHaveText(['came back']);
});

test('refused_send_in_a_stopped_list: it leaves no wait of its own behind, and the line keeps its place', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  w.takes = true;
  turns(w, id).end();
  await seedList(app, id, [{ id: 'a', text: 'one' }, { id: 'b', text: 'came back', kept: true }, { id: 'c', text: 'three' }], true);
  await refusedSend(app, w, id, 1, 'Send');
  await expect(texts(app)).toHaveText(['one', 'came back', 'three']);
});

for (const how of ['Send', 'Send now'])
  test(`refused_${how === 'Send' ? 'send' : 'send_now'}_beside_a_send_now: a line on its way is not sent a second time`, async ({ app, core }) => {
    const w = await wire(app);
    const { id } = await start(app, core);
    const turn = turns(w, id);
    turn.begin();
    await seedList(app, id, [{ id: 'a', text: 'came back', kept: true }, { id: 'b', text: 'on its way' }]);
    const replies: (() => void)[] = (w.steer = []);
    await act(app, 1, 'Send now').click();
    await expect.poll(() => replies.length).toBe(1);
    w.steer = null;
    if (how === 'Send') turn.end();
    await refusedSend(app, w, id, 0, how);
    if (how === 'Send now') turn.end();
    await app.waitForTimeout(700);
    expect(sentTexts(w)).toEqual(how === 'Send' ? ['came back'] : []);
    expect(w.ops('steer_now').filter((r) => r.text === 'on its way')).toHaveLength(1);
    await expect(texts(app)).toHaveText(['came back', 'on its way']);
  });

test('canceled_send_keeps_the_mark: a line sent into the turn and taken back is not sent again, and the others wait for no press', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  w.edit = canceled(id);
  w.again();
  await seedList(app, id, [{ ...steered(), kept: true }, { id: 'r2', text: 'next one' }]);
  await expect(notSent(app)).toHaveText(['steered words'], { timeout: 10_000 });
  await expect(texts(app)).toHaveText(['steered words', 'next one']);
  await expect(qhead(app)).toContainText('1 queued');
  nothingSent(w);
});

test('a_stop_ends_with_its_rows: a line that came back does not hold what is typed after the stopped rows left', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  w.takes = true;
  const turn = turns(w, id);
  turn.begin();
  await seedList(app, id, [{ id: 'a', text: 'one' }, { id: 'b', text: 'two' }], true);
  await act(app, 0, 'Delete').click();
  await undo(app);
  await expect(qhead(app)).toContainText('Stopped');
  await act(app, 1, 'Delete').click();
  await expect(texts(app)).toHaveText(['one']);
  await expect(qhead(app)).toContainText('Not sent');
  await box(app).fill('typed later');
  await box(app).press('Enter');
  await expect(qhead(app)).toContainText('1 queued');
  turn.end();
  await expect.poll(() => sentTexts(w)).toEqual(['typed later']);
  await expect(notSent(app)).toHaveText(['one']);
});

test('typing_goes_past_it: at rest a typed message goes out at once, as with no list', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  w.takes = true;
  turns(w, id).end();
  await seedList(app, id, [{ id: 'a', text: 'came back', kept: true }]);
  await expect(notSent(app)).toHaveText(['came back']);
  await box(app).pressSequentially('look in /tmp/there');
  await box(app).press('Enter');
  await expect.poll(() => sentTexts(w)).toEqual(['look in /tmp/there']);
  expect(w.ops('folder_offer')).toHaveLength(1); // a message that waited in the list makes no folder offer
  await expect(notSent(app)).toHaveText(['came back']);
});

test('ended_session_takes_it_along: the line goes to the draft with the rows that waited, in order', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  turns(w, id).begin();
  await seedList(app, id, [{ id: 'a', text: 'one' }, { id: 'b', text: 'two' }]);
  await act(app, 0, 'Delete').click();
  await undo(app);
  await expect(texts(app)).toHaveText(['one', 'two']);
  core.cli('session', 'close', id);
  await expect.poll(() => app.evaluate((i) => JSON.parse(localStorage.getItem('nunchiro.composer.drafts.v1') ?? '{}')[i], id)).toBe('one\ntwo');
  expect(await readList(app, id)).toBeUndefined();
  nothingSent(w);
});

test('undo_that_storage_refuses: the note says so and copies the words; the box is left alone', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  holds(w, id, [row('m1', 'waiting words')]);
  await box(app).fill('my draft');
  await button(app, 'Delete').click();
  await expect(undoLine(app)).toBeVisible();
  await app.evaluate((k) => {
    const copied: string[] = ((window as unknown as { __copied: string[] }).__copied = []);
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (s: string) => void copied.push(s) } });
    const real = Storage.prototype.setItem;
    Storage.prototype.setItem = function (key: string, value: string) {
      if (key === k) throw new DOMException('full', 'QuotaExceededError');
      real.call(this, key, value);
    };
  }, LIST);
  await undo(app);
  await expect(app.locator('.status')).toContainText('not back in the list');
  await app.locator('.status').getByRole('button', { name: 'Copy its words', exact: true }).click();
  await expect.poll(() => app.evaluate(() => (window as unknown as { __copied: string[] }).__copied)).toEqual(['waiting words']);
  await expect(box(app)).toHaveValue('my draft');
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
  await expect(held(app).locator('b')).toContainText('It will not be sent again by itself');
  await expect(held(app).locator('b')).not.toContainText('Edit');
});

test('stopped_row_keeps_its_own_text: no other reason promises a later delivery on it, nor on its copy in the list or on a brief', async ({ app, core }) => {
  const w = await wire(app);
  const { id } = await start(app, core);
  const own = 'It is not certain that the agent got this message. It will not be sent again by itself';
  const ask = { id: 'q1', session_id: id, scope: 'main', kind: 'permission', text: 'Bash ls', choices: [], observed_at: 1, actionable: true };
  const reasons: [string, (s: Snap) => void][] = [
    ['stuck', (s) => void (s.attention.stuck = true)],
    ...['stopping', 'stop_slow', 'terminal_text', 'switch', 'turn'].map((why): [string, (s: Snap) => void] => [why, (s) => void (s.send_waits = { m1: why })]),
    ['a card', (s) => void (s.pending = [ask])],
    ['a start', (s) => void Object.assign(s, { start_held: true })],
  ];
  const brief = 'You are Lead, a teammate of this user in Nunchiro. This is a standing role.\n## Your job\nLead.';
  for (const [why, set] of reasons)
    for (const [content, machine, text] of [['words', undefined, `${own}. Edit puts it back in the box:`], ['words', 'studio', `${own}:`], [brief, undefined, `${own}:`]] as const) {
      holds(w, id, [row('m1', content)], (s) => (Object.assign(s, { stopped_sends: ['m1'], machine }), set(s)));
      await expect.soft(held(app).locator('b'), `${why}, ${machine ?? 'here'}, ${content.slice(0, 7)}`).toHaveText(text, { timeout: 1500 });
    }
  holds(w, id, [row('m1', 'steered words')], (s) => (Object.assign(s, { stopped_sends: ['m1'] }), working(s)));
  await seedList(app, id, [steered()]);
  await expect(app.locator('.composer .qsent')).toHaveText('Stopped');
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
    await tabToButton(app);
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
    await undo(app);
    await expect(notSent(app)).toHaveText(['Also check the logs from last night']);
    await app.waitForTimeout(400);
    await app.screenshot({ path: path.join(dir, `not-sent-${scheme}.png`) });
    await act(app, 0, 'Delete').click(); // the next scheme starts without it
    await expect(notSent(app)).toHaveCount(0);
  }
});
