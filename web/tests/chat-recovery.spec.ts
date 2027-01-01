// A fake chat core behind the window's still-open socket. The fixture supplies session snapshots only.
import type { Page, WebSocketRoute } from '@playwright/test';
import { expect, test, openChat } from './fixtures/chat/harness';
import { openWindow } from './fixtures';

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    localStorage.setItem('nunchiro.firstrun.started', '1');
    Math.random = () => 1; // deterministic upper edge of retry jitter
  });
});

// Read the installed page clock, leaving time for the pause command to reach the browser.
async function pauseClock(page: Page) {
  await page.clock.install();
  await page.clock.pauseAt(await page.evaluate(() => Date.now() + 5000));
}

async function chatWire(app: Page, session: string, remote = true, otherRemote?: string) {
  const w = {
    error: null as string | null,
    reads: 0,
    hold: false,
    replies: [] as (() => void)[],
    writes: [] as unknown[],
    socket: null as WebSocketRoute | null,
    fail(error: string) {
      w.error = error;
      w.socket!.send(JSON.stringify({ event: 'chat_error', session, error }));
    },
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const f = JSON.parse(String(raw));
      if (f.chat === session) {
        w.socket = ws;
        w.reads++;
        const page = { schema_version: 1, generation: 1, events: [{ schema_version: 1, cursor: 1, data: { kind: 'message', role: 'assistant', text: 'Recovered conversation' } }], before: null, end: 1, banner: null, skipped: 0 };
        const reply = () => ws.send(JSON.stringify({ id: f.id, response: w.error ? { Err: w.error } : { Ok: { type: 'chat_page', session, page } } }));
        if (w.hold) w.replies.push(reply);
        else reply();
        return;
      }
      if (['send_text', 'send_keys', 'steer_now', 'agent_prompt', 'agent_send'].includes(f.request?.op)) {
        w.writes.push(f.request);
        ws.send(JSON.stringify({ id: f.id, response: { Ok: { type: 'ack' } } }));
        return;
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      if (typeof raw !== 'string') return ws.send(raw);
      const f = JSON.parse(raw);
      for (const s of f.sessions ?? []) if (s.id === session || s.id === otherRemote) {
        if (remote) s.machine = 'macbook';
        // This mock is an established working turn, independent of the fixture agent's startup gate.
        s.starting = false;
        s.attention = { ...s.attention, working: true };
      }
      ws.send(JSON.stringify(f));
    });
  });
  return w;
}

for (const error of ['core is stopping; request not served', 'core_quitting: core is quitting; request not served']) {
  test(`chat recovery: ${error} backs off until a page without touching draft or queue`, async ({ page: app, chatCore }) => {
    const s = chatCore.chat();
    const w = await chatWire(app, s.id);
    await openChat(app, s.id);
    await expect(app.getByText('Recovered conversation', { exact: true })).toBeVisible();
    const chat = app.locator(`.chat[data-session="${s.id}"]`);
    const chatNode = (await chat.elementHandle())!;
    const box = app.locator('.composer textarea');
    await expect(app.locator('.composer .send')).toHaveAccessibleName('Stop');
    await box.fill('Waiting once');
    await box.press('Enter');
    await expect(app.locator('.composer .qt')).toHaveText('Waiting once');
    expect(w.writes, 'setting up a waiting row must send no words').toEqual([]);
    await box.fill('Unsent draft');
    const queue = await app.evaluate(() => localStorage.getItem('nunchiro.composer.queue.v1'));
    await pauseClock(app);
    const initial = w.reads;
    w.fail(error);
    await expect(app.locator('.chaterr')).toBeVisible();
    let count = initial;
    for (const delay of [1000, 2000, 4000, 8000, 16000, 30000, 30000]) {
      const offline = `machine macbook: SSH offline attempt ${count + 1}`;
      w.error = offline;
      await app.clock.runFor(delay - 1);
      expect(w.reads).toBe(count);
      await app.clock.runFor(1);
      await expect.poll(() => w.reads).toBe(++count);
      await expect(app.locator('.chaterr .err-details')).toContainText(offline);
      if (delay === 1000) {
        const details = app.locator('.chaterr summary');
        for (const width of [1440, 640]) {
          await app.setViewportSize({ width, height: 800 });
          await app.screenshot({ path: `../.scratch/shots/ssh-${test.info().project.name}-${width}.png`, animations: 'disabled' });
          expect(await app.locator('.chaterr').evaluate((e) => e.getBoundingClientRect().bottom)).toBeLessThan(800);
          expect(await details.evaluate((e) => {
            const range = document.createRange();
            range.selectNodeContents(e);
            return range.getClientRects().length;
          })).toBe(1);
        }
        await app.setViewportSize({ width: 1440, height: 800 });
      }
      expect(await chatNode.evaluate((el) => el.isConnected), 'the original chat stays mounted').toBe(true);
      await expect(chat).toBeVisible();
      await expect(box).toHaveValue('Unsent draft');
      await expect(app.locator('.composer .qt')).toHaveText('Waiting once');
    }
    w.error = null;
    await app.clock.runFor(30000);
    await expect.poll(() => w.reads).toBe(++count);
    await expect(app.locator('.chaterr')).toHaveCount(0);
    expect(await chatNode.evaluate((el) => el.isConnected), 'recovery keeps the original chat').toBe(true);
    await expect(box).toHaveValue('Unsent draft');
    await expect(app.locator('.composer .qt')).toHaveText('Waiting once');
    expect(await app.evaluate(() => localStorage.getItem('nunchiro.composer.queue.v1'))).toBe(queue);
    expect(w.writes).toEqual([]);
    await app.clock.runFor(60000);
    expect(w.reads).toBe(count);
    // A second restart starts at one second again after the successful page.
    w.fail(error);
    await expect(app.locator('.chaterr .err-details')).toContainText(error);
    await app.clock.runFor(1000);
    await expect.poll(() => w.reads).toBe(++count);
  });
}

test('chat recovery: Retry cancels the pending delay; an ordinary error still needs Retry', async ({ page: app, chatCore }) => {
  const s = chatCore.chat();
  const w = await chatWire(app, s.id);
  await openChat(app, s.id);
  await pauseClock(app);
  w.fail('core_stopping: core is stopping; request not served');
  await expect(app.locator('.chaterr')).toBeVisible();
  const initial = w.reads;
  w.error = null;
  w.hold = true;
  await app.locator('.chaterr').getByRole('button', { name: 'Retry', exact: true }).click();
  await expect.poll(() => w.reads).toBe(initial + 1);
  await app.locator('.chaterr').getByRole('button', { name: 'Retry', exact: true }).click();
  await app.clock.runFor(4000);
  expect(w.reads).toBe(initial + 1); // one subscription in flight, including across the former timer
  w.hold = false;
  w.replies.splice(0).forEach((reply) => reply());
  await expect(app.locator('.chaterr')).toHaveCount(0);
  await app.clock.runFor(60000);
  expect(w.reads).toBe(initial + 1);
  w.fail('invalid remote chat page');
  await app.clock.runFor(60000);
  expect(w.reads).toBe(initial + 1);
  await expect(app.locator('.chaterr')).toBeVisible();
  w.error = null;
  await app.locator('.chaterr').getByRole('button', { name: 'Retry', exact: true }).click();
  await expect(app.locator('.chaterr')).toHaveCount(0);
  expect(w.writes).toEqual([]);
});

test('chat recovery: closing the chat cancels its pending resubscription', async ({ page: app, chatCore }) => {
  const s = chatCore.chat();
  const w = await chatWire(app, s.id);
  await openChat(app, s.id);
  await pauseClock(app);
  w.fail('core is quitting; request not served');
  await expect(app.locator('.chaterr')).toBeVisible();
  const initial = w.reads;
  await app.locator(`.tab[data-tab="${s.id}"]`).locator('..').getByRole('button', { name: /^Close tab/ }).click();
  await expect(app.locator(`.chat[data-session="${s.id}"]`)).toHaveCount(0);
  await app.clock.runFor(120000);
  expect(w.reads).toBe(initial);
});

test('chat recovery: an initial subscribe refused by a quitting core recovers without a socket reconnect', async ({ page: app, chatCore }) => {
  const s = chatCore.chat();
  const w = await chatWire(app, s.id);
  w.error = 'core is quitting; request not served';
  await openWindow(app, {}, chatCore);
  await app.locator(`.tab[data-tab="${s.id}"]`).click();
  await expect(app.locator('.chaterr')).toBeVisible();
  const socket = w.socket;
  w.error = null;
  await expect(app.locator('.chaterr')).toHaveCount(0);
  await expect(app.getByText('Recovered conversation', { exact: true })).toBeVisible();
  expect(w.socket).toBe(socket);
  expect(w.writes).toEqual([]);
});

// Review point 1: a final error ends an already-running recovery, but Retry remains usable.
for (const error of ['session not found', 'session_not_found: session gone', 'invalid remote chat page', 'invalid chat log event', 'too many watched chat sessions', 'operation not granted', 'chat log is not a regular file', 'oversized chat log record', 'incomplete chat log', 'chat log count overflow', 'transcript is not a regular file', 'unsupported Stop store version', 'transcript outside session data root', 'remote transport operation not permitted', 'operation is local owner-only; remote forwarding is not permitted']) {
  test(`chat recovery: final during recovery stops retries: ${error}`, async ({ page: app, chatCore }) => {
    const s = chatCore.chat();
    const w = await chatWire(app, s.id);
    await openChat(app, s.id);
    await pauseClock(app);
    w.fail('core is stopping; request not served');
    await expect(app.locator('.chaterr')).toBeVisible();
    const initial = w.reads;
    w.error = error;
    await app.clock.runFor(1000);
    await expect(app.locator('.chaterr .err-details')).toContainText(error);
    expect(w.reads).toBe(initial + 1);
    await app.clock.runFor(120000);
    expect(w.reads).toBe(initial + 1);
    await expect(app.locator('.chaterr')).toBeVisible();
    w.error = null;
    await app.locator('.chaterr').getByRole('button', { name: 'Retry', exact: true }).click();
    await expect(app.locator('.chaterr')).toHaveCount(0);
    expect(w.writes).toEqual([]);
  });
}

// Review point 2: a temporary first error must start recovery without a prior stopping error.
for (const error of ['Connection refused (os error 61)', 'Connection closed', 'core disconnected', 'Broken pipe (os error 32)', 'No such file or directory (os error 2)', 'machine macbook: not connected', 'machine macbook: SSH Permission denied', 'request timed out', 'no answer in time']) {
  test(`chat recovery: temporary first error recovers: ${error}`, async ({ page: app, chatCore }) => {
    const s = chatCore.chat();
    const w = await chatWire(app, s.id);
    w.error = error;
    await openWindow(app, {}, chatCore);
    await app.locator(`.tab[data-tab="${s.id}"]`).click();
    await expect(app.locator('.chaterr')).toBeVisible();
    const socket = w.socket;
    w.error = null;
    await expect(app.locator('.chaterr')).toHaveCount(0);
    expect(w.socket).toBe(socket);
    expect(w.writes).toEqual([]);
  });
}

for (const unknownFirst of [false, true]) {
  test(`chat recovery: unknown and known errors keep growing pauses beyond eleven minutes (unknown first: ${unknownFirst})`, async ({ page: app, chatCore }) => {
    const s = chatCore.chat();
    const w = await chatWire(app, s.id);
    await openChat(app, s.id);
    await pauseClock(app);
    const first = unknownFirst ? 'unrecognized remote error 0' : 'machine macbook: not connected 0';
    w.fail(first);
    await expect(app.locator('.chaterr .err-details')).toContainText(first);
    const initial = w.reads;
    const delays = [1000, 2000, 4000, 8000, 16000, ...Array<number>(24).fill(30000)];
    for (const [i, delay] of delays.entries()) {
      // An unknown first error followed by known ones, or eleven minutes offline then unknown replies.
      w.error = !unknownFirst && i >= 25 ? `unrecognized remote error ${i + 1}` : `machine macbook: not connected ${i + 1}`;
      await app.clock.runFor(delay - 1);
      expect(w.reads).toBe(initial + i);
      await app.clock.runFor(1);
      await expect(app.locator('.chaterr .err-details')).toContainText(w.error);
      expect(w.reads).toBe(initial + i + 1);
      await expect(app.locator('.chaterr').getByRole('button', { name: 'Retry', exact: true })).toBeVisible();
    }
    w.error = null;
    await app.clock.runFor(30000);
    await expect(app.locator('.chaterr')).toHaveCount(0);
    expect(w.reads).toBe(initial + delays.length + 1);
    expect(w.writes).toEqual([]);
  });
}

test('chat recovery: each pause has jitter within its backoff bound', async ({ page: app, chatCore }) => {
  const s = chatCore.chat();
  const w = await chatWire(app, s.id);
  await openChat(app, s.id);
  await pauseClock(app);
  await app.evaluate(() => { Math.random = () => 0; });
  w.fail('Connection refused (os error 61)');
  await expect(app.locator('.chaterr')).toBeVisible();
  const initial = w.reads;
  w.error = 'machine macbook: not connected';
  await app.clock.runFor(899);
  expect(w.reads).toBe(initial);
  await app.clock.runFor(1);
  await expect(app.locator('.chaterr .err-details')).toContainText(w.error);
  expect(w.reads).toBe(initial + 1);
  await app.evaluate(() => { Math.random = () => 1; });
  w.error = 'Broken pipe (os error 32)';
  await app.clock.runFor(1800); // the second pause was sampled with random=0
  await expect(app.locator('.chaterr .err-details')).toContainText(w.error);
  expect(w.reads).toBe(initial + 2);
  w.error = null;
  await app.clock.runFor(3999);
  expect(w.reads).toBe(initial + 2);
  await app.clock.runFor(1); // the third pause uses the new sample
  await expect(app.locator('.chaterr')).toHaveCount(0);
});

test('chat recovery: switching remote tabs starts fresh on the same socket', async ({ page: app, chatCore }) => {
  const s = chatCore.chat('chat');
  const other = chatCore.chat('other', true, false, 'chat');
  const w = await chatWire(app, s.id, true, other.id);
  await openChat(app, s.id);
  const socket = w.socket;
  await pauseClock(app);
  w.fail('unrecognized remote error');
  await expect(app.locator('.chaterr')).toBeVisible();
  const initial = w.reads;
  await app.locator(`.tab[data-tab="${other.id}"]`).click();
  w.error = null;
  await app.locator(`.tab[data-tab="${s.id}"]`).click();
  await expect(app.locator('.chaterr')).toHaveCount(0);
  expect(w.reads).toBe(initial + 1);
  await app.clock.runFor(60000);
  expect(w.reads).toBe(initial + 1);
  expect(w.socket).toBe(socket);
});

test('chat recovery: a local chat keeps its existing error and Retry behavior', async ({ page: app, chatCore }) => {
  const s = chatCore.chat();
  const w = await chatWire(app, s.id, false);
  await openChat(app, s.id);
  await pauseClock(app);
  w.fail('Connection refused (os error 61)');
  await expect(app.locator('.chaterr')).toBeVisible();
  const initial = w.reads;
  await app.clock.runFor(120000);
  expect(w.reads).toBe(initial);
  w.error = null;
  await app.locator('.chaterr').getByRole('button', { name: 'Retry', exact: true }).click();
  await expect(app.locator('.chaterr')).toHaveCount(0);
  w.fail('core is stopping; request not served');
  await expect(app.locator('.chaterr')).toBeVisible();
  w.error = null;
  await app.clock.runFor(1000);
  await expect(app.locator('.chaterr')).toHaveCount(0);
});
