// "Lead from…" in the project tree, with a real core. The core refuses a request for lack of a place before it starts
// anything, and the window asks again. After any other error it does not, and the tree says that the Lead did not change.
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, test } from './fixtures';
import { mates, openSeat, owner, repo, tokenClaude } from './leader-990';

const BUSY = 'too many requests in flight; try again';
const HELD = 'held'; // the busy refusal, given only when the test says so

/** Reads what the window asks the core about the Lead. `answers`: what the first presses get in place of the core's answer. */
async function gate(app: Page, answers: string[]) {
  const asked: string[] = []; // the sessions the window named, in order
  const state = { asked, refuse: () => {}, teamBusy: false };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      const refusal = (text: string) => ws.send(JSON.stringify({ id: frame.id, response: { Err: text } }));
      if (frame?.request?.op === 'team_list' && state.teamBusy) return refusal(BUSY);
      if (frame?.request?.op !== 'task' || frame.request.operation !== 'coordinator') return server.send(m);
      const answer = answers[asked.push(frame.request.text) - 1];
      if (answer === HELD) state.refuse = () => refusal(BUSY);
      else if (answer) refusal(answer);
      else server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return state;
}
const leadOf = (core: Core, project: string) => owner(core, { op: 'task', operation: 'list', project }).Ok.place.coordinator ?? null;

/** A project whose Lead closed, with one agent that can lead. */
async function scene(app: Page, core: Core, answers: string[]) {
  const shop = core.project('shop');
  const state = await gate(app, answers);
  const lead = core.agent(shop, 'lead', 'never').id;
  await openWindow(app, {}, core);
  owner(core, { op: 'task', operation: 'coordinator', project: shop, text: lead });
  core.cli('session', 'close', lead);
  const next = core.agent(shop, 'next', 'never').id;
  return {
    shop,
    asked: state.asked,
    next,
    refuse: () => state.refuse(),
    teamBusy: () => void (state.teamBusy = true),
    leads: () => leadOf(core, shop),
    press: () => app.locator('[data-coordinator-gone]').getByRole('button', { name: 'Lead from…' }).click(),
    failed: app.getByRole('alert').filter({ hasText: 'The lead did not change. Try again.' }),
  };
}

const choose = async (app: Page, session: string) => {
  await app.locator(`.tab[data-tab="${session}"]`).click();
  await app.locator('.shead .hmore').click();
  await app.getByRole('menu').locator('[data-command="session.coordinate"]').click();
};

test('lead_from_busy: a refusal for lack of a place is asked again, and the session leads', async ({ app, core }) => {
  const { asked, next, leads, press, failed } = await scene(app, core, [BUSY]);
  await press();
  await expect.poll(leads).toBe(next);
  expect(asked).toHaveLength(2);
  await expect(failed).toHaveCount(0);
});

test('lead_from_busy: when the core stays busy the tree says so, and the next press takes the message away', async ({ app, core }) => {
  const { asked, next, leads, press, failed } = await scene(app, core, [BUSY, BUSY, BUSY]);
  await press();
  await expect(failed).toBeVisible();
  expect(asked).toHaveLength(3);
  expect(leads()).toBeNull();
  await press();
  await expect.poll(leads).toBe(next);
  await expect(failed).toHaveCount(0);
});

test('lead_from_busy: no second request after another error, and the tree says so', async ({ app, core }) => {
  const { asked, leads, press, failed } = await scene(app, core, ['request failed']);
  await press();
  await expect(failed).toBeVisible();
  await app.waitForTimeout(1500); // longer than all waits of the retry
  expect(asked).toHaveLength(1);
  expect(leads()).toBeNull();
});

test('lead_from_busy: a newer choice of the user ends the repeats of an earlier press', async ({ app, core }) => {
  const { shop, asked, next, refuse, leads, press, failed } = await scene(app, core, [HELD]);
  const other = core.agent(shop, 'other', 'never').id;
  await press();
  await expect.poll(() => asked).toHaveLength(1);
  const [first] = asked;
  const second = first === next ? other : next;
  await choose(app, second);
  await expect.poll(leads).toBe(second);
  refuse(); // the refusal of the first press comes after the newer choice
  await app.waitForTimeout(1500); // longer than all waits of the retry
  expect(asked).toEqual([first, second]);
  expect(leads()).toBe(second);
  await expect(failed).toHaveCount(0);
});

test('lead_from_busy: a Lead that another window chose meanwhile stays, and this window shows it', async ({ app, core }) => {
  const { shop, asked, next, refuse, leads, press, failed } = await scene(app, core, [HELD]);
  const other = core.agent(shop, 'other', 'never').id;
  await press();
  await expect.poll(() => asked).toHaveLength(1);
  const [first] = asked;
  const second = first === next ? other : next;
  owner(core, { op: 'task', operation: 'coordinator', project: shop, text: second });
  refuse();
  await app.waitForTimeout(1500); // longer than all waits of the retry
  expect(asked).toEqual([first]);
  expect(leads()).toBe(second);
  await expect(app.locator('[data-coordinator-gone]')).toHaveCount(0);
  await expect(failed).toHaveCount(0);
});

test('lead_from_busy: the message in the tree goes away when the Lead changes from another place', async ({ app, core }) => {
  const { next, leads, press, failed } = await scene(app, core, [BUSY, BUSY, BUSY]);
  await press();
  await expect(failed).toBeVisible();
  await choose(app, next);
  await expect.poll(leads).toBe(next);
  await expect(app.locator('.coord-line')).toBeVisible();
  await expect(failed).toHaveCount(0);
});

test('lead_from_busy: an Undo that the core refused for lack of a place is asked again', async ({ app, core }) => {
  const { asked, next, leads, press } = await scene(app, core, ['', BUSY]);
  await press();
  await app.locator('.coord-line').getByRole('button', { name: 'Undo' }).click();
  await expect.poll(() => asked).toEqual([next, '', '']);
  await expect.poll(leads).toBeNull();
  await expect(app.locator('.coord-line')).toHaveCount(0);
});

test('lead_from_busy: an earlier Undo leaves the confirmation of a newer choice and its ten seconds alone', async ({ app, core }) => {
  await app.clock.install();
  const { shop, asked, next, refuse, leads, press } = await scene(app, core, ['', HELD]);
  const other = core.agent(shop, 'other', 'never').id;
  const line = app.locator('.coord-line');
  const offer = app.locator('footer.status .undoline');
  await press();
  await line.getByRole('button', { name: 'Undo' }).click();
  await expect.poll(() => asked).toHaveLength(2);
  const [first] = asked;
  const second = first === next ? other : next;
  await choose(app, second);
  await expect.poll(leads).toBe(second);
  await expect(line).toBeVisible();
  await expect(offer).toBeVisible();
  refuse(); // the refusal of the Undo comes after the newer choice
  await app.waitForTimeout(1500); // longer than all waits of the retry
  expect(asked).toEqual([first, '', second]);
  expect(leads()).toBe(second);
  await expect.soft(line.getByRole('button', { name: 'Undo' })).toBeVisible({ timeout: 2000 });
  await app.clock.fastForward(11_000);
  await expect(offer).toHaveCount(0, { timeout: 2000 });
});

test('lead_from_busy: the message goes with a choice that the core stored, also when the window cannot read the team', async ({ app, core }) => {
  const { next, leads, press, failed, teamBusy } = await scene(app, core, [BUSY, BUSY, BUSY]);
  await press();
  await expect(failed).toBeVisible();
  teamBusy();
  await choose(app, next);
  await expect.poll(leads).toBe(next);
  await expect(failed).toHaveCount(0);
});

test('lead_from_busy: the Undo of a choice of the Lead bot is asked again too', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'shop');
  mates(core, [{ id: 'bot-dalsu', name: 'Dalsu', project, lead: true }]);
  const { asked } = await gate(app, ['', BUSY]);
  const other = core.agent(project, 'other', 'never').id;
  owner(core, { op: 'task', operation: 'coordinator', project, text: other });
  await openWindow(app, {}, core);
  const seat = await openSeat(app, core, 'Dalsu');
  await choose(app, seat);
  await expect.poll(() => leadOf(core, project)).toBeNull(); // the core names no session for the Lead bot
  await app.locator('.coord-line').getByRole('button', { name: 'Undo' }).click();
  await expect.poll(() => asked).toEqual([seat, other, other]);
  await expect.poll(() => leadOf(core, project)).toBe(other);
});
