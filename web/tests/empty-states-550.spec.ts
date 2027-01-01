// Ticket 550 (scorecard D4, F2): the empty lists that ticket 469 did not reach. Each one either offers a control that does
// something real or names the next step in one line (the ticket's table says which, and why each other empty needs none).
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { openBoard } from './fixtures/board/coord';
import { openChat, test as chatTest } from './fixtures/chat/harness';
import { paletteCommand } from './agent-pane';
import { openWidget } from './schedules-seed';
import { mates, tokenClaude } from './leader-990';
import { openSettings } from './settings-modal';
import fs from 'node:fs';
import path from 'node:path';
import { bom, dir, memoryTab } from './bot-memory-seed';
import type { Session } from '../src/types';
import { extTab, goPage } from './settings-nav';

const LIST = { dir: '~/.nunchiro/extensions/', items: [], mcp: [], own: [] };
const WIDGETS = { enabled: true, unavailable: null, web_enabled: true, widgets: [] };

type Frame = { id?: number; request?: Record<string, unknown>; response?: { Ok?: Record<string, any> }; event?: string; sessions?: Session[] };
/** Answers a request here when `answer` returns something for it, and lets `change` edit what the real core sends;
 *  everything else goes to the real core. */
async function stub(app: Page, answer: (request: Record<string, any>) => unknown, change: (frame: Frame) => void = () => {}) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? (JSON.parse(m) as Frame) : null;
      const ok = msg?.request ? answer(msg.request) : undefined;
      if (ok !== undefined) return ws.send(JSON.stringify({ id: msg!.id, response: { Ok: ok } }));
      server.send(m);
    });
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? (JSON.parse(m) as Frame) : null;
      if (msg) change(msg);
      ws.send(msg ? JSON.stringify(msg) : m);
    });
  });
}

/** The extensions page asks the core for two lists; both answer empty here. */
async function emptyExtensions(app: Page) {
  const answers: Record<string, unknown> = { extensions_list: LIST, widget_list: { list: WIDGETS } };
  await stub(app, (r) => answers[r.op]);
  await openWindow(app);
  await app.getByRole('button', { name: 'Settings', exact: true }).click();
  await goPage(app, 'Extensions');
}

test('no_mcp: the empty MCP tab offers Add a server once, beside the search, which puts the cursor in the command field (ticket 1123: one field)', async ({ app }) => {
  await emptyExtensions(app);
  await extTab(app, 'MCP servers');
  const empty = app.locator('[data-mcp="agents"] .empty');
  await expect(empty).toHaveText('No MCP servers configured.');
  const add = app.getByRole('button', { name: 'Add a server', exact: true });
  await expect(add).toHaveCount(1);
  await add.click();
  await expect(app.getByRole('textbox', { name: 'Command' })).toBeFocused();
});

test('no_widgets: the empty user-widget line says how one is made and where it is approved', async ({ app }) => {
  await emptyExtensions(app);
  await goPage(app, 'layout');
  const line = app.locator('section[aria-labelledby="h-widgets"] .empty');
  await expect(line).toContainText('No user widgets yet.');
  await expect(line).toContainText('Ask an agent');
  await expect(line).toContainText('Widget library');
});

test('nothing_stashed: the empty stash menu says how a draft gets in', async ({ app, core }) => {
  const a = core.agent(core.project('a'), 'x', 'alpha');
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  const box = app.locator('.cbox:visible').first();
  await box.getByRole('button', { name: 'Saved drafts (0)' }).click();
  const none = box.locator('.composer-menu .none');
  await expect(none).toContainText('No saved drafts.');
  await expect(none).toContainText('Save this draft for later');
});

test('board_no_roles: the empty role menu offers + Card, which opens the card editor', async ({ app, core }) => {
  const board = await openBoard(app, core);
  await board.locator('.bstrip').getByRole('button', { name: '+ filter' }).click();
  const menu = board.getByRole('menu', { name: 'Role filter' });
  await expect(menu).toContainText('No roles on the board');
  await menu.getByRole('button', { name: '+ Card', exact: true }).click();
  await expect(menu).toBeHidden();
  await expect(app.getByRole('dialog', { name: 'New card' })).toBeVisible();
});

// The lists added after the two tickets above. Where no control in the window can fill a list, its one line says how it
// fills; where a control can, the case presses it.
chatTest('no_project_notes_lines: each empty project-notes card says how its lines get there', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  const notes = { place: s.cwd, started: 'started 2026-11-29 at the first handover', updated: Date.now(), decisions: [], roadmap: [], progress: [] };
  await stub(
    page,
    (r) => (r.op === 'team_list' ? { type: 'team', teammates: [{ id: 'lead-p', name: 'Lead', job: 'lead', kind: 'claude', project: s.cwd, lead: true }], bots: [], home: '' } : r.op === 'notes_read' ? { type: 'project_notes', notes: [notes], off: [] } : undefined),
    (frame) => {
      if (frame.event === 'snapshot') frame.sessions = frame.sessions!.map((x) => (x.project === s.cwd ? { ...x, teammate: 'lead-p' } : x));
    },
  );
  await openChat(page, s.id);
  await page.locator(`[data-notes-row="${s.cwd}"]`).click();
  const card = (name: string) => page.locator(`[data-notes-view="${s.cwd}"] [data-notes-card="${name}"] .nv-empty`);
  await expect(card('decisions')).toHaveText('No decisions yet. A line is written here each time you decide something for this project.');
  await expect(card('roadmap')).toHaveText('No milestones yet. The lead proposes them, and nothing is written before your yes.');
  await expect(card('progress')).toHaveText('Nothing logged yet. A line is added at each handover and each time the test command passes.');
});

test('digest_nothing_new: the read Digest says what will show there', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  // One line makes Home's Digest row; Mark read then leaves the page with nothing new.
  await stub(app, () => undefined, (frame) => {
    if (frame.response?.Ok?.type === 'daily') frame.response.Ok.digest.lines.push({ at: Date.now() - 60_000, group: 'schedules', text: 'Schedule ran: Release notes' });
  });
  await openWindow(app, {}, core);
  await app.keyboard.press('Meta+KeyK');
  await app.locator('#palette-list [data-command="digest.open"]').click();
  const page = app.locator('.dgv');
  await expect(page.locator('.dg-line')).toContainText('Schedule ran: Release notes');
  await page.getByRole('button', { name: 'Mark read', exact: true }).click();
  await expect(page.locator('.dg-empty')).toHaveText('Nothing new since then. Merges, reviews, schedule runs and suggestions show here as your agents work.');
});

test('no_trigger: the empty Triggers section says so under its own Add trigger, which opens the form', async ({ app, core }) => {
  core.shell(core.project('demo'), 'main');
  await openWindow(app);
  const section = (await openWidget(app)).locator('[data-triggers]');
  const empty = section.locator('.trig-note');
  await expect(empty).toHaveText('No triggers yet.');
  await section.getByRole('button', { name: 'Add trigger', exact: true }).click();
  await expect(section.getByRole('form', { name: 'New trigger' })).toBeVisible();
  await expect(section.getByText('No triggers yet.')).toHaveCount(0); // one way in at a time: the form replaces the line
});

test('no_plugins: the empty plugin list says how one gets there, and an empty catalogue says what it lists', async ({ app }) => {
  await stub(app, (r) => (r.op === 'plugin' && r.action?.do === 'catalog' ? { type: 'plugin_catalog', catalog: [] } : undefined));
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'plugins');
  await expect(app.locator('.plg-list [data-setting="plugins"] p')).toHaveText(['No plugins yet. Copy a plugin folder into the plugins folder, or make one with nunchiro plugin new <id>', 'Plugins folder: ~/.nunchiro/plugins']);
  await app.getByRole('button', { name: 'Browse plugins' }).click();
  await expect(app.locator('.plg-browse').getByText("No plugins in the catalogue yet. It lists the plugins published in Nunchiro's repository on GitHub.", { exact: true })).toBeVisible();
});

test('no_issues: the empty Issues tab says which repositories it reads', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  await stub(app, (r) => (r.op === 'pr_list' && r.issues ? { type: 'issues', issues: [], hint: null } : undefined));
  await openWindow(app, {}, core);
  await paletteCommand(app, 'Open the issue list');
  await expect(app.getByRole('dialog', { name: 'Pull request' }).locator('.pr-list')).toHaveText('No open issues in repositories where your agents opened PRs, or that you watch.');
});

test('no_bot: the empty Bots view says what a bot is; New bot opens its dialog', async ({ app }) => {
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  await expect(app.locator('[data-bots] .bots-none p')).toHaveText('No bot yet. A bot is a name and one sentence about its job.');
  await app.locator('[data-bots] [data-bots-new]').click();
  await expect(app.getByRole('dialog', { name: 'New bot' })).toBeVisible();
});

test('no_bot_topics: a bot with no topic file says when one gets written', async ({ app, core }) => {
  bom(core);
  fs.rmSync(path.join(dir(core), 'memory', 'mail-rules.md'));
  await openWindow(app, {}, core);
  const mem = await memoryTab(app);
  await expect(mem.getByRole('region', { name: 'Topic files' }).locator('.dim').last()).toHaveText('None yet. The bot writes one when an index line grows too long to keep in MEMORY.md.');
});

test('Home with no projects still offers its Conversation', async ({ app, core }) => {
  tokenClaude(core);
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }]);
  await openWindow(app, {}, core);
  await app.locator('.home-mate[data-mate="mate-chief"]').click();
  await app.locator('.shead [data-team-chip]').click();
  await expect(app.locator('.board').getByRole('button', { name: /^Conversation/ })).toBeVisible();
  await expect(app.locator('[data-add-leader]')).toHaveCount(0);
});

test('no_plugins_card_has_room_and_a_code_font', async ({ app }) => {
  await stub(app, (r) => (r.op === 'plugin' && r.action?.do === 'catalog' ? { type: 'plugin_catalog', catalog: [] } : undefined));
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'plugins');
  const card = app.locator('.plg-list [data-setting="plugins"]');
  await expect(card).toHaveClass(/\bsempty-card\b/);
  const pad = await card.evaluate((el) => parseFloat(getComputedStyle(el).paddingTop));
  expect(pad).toBeGreaterThanOrEqual(8);
  const fonts = await card.locator('code').evaluateAll((els) => els.map((el) => getComputedStyle(el).fontFamily));
  expect(fonts).toHaveLength(2); // the command and the plugins folder
  for (const font of fonts) {
    expect(font).not.toBe('monospace');
    expect(font).toMatch(/SF Mono|Menlo/);
  }
});
