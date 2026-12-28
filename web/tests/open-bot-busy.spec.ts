// A press on a bot opens its session with a real core. The core refuses a request for lack of a place before it starts
// anything, and the window asks again. After any other answer, or none, it does not: the first request may have started it.
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, test } from './fixtures';
import { mates, sessions, tokenClaude } from './leader-990';

const ID = 'mate-inbox';
const BUSY = 'too many requests in flight; try again';
type Reply = { id?: number; response?: { Ok?: { session?: { id: string } } } };
const mine = (core: Core) => sessions(core).filter((s) => s.teammate === ID).map((s) => s.id);
const press = (app: Page) => app.locator(`.home-mate[data-mate="${ID}"] .row.wt2`).first().click();

/** `first`: the answer to the first request to open the bot, in place of the core's; `lost` ends the connection.
 * `together`: the next two requests reach the core at the same moment. */
async function scene(app: Page, core: Core, first: string, together = false) {
  tokenClaude(core);
  mates(core, [{ id: ID, name: 'Inbox' }]);
  const asked: number[] = [];
  const opened: string[] = [];
  const held: (() => void)[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (frame?.request?.op !== 'team_open') return server.send(m);
      if (asked.push(frame.id) === 1) return void (first === 'lost' ? ws.close() : ws.send(JSON.stringify({ id: frame.id, response: { Err: first } })));
      held.push(() => server.send(m));
      if (!together || held.length > 1) for (const send of held.splice(0)) send();
    });
    server.onMessage((m) => {
      const reply: Reply = typeof m === 'string' && m.includes('"started"') ? JSON.parse(m) : {};
      if (asked.includes(reply.id ?? -1) && reply.response?.Ok?.session) opened.push(reply.response.Ok.session.id);
      ws.send(m);
    });
  });
  await openWindow(app, {}, core);
  return { asked, opened };
}

test('open_bot_busy: a refusal for lack of a place is asked again, and one session opens', async ({ app, core }) => {
  const { asked, opened } = await scene(app, core, BUSY);
  await press(app);
  await expect.poll(() => opened.length).toBe(1);
  expect(asked.length).toBeGreaterThan(1);
  expect(mine(core)).toEqual(opened);
  await expect(app.locator(`.tab[data-tab="${opened[0]}"]`)).toHaveAttribute('aria-selected', 'true');
});

test('open_bot_busy: a second press while the first one waits opens no second session', async ({ app, core }) => {
  const { asked, opened } = await scene(app, core, BUSY, true);
  await press(app);
  await expect.poll(() => asked.length).toBeGreaterThan(0);
  await press(app);
  await expect.poll(() => opened.length).toBe(2);
  expect(new Set(opened).size).toBe(1);
  expect(mine(core)).toEqual([opened[0]]);
});

for (const answer of ['request failed', 'lost'])
  test(`open_bot_busy: no second request after "${answer}"`, async ({ app, core }) => {
    const { asked } = await scene(app, core, answer);
    await press(app);
    await expect.poll(() => asked.length).toBe(1);
    await app.waitForTimeout(2500); // longer than all waits of the retry
    expect(asked).toHaveLength(1);
    expect(mine(core)).toEqual([]);
  });
