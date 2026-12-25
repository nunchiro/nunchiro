// Breaker tests: keys typed into a terminal of another Mac go one text at a time, and an unknown end of one text is told
// and never repeated. The rows of the other Mac, and every answer to a key, come from this file; the rest is the real core.
import type { Page, WebSocketRoute } from '@playwright/test';
import { type Core, expect, openSessionFromPalette, openWindow, test } from './fixtures';

const LOST = 'The last keys may not have arrived.';
const LIMIT = 64 * 1024; // pty.rs INPUT_BYTES
const TIMED_OUT = 'machine macbook: SSH command timed out after 6000 ms';
const FAR = ['remote-1', 'remote-2'];
type Sent = { id: number; session: string; text: string; answered: boolean };

/** The window with two shells of another Mac. A key's text is kept unanswered until the test answers it. */
async function open(app: Page, core: Core) {
  const local = core.shell(core.project('local'), 'alpha').id as string;
  const sent: Sent[] = [];
  let link: WebSocketRoute | null = null;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    link = ws;
    const server = ws.connectToServer();
    const ok = (id: number, value: object) => ws.send(JSON.stringify({ id, response: { Ok: value } }));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const r = msg.request as { op: string; id?: string; text?: string; keys?: string[]; label?: string } | undefined;
      if (r?.op === 'machine_status' && !r.label) return ok(msg.id, { type: 'machines', machines: [{ machine: 'macbook', channel: { state: 'up' } }], local: { label: 'This Mac', active_workers: 0, max_workers: null } });
      if (r?.id && /^(send_text|send_keys|agent_keys)$/.test(r.op) && [...FAR, local].includes(r.id))
        return void sent.push({ id: msg.id, session: r.id, text: r.text ?? (r.keys ?? []).join(), answered: false });
      if (FAR.includes(msg.ack)) return;
      if (FAR.includes(msg.watch)) {
        ok(msg.id, { type: 'ack' });
        const start = msg.after ?? 0;
        const data = Buffer.from(start ? '' : msg.watch + '$ ');
        const head = Buffer.from(JSON.stringify({ session: msg.watch, start, end: start + data.length, truncated: false, replay: true }));
        const size = Buffer.alloc(4);
        size.writeUInt32BE(head.length);
        return ws.send(Buffer.concat([size, head, data]));
      }
      if (FAR.includes(msg.unwatch) || FAR.includes(r?.id ?? '')) return ok(msg.id, { type: 'ack' });
      server.send(raw);
    });
    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (msg?.event !== 'snapshot') return ws.send(raw);
      const far = FAR.map((id) => ({ ...msg.sessions[0], id, kind: 'shell', state: 'running', project: '/srv/app', cwd: '/srv/app', label: id, machine: 'macbook', pending: [] }));
      ws.send(JSON.stringify({ ...msg, sessions: [...msg.sessions, ...far] }));
    });
  });
  await openWindow(app);
  const texts = (session: string) => sent.filter((s) => s.session === session).map((s) => s.text);
  const answer = (session: string, response: object = { Ok: { type: 'ack' } }, code?: string) => {
    const open = sent.filter((s) => s.session === session && !s.answered);
    expect(open, 'one text of a terminal is on its way').toHaveLength(1);
    open[0].answered = true;
    link!.send(JSON.stringify({ id: open[0].id, response, ...(code ? { refusal: { code, params: {} } } : {}) }));
  };
  const show = async (session: string) => {
    await openSessionFromPalette(app, session);
    if (FAR.includes(session)) await expect(app.locator(`.term[data-session="${session}"] .xterm-rows`)).toContainText(session);
    await app.locator(`.term[data-session="${session}"]`).click();
  };
  return { local, sent, texts, answer, show, drop: () => link!.close() };
}
/** Time for a text that must not go to go all the same. */
const settle = (app: Page) => app.waitForTimeout(400);
const paste = (app: Page, session: string, text: string) =>
  app.locator(`.term[data-session="${session}"] textarea`).evaluate((el, value) => {
    const data = new DataTransfer();
    data.setData('text/plain', value);
    el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
  }, text);

test('keys_breaker: keys typed while one text is on its way go as one next text, the prefix pressed twice in its place among them', async ({ app, core }) => {
  const { texts, answer, show } = await open(app, core);
  await show('remote-1');
  await app.keyboard.type('a');
  await expect.poll(() => texts('remote-1')).toEqual(['a']);
  await app.keyboard.type('b');
  await app.keyboard.press('Control+Space');
  await app.keyboard.press('Control+Space');
  await expect(app.locator('.prefix-armed')).toHaveCount(0);
  await app.keyboard.type('c');
  await app.keyboard.press('Enter');
  await settle(app);
  expect(texts('remote-1')).toEqual(['a']);
  answer('remote-1');
  await expect.poll(() => texts('remote-1')).toEqual(['a', 'b\0c\r']);
  await app.keyboard.type('d'); // typed while the second text, not the first, is on its way
  await settle(app);
  expect(texts('remote-1')).toHaveLength(2);
  answer('remote-1');
  await expect.poll(() => texts('remote-1')).toEqual(['a', 'b\0c\r', 'd']);
  await expect(app.getByText(LOST)).toHaveCount(0);
});

test('keys_breaker: waiting pastes are never joined over 64 KiB, counted in bytes and not in characters', async ({ app, core }) => {
  const { texts, answer, show } = await open(app, core);
  await show('remote-1');
  const [p, q, r] = ['가', '나', '다'].map((c) => c.repeat(10_000)); // 30,000 bytes each, 10,000 characters
  await app.keyboard.type('a');
  await expect.poll(() => texts('remote-1')).toEqual(['a']);
  await paste(app, 'remote-1', p);
  await app.keyboard.type('b');
  await paste(app, 'remote-1', q);
  await paste(app, 'remote-1', r);
  await settle(app);
  const all = 'a' + p + 'b' + q + r;
  for (let n = 1; texts('remote-1').join('').length < all.length; n++) {
    expect(texts('remote-1')).toHaveLength(n);
    answer('remote-1');
    await expect.poll(() => texts('remote-1').length).toBe(n + 1);
  }
  expect(texts('remote-1').join('') === all, 'every byte once, in order').toBe(true);
  expect(texts('remote-1').map((t) => Buffer.byteLength(t)).filter((n) => n > LIMIT)).toEqual([]);
  expect(texts('remote-1')).toHaveLength(3);
});

// `uncertain:` carries a code, but it says that the write may have landed: it is no clear refusal.
for (const [name, error, code] of [
  ['a timeout', TIMED_OUT, undefined],
  ['the code uncertain', 'uncertain: the send may have gone in; it is not retyped', 'uncertain'],
] as const)
  test(`keys_breaker: after ${name} the waiting keys are dropped, the terminal says so, and only a new key goes`, async ({ app, core }) => {
    const { texts, answer, show } = await open(app, core);
    await show('remote-1');
    await app.keyboard.type('a');
    await expect.poll(() => texts('remote-1')).toEqual(['a']);
    await app.keyboard.type('bc');
    await settle(app);
    answer('remote-1', { Err: error }, code);
    await expect(app.getByText(LOST)).toBeVisible();
    await settle(app);
    expect(texts('remote-1')).toEqual(['a']);
    await app.keyboard.type('d');
    await expect.poll(() => texts('remote-1')).toEqual(['a', 'd']);
    answer('remote-1');
    await app.keyboard.type('e');
    await expect.poll(() => texts('remote-1')).toEqual(['a', 'd', 'e']);
  });

test('keys_breaker: a clear refusal shows no message, repeats nothing and does not block the next key', async ({ app, core }) => {
  const { sent, texts, answer, show } = await open(app, core);
  await show('remote-1');
  await app.keyboard.type('a');
  await expect.poll(() => texts('remote-1')).toEqual(['a']);
  await app.keyboard.type('b');
  await settle(app);
  expect(texts('remote-1')).toEqual(['a']);
  answer('remote-1', { Err: 'session_not_found: session not found' }, 'session_not_found');
  await settle(app);
  await expect(app.getByText(LOST)).toHaveCount(0);
  await app.keyboard.type('c');
  // The task leaves open whether the waiting b still goes.
  await expect
    .poll(() => {
      if (!texts('remote-1').at(-1)!.endsWith('c') && sent.some((s) => !s.answered)) answer('remote-1');
      return texts('remote-1').join('');
    })
    .toMatch(/^ab?c$/);
  await expect(app.getByText(LOST)).toHaveCount(0);
});

test('keys_breaker: the core goes away with a text on its way: told once connected again, nothing repeated', async ({ app, core }) => {
  const { sent, texts, show, drop } = await open(app, core);
  await show('remote-1');
  await app.keyboard.type('a');
  await expect.poll(() => texts('remote-1')).toEqual(['a']);
  await app.keyboard.type('b');
  await settle(app);
  await drop();
  sent[0].answered = true; // its answer never comes
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toHaveCount(0);
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await expect(app.getByText(LOST)).toBeVisible();
  await settle(app);
  expect(texts('remote-1')).toEqual(['a']);
  await app.locator('.term[data-session="remote-1"]').click();
  await app.keyboard.type('c');
  await expect.poll(() => texts('remote-1')).toEqual(['a', 'c']);
});

test('keys_breaker: another terminal is not held up, and a tab left and opened again keeps its one text and its waiting keys', async ({ app, core }) => {
  const { texts, answer, show } = await open(app, core);
  await show('remote-1');
  await app.keyboard.type('a');
  await expect.poll(() => texts('remote-1')).toEqual(['a']);
  await app.keyboard.type('b');
  await show('remote-2');
  await app.keyboard.type('z');
  await expect.poll(() => texts('remote-2')).toEqual(['z']);
  await show('remote-1');
  await app.keyboard.type('c');
  await settle(app);
  expect(texts('remote-1')).toEqual(['a']);
  answer('remote-1');
  await expect.poll(() => texts('remote-1')).toEqual(['a', 'bc']);
  expect(texts('remote-2')).toEqual(['z']);
});

test('keys_breaker: a local terminal sends each key at once, and a failed one shows no message', async ({ app, core }) => {
  const { local, sent, texts, answer, show } = await open(app, core);
  await show(local);
  await app.keyboard.type('xyz');
  await expect.poll(() => texts(local)).toEqual(['x', 'y', 'z']);
  for (const s of sent.slice(0, 2)) s.answered = true;
  answer(local, { Err: TIMED_OUT });
  await settle(app);
  await expect(app.getByText(LOST)).toHaveCount(0);
});
