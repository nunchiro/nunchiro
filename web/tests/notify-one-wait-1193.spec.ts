// Ticket 1193: one alarm per wait. A session rings (sound and OS notification) once when it starts waiting; a question that
// flaps away and back with new ids and the same text does not ring again. An answer from the owner opens a new wait.
// Real core, fake agents; the pending items are put into the snapshot frames here (as card-question-1105.spec.ts), and the
// app shell is a recording `__TAURI_INTERNALS__` (`play_sound` is the cue, `notify` the OS notification).
import type { Page, WebSocketRoute } from '@playwright/test';
import { icon } from './d5b';
import { expect, openWindow, test } from './fixtures';

type Call = { cmd: string; args: { session?: string } };
async function wire(page: Page) {
  await page.addInitScript(() => {
    const w = window as unknown as { __calls: Call[]; __TAURI_INTERNALS__: unknown };
    w.__calls = [];
    w.__TAURI_INTERNALS__ = { invoke: (cmd: string, args: Call['args']) => (w.__calls.push({ cmd, args }), Promise.resolve(null)), transformCallback: () => 0, metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } } };
    document.hasFocus = () => false; // nothing is in front of the user: every session may ring
  });
  const st = { items: {} as Record<string, unknown[]>, working: {} as Record<string, boolean>, answers: [] as string[], push: () => {} };
  const sockets: WebSocketRoute[] = [];
  let last = '';
  const patch = (raw: string) => {
    const msg = JSON.parse(raw);
    for (const s of msg.sessions ?? []) {
      if (st.items[s.id]) s.pending = st.items[s.id];
      if (s.id in st.working) s.attention.working = st.working[s.id];
    }
    return JSON.stringify(msg);
  };
  await page.routeWebSocket(/\/ws$/, (ws) => {
    sockets.push(ws);
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'answer') {
        st.answers.push(f.request.item);
        return ws.send(JSON.stringify({ id: f.id, response: { Ok: 'Ack' } }));
      }
      server.send(m);
    });
    server.onMessage((m) => (typeof m === 'string' && m.includes('"event":"snapshot"') ? ws.send(patch((last = m))) : ws.send(m)));
  });
  st.push = () => {
    if (last) for (const ws of sockets) ws.send(patch(last));
  };
  return st;
}
const calls = (page: Page, cmd: string) => page.evaluate((c) => (window as unknown as { __calls: Call[] }).__calls.filter((x) => x.cmd === c), cmd);
const ask = (session: string, id: string, text: string, kind = 'question', sources = ['screen']) => ({ id, session_id: session, scope: 'x', kind, text, choices: [{ label: 'Yes', keys: ['1'] }, { label: 'No', keys: ['2'] }], sources, observed_at: Date.now(), actionable: true, reconciled: true });
const sounds = async (page: Page) => (await calls(page, 'play_sound')).map((c) => (c.args as { name?: string }).name);
/** The page's clock moves by `ms` from now on; nothing in the test waits that long. */
const shift = (page: Page, ms: number) =>
  page.evaluate((ms) => {
    const w = window as unknown as { __shift?: number; __real?: () => number };
    w.__real ??= Date.now.bind(Date);
    w.__shift = ms;
    Date.now = () => w.__real!() + (w.__shift ?? 0);
  }, ms);
const QUESTION = 'Run the migration now?';

/** The detector's flap: the question goes away (the agent looks busy), then comes back under a new id. */
async function flap(page: Page, st: Awaited<ReturnType<typeof wire>>, id: string, n: number, text = QUESTION, kind = 'question') {
  st.items[id] = [];
  st.working[id] = true;
  st.push();
  await page.waitForTimeout(150);
  st.items[id] = [ask(id, `${id}-q${n}`, text, kind)];
  st.working[id] = false;
  st.push();
  await page.waitForTimeout(150);
}

test('ticket 1193 flapping_wait_rings_once: ten flaps with new ids and the same question ring once', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'flappy', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  for (let n = 0; n < 10; n++) await flap(app, st, a.id, n);
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBeGreaterThan(0);
  await app.waitForTimeout(500);
  expect(await calls(app, 'play_sound')).toHaveLength(1);
  expect(await calls(app, 'notify')).toHaveLength(1);
});

test('ticket 1193 answered_wait_rings_again: after the owner answers, the next question in the session rings', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'asker', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  st.items[a.id] = [ask(a.id, 'q1', QUESTION)];
  st.push();
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(1);
  await app.locator('.composer .deccard .dc-item[data-item="q1"]').getByRole('button', { name: 'Yes' }).click();
  await expect.poll(() => st.answers).toEqual(['q1']);
  await app.waitForTimeout(1100); // past sound.ts's 1 s repeat drop, which is not this ticket's rule
  st.items[a.id] = [];
  st.working[a.id] = true;
  st.push();
  await app.waitForTimeout(200);
  // The same words again: a new question after an answer, not the old wait flapping.
  st.items[a.id] = [ask(a.id, 'q2', QUESTION)];
  st.working[a.id] = false;
  st.push();
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(2);
});

test('ticket 1193 two_sessions_each_ring_once: two sessions waiting at the same time each ring once', async ({ app, core }) => {
  const p = core.project('agents');
  const a = core.agent(p, 'one', 'never-created');
  const b = core.agent(p, 'two', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  await flap(app, st, a.id, 0);
  await app.waitForTimeout(1100); // past sound.ts's 1 s repeat drop: two waits that start inside 1 s play one sound (ticket 372)
  for (let n = 1; n < 4; n++) {
    await flap(app, st, b.id, n);
    await flap(app, st, a.id, n);
  }
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(2);
  await app.waitForTimeout(500);
  expect(await calls(app, 'play_sound')).toHaveLength(2);
  expect((await calls(app, 'notify')).map((c) => c.args.session).sort()).toEqual([a.id, b.id].sort());
});

test('ticket 1193 settled_wait_rings_again: after 30 s of work with nothing pending, the same question rings again', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'worker', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  st.items[a.id] = [ask(a.id, 'q1', QUESTION)];
  st.push();
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(1);
  st.items[a.id] = [];
  st.working[a.id] = true;
  st.push();
  await app.waitForTimeout(200);
  // 29 s of work is still the same wait; 31 s settles it (WAIT_SETTLE_MS). The page's clock moves, nothing waits that long.
  await app.evaluate(() => {
    const real = Date.now.bind(Date);
    (window as unknown as { __shift: number }).__shift = 29_000;
    Date.now = () => real() + (window as unknown as { __shift: number }).__shift;
  });
  st.push();
  await app.waitForTimeout(200);
  st.items[a.id] = [ask(a.id, 'q2', QUESTION)];
  st.working[a.id] = false;
  st.push();
  await app.waitForTimeout(500);
  expect(await calls(app, 'play_sound')).toHaveLength(1);
  st.items[a.id] = [];
  st.working[a.id] = true;
  st.push();
  await app.waitForTimeout(200);
  await app.evaluate(() => ((window as unknown as { __shift: number }).__shift = 60_000));
  st.items[a.id] = [ask(a.id, 'q3', QUESTION)];
  st.working[a.id] = false;
  st.push();
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(2);
});

// Fix round: a false dialog takes the whole screen as its text (core waiting/screen.rs), so each flap has new words, and
// the detector may call it a dialog one time and a question the next. A screen-only item keys the wait by session alone.
test('ticket 1193 screen_flap_new_text_rings_once: a screen-only flap with different text each time rings once', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'screen', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  for (let n = 0; n < 6; n++) await flap(app, st, a.id, n, `spinner frame ${n} · esc to interrupt`);
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBeGreaterThan(0);
  await app.waitForTimeout(1200);
  expect(await calls(app, 'play_sound')).toHaveLength(1);
});

test('ticket 1193 screen_flap_dialog_question_rings_once: a flap alternating dialog and question rings once', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'alternating', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  for (let n = 0; n < 6; n++) await flap(app, st, a.id, n, QUESTION, n % 2 ? 'dialog' : 'question');
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBeGreaterThan(0);
  await app.waitForTimeout(1200);
  expect(await calls(app, 'play_sound')).toHaveLength(1);
});

test('ticket 1193 turn_end_after_background_note_plays_done: a note opens no wait, so the turn end still plays done', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'busy', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  st.working[a.id] = true;
  st.items[a.id] = [ask(a.id, 'bg1', 'Background task still running', 'background', ['hook'])];
  st.push();
  await app.waitForTimeout(300);
  st.items[a.id] = [];
  st.working[a.id] = false;
  st.push();
  await expect.poll(() => sounds(app)).toEqual(['Glass']);
});

test('ticket 1193 permission_beside_background_note_rings: a note does not hold a wait', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'noted', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  const bg = ask(a.id, 'bg1', 'Background task still running', 'background', ['hook']);
  st.items[a.id] = [bg];
  st.push();
  await app.waitForTimeout(300);
  st.items[a.id] = [bg, ask(a.id, 'p1', 'Bash command', 'permission', ['hook'])];
  st.push();
  await expect.poll(() => sounds(app)).toEqual(['Ping']);
});

test('ticket 1193 idle_wait_settles: the same question an hour later, with the session idle between, rings again', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'idle', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  st.items[a.id] = [ask(a.id, 'q1', QUESTION)];
  st.push();
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(1);
  st.items[a.id] = [];
  st.push();
  await app.waitForTimeout(300);
  await shift(app, 3_600_000);
  st.items[a.id] = [ask(a.id, 'q2', QUESTION)];
  st.push();
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(2);
});

test('ticket 1193 terminal_keys_end_the_wait: a question after keys typed into the session terminal rings again', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'typed', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  st.items[a.id] = [ask(a.id, 'q1', QUESTION)];
  st.push();
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(1);
  // The owner answers in the agent's own terminal (the side pane's PTY tab), not on the card.
  await icon(app, 'right', 'Terminal').click();
  await app.locator('[data-side-pane]:not([hidden])').getByRole('tab', { name: /PTY/ }).click();
  await app.locator(`.term[data-session="${a.id}"] .xterm-helper-textarea`).focus();
  await app.keyboard.type('1');
  await app.waitForTimeout(1100); // past sound.ts's 1 s repeat drop
  st.items[a.id] = [ask(a.id, 'q2', QUESTION)];
  st.push();
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(2);
});

test('ticket 1193 note_does_not_hold_the_settle: with a background note pending throughout, the same question asked after the settle time rings', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'noted-idle', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  const bg = ask(a.id, 'bg1', 'Background task still running', 'background', ['hook']);
  st.items[a.id] = [bg, ask(a.id, 'q1', QUESTION)];
  st.push();
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(1);
  st.items[a.id] = [bg];
  st.push();
  await app.waitForTimeout(300);
  await shift(app, 3_600_000);
  st.items[a.id] = [bg, ask(a.id, 'q2', QUESTION)];
  st.push();
  await expect.poll(async () => (await calls(app, 'play_sound')).length).toBe(2);
});
