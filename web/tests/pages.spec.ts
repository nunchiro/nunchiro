// Built-in pages (web/src/pages): a bot's page opens from its detail in the Bots view into a centre tab. The page files
// are written into the real core's home as a bot's put leaves them; the core reads them and adds its own numbers. The
// window's page_ask frames are answered here, so no seat starts.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, test, type Core, imeKeydown } from './fixtures';
import { mates, owner, tokenClaude } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';
import { fakes, pending, PERMISSION, show } from './decision-rows-seed';

type Data = { summary?: string; items: { key: string; title: string; text?: string; amount?: string; ref?: string; needs_you?: boolean }[] };

function seedPage(core: Core, id: string, template: string, title: string, data: Data, place = 'home') {
  const dir = path.join(core.home, 'pages', id);
  fs.mkdirSync(dir, { recursive: true, mode: 0o700 });
  const meta = { id, title, template, bot: 'bot-mina', place, updated: Date.now(), data_hash: 'a'.repeat(64), changes: { new: data.items.length, changed: 0, gone: 0 } };
  fs.writeFileSync(path.join(dir, 'page.json'), JSON.stringify(meta), { mode: 0o600 });
  fs.writeFileSync(path.join(dir, 'data.json'), JSON.stringify(data), { mode: 0o600 });
}

/** Records the window's page asks and answers them here; every other frame goes to the core, and an answer frame is
 * also kept in `answers`. */
async function recordAsks(app: Page) {
  const asks: { op: string; id: string; text: string }[] = [];
  const answers: Record<string, unknown>[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op === 'answer') answers.push(msg.request);
      if (msg?.request?.op !== 'page_ask') return server.send(m);
      asks.push(msg.request);
      ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'page_asked', session: 'seat-1' } } }));
    });
    server.onMessage((m) => ws.send(m));
  });
  return Object.assign(asks, { answers });
}

async function scene(app: Page, core: Core) {
  tokenClaude(core);
  mates(core, [{ id: 'bot-mina', name: 'Mina', job: 'Writes the morning brief.' }]);
  const asks = await recordAsks(app);
  await openWindow(app, {}, core);
  return asks;
}

/** Bots view → Mina → the page: the only way in, as the placement decision has it. */
async function openFromBot(app: Page, id: string) {
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  await app.locator('[data-bots] [data-bot="bot-mina"]').click();
  await app.locator(`[data-bot-pages] [data-bot-page-open="${id}"]`).click();
  const view = app.locator(`[data-page-view="${id}"]`);
  await expect(view).toBeVisible();
  await expect(app.getByRole('dialog', { name: 'Bots' })).toHaveCount(0);
  return view;
}

test('page_data_with_markup_is_shown_as_text: bot text with markup is a text node, no element is made', async ({ app, core }) => {
  const markup = '<img src=x onerror=alert(1)>';
  seedPage(core, 'notes', 'list', 'Notes', { summary: '<b>bold?</b>', items: [{ key: 'a', title: markup, text: markup }] });
  await scene(app, core);
  const view = await openFromBot(app, 'notes');
  await expect(view.locator('.page-item-title')).toHaveText(markup);
  await expect(view.locator('.page-summary')).toHaveText('<b>bold?</b>');
  await expect(view.locator('img, b, a, script')).toHaveCount(0);
});

test('page_button_is_the_card_control: a card ref draws the waiting card itself and answers it as Decisions does', async ({ app, core }) => {
  // An agent's permission card: it waits in its session, not for the owner, so a page cannot draw it.
  fakes(core);
  const agent = core.agent(core.project('repo'), 'asker', 'go-a');
  show(agent.cwd, 'go-a', PERMISSION('touch out-a'));
  await expect.poll(() => pending(core).length, { timeout: 15_000 }).toBe(1);
  const agentCard = pending(core)[0].id;
  const asks = await scene(app, core);
  const staged = owner(core, { op: 'bot_template_install', target: 'morning-chief' });
  const item = (staged.response?.Ok ?? staged.Ok ?? staged).item as string;
  expect(item).toBeTruthy();
  seedPage(core, 'asks', 'list', 'Asks', { items: [{ key: 'c', title: 'Install the morning chief?', ref: `card:${item}`, needs_you: true }, { key: 'd', title: 'Old', ref: 'card:gone-1' }, { key: 'e', title: 'Agent', ref: `card:${agentCard}` }] });
  const view = await openFromBot(app, 'asks');
  const card = view.locator(`[data-page-card="${item}"]`);
  await expect(card.locator(`.dw [data-item="${item}"]`)).toBeVisible();
  await expect(view.locator('[data-page-card-gone]')).toHaveCount(2);
  await expect(view.locator(`[data-page-card="${agentCard}"]`)).toHaveCount(0);
  // Not now on the page's card goes out as the window's own answer frame, the one Decisions sends for this card.
  await card.locator('[data-act="not-now"]').click();
  await expect.poll(() => asks.answers.length).toBe(1);
  expect(asks.answers[0]).toEqual({ op: 'answer', item, answer: { type: 'deny' }, confirmed: false });
  await expect(view.locator('[data-page-card-gone]')).toHaveCount(3);
});

test('page_card_of_another_place_is_card_gone: a project page draws no card of another place, nor a bare folder name', async ({ app, core }) => {
  await scene(app, core);
  const staged = owner(core, { op: 'bot_template_install', target: 'morning-chief' });
  const item = (staged.response?.Ok ?? staged.Ok ?? staged).item as string;
  expect(item).toBeTruthy();
  const items = [{ key: 'c', title: 'Install the morning chief?', ref: `card:${item}` }];
  seedPage(core, 'elsewhere', 'list', 'Elsewhere', { items }, '/elsewhere/app');
  seedPage(core, 'bare', 'list', 'Bare', { items }, path.basename(core.home));
  for (const id of ['elsewhere', 'bare']) {
    const view = await openFromBot(app, id);
    await expect(view.locator('[data-page-card-gone]')).toHaveCount(1);
    await expect(view.locator(`[data-page-card="${item}"]`)).toHaveCount(0);
  }
});

test('prompt_bar_send_is_an_owner_send: typing sends nothing; Enter sends one ask with the typed words only', async ({ app, core }) => {
  seedPage(core, 'morning', 'brief', 'Morning', { summary: 'Quiet night.', items: [{ key: 'a', title: 'Deploy went out' }] });
  const asks = await scene(app, core);
  const view = await openFromBot(app, 'morning');
  const bar = view.locator('[data-page-ask] textarea');
  await expect(bar).toHaveValue('');
  await bar.fill('What changed');
  await bar.press('Shift+Enter');
  await app.waitForTimeout(400);
  expect(asks).toHaveLength(0);
  await bar.fill('What changed overnight?');
  await app.waitForTimeout(400);
  expect(asks).toHaveLength(0);
  await bar.press('Enter');
  await expect.poll(() => asks.length).toBe(1);
  expect(asks[0]).toEqual({ op: 'page_ask', id: 'morning', text: 'What changed overnight?' });
  await expect(bar).toHaveValue('');
  await app.waitForTimeout(400);
  expect(asks).toHaveLength(1);
});

test('pages open from the bot detail and show each of the six templates', async ({ app, core }) => {
  test.setTimeout(150_000);
  seedPage(core, 'brief', 'brief', 'Brief', { summary: '999 decisions are waiting', items: [{ key: 'w', title: 'waiting_decisions', amount: '999' }] });
  seedPage(core, 'loops', 'loops', 'Loops', { summary: 'What you owe and wait for.', items: [] });
  seedPage(core, 'spend', 'spend', 'Spend', { items: [{ key: 'ai', title: 'Model usage', amount: '$12.00' }, { key: 'host', title: 'Hosting', amount: '$5.00' }] });
  seedPage(core, 'list', 'list', 'List', { items: [{ key: '1', title: 'First' }, { key: '2', title: 'Second', ref: 'https://example.com/a' }] });
  seedPage(core, 'report', 'report', 'Report', { summary: 'Week in short.', items: [{ key: 's1', title: 'Shipped', text: 'Two fixes.' }] });
  seedPage(core, 'fleet', 'fleet', 'Fleet', { summary: 'All seats.', items: [] });
  await scene(app, core);
  // Brief: the core's counts, never the bot's 999, and the Board's own door.
  let view = await openFromBot(app, 'brief');
  await expect(view.locator('[data-page-stat="waiting_decisions"] b')).toHaveText('0');
  await expect(view.locator('[data-page-counts]')).not.toContainText('999');
  await expect(view.locator('[data-page-board]')).toBeVisible();
  await expect(view.locator('[data-chip="new"]')).toHaveText('1 new');
  view = await openFromBot(app, 'loops');
  await expect(view.locator('[data-page-loops]')).toBeAttached();
  await expect(view).toContainText('No open loop.');
  view = await openFromBot(app, 'spend');
  await expect(view.locator('.page-amount')).toHaveText(['$12.00', '$5.00']);
  view = await openFromBot(app, 'list');
  await expect(view.locator('.page-item')).toHaveCount(2);
  await expect(view.locator('[data-page-link]')).toHaveCount(1);
  view = await openFromBot(app, 'report');
  await expect(view.locator('.page-report h3')).toHaveText('Shipped');
  view = await openFromBot(app, 'fleet');
  await expect(view.locator('[data-page-fleet]')).toBeAttached();
  await expect(app.locator('[data-page-tab]')).toHaveCount(1);
});

test('ime_page_ask: the Enter that commits a syllable sends nothing; the next Enter sends', async ({ app, core }) => {
  seedPage(core, 'morning', 'brief', 'Morning', { summary: 'Quiet night.', items: [{ key: 'a', title: 'Deploy went out' }] });
  const asks = await scene(app, core);
  const bar = (await openFromBot(app, 'morning')).locator('[data-page-ask] textarea');
  await bar.fill('무엇이 바뀌었나');
  await imeKeydown(bar, 'Enter');
  await app.waitForTimeout(400);
  expect(asks).toHaveLength(0);
  await bar.press('Enter');
  await expect.poll(() => asks.length).toBe(1);
});
