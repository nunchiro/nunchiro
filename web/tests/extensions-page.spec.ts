// Settings > Agent extensions in the agents group. The core ops land in phase 2, so
// the window's `extensions_list` and `widget_list` requests are answered here; every other frame goes to the real core.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import type { Session } from '../src/types';
import { ownerOk } from './acp-fakes';
import { expect, openWindow, test } from './fixtures';
import { extTab, goPage } from './settings-nav';

const LIST = {
  dir: '~/.nunchiro/extensions/',
  items: [
    { id: 'nunchiro', name: 'Nunchiro skill', kind: 'skill', source: 'default' },
    { id: 'custom:lint-hook', name: 'lint-hook', kind: 'hook', source: 'custom' },
  ],
  mcp: [{ agent: 'claude', name: 'github', command: ['/Users/me/.local/bin/gh-mcp', '--stdio'], env: ['GITHUB_TOKEN'] }],
  own: [],
};
const WIDGETS = {
  enabled: true,
  unavailable: null,
  web_enabled: true,
  widgets: [
    { name: 'clock', state: 'approved', kind: 'script', author: 'me', interval_secs: 60, error: null },
    { name: 'weather', state: 'changed', kind: 'web', author: 'me', interval_secs: null, error: null },
  ],
};
const STUB: Record<string, unknown> = { extensions_list: LIST, widget_list: { list: WIDGETS } };

/** Answers the stubbed ops from the window; the rest passes through. */
async function stub(app: Page, over: Record<string, unknown> = {}, seen: { op: string; command?: string[] }[] = [], seat?: Partial<Session>) {
  const answers = { ...STUB, ...over };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const op = msg?.request?.op as string | undefined;
      if (op) seen.push(msg.request);
      if (op && op in answers) return ws.send(JSON.stringify({ id: msg.id, response: { Ok: answers[op] } }));
      server.send(m);
    });
    server.onMessage((m) => {
      // Sends every session as another kind of seat, as another core would.
      const frame = seat && typeof m === 'string' ? (JSON.parse(m) as { event?: string; sessions?: Session[] }) : null;
      if (frame?.event === 'snapshot' && frame.sessions) return ws.send(JSON.stringify({ ...frame, sessions: frame.sessions.map((x) => ({ ...x, ...seat })) }));
      ws.send(m);
    });
  });
}

/** The visible route: the Settings button, the page's section in the rail, then its fold. */
async function openExtensions(app: Page) {
  await app.getByRole('button', { name: 'Settings', exact: true }).click();
  await goPage(app, 'Extensions');
  await expect(app.locator('.settings .phd h1')).toHaveText('Extensions');
}
const widgets = (app: Page) => app.locator('section[aria-labelledby="h-widgets"]');
async function openWidgets(app: Page) {
  await app.getByRole('button', { name: 'Settings', exact: true }).click();
  await goPage(app, 'layout');
}

test('extensions_page_in_agents_group: the page is under Agents and shows skills, hooks and read-only MCP on their tabs', async ({ app }) => {
  await stub(app);
  await openWindow(app);
  await openExtensions(app);
  const nav = app.getByRole('navigation', { name: 'Settings pages' });
  await expect(nav.locator('button[data-page="extensions"]')).toHaveAttribute('aria-current', 'page');
  await expect(nav.getByRole('group', { name: 'Agents' }).locator('button[data-page] .lab')).toHaveText([
    'Providers',
    'Usage',
    'Model routing',
    'Permissions & Approvals',
    'Browser',
    'Notes',
    'Extensions',
    'Nunchiro plugins',
  ]);
  await expect(app.locator('.settings').getByRole('tab')).toHaveText(['Skills', 'Hooks', 'Agent plugins', 'MCP']);
  // The shipped skill sits in the Nunchiro defaults card, on; custom folders are listed by kind, off by default.
  const base = app.getByRole('region', { name: 'Nunchiro defaults' });
  await expect(base.getByRole('switch', { name: 'Nunchiro skill' })).toBeChecked();
  await expect(base.getByRole('switch')).toHaveCount(2);
  await expect(app.locator('section[aria-labelledby="h-ext-skills"]').getByRole('switch')).toHaveCount(0);
  await extTab(app, 'Hooks');
  await expect(base.getByRole('switch')).toHaveCount(1);
  const hooks = app.locator('section[aria-labelledby="h-ext-hooks"]');
  await expect(hooks.getByRole('switch')).toHaveCount(1);
  await expect(hooks.getByRole('switch', { name: 'lint-hook' })).not.toBeChecked();
  await expect(app.getByRole('heading', { name: 'Your extensions' })).toBeVisible();
  // MCP: listed with the env name only, and no remove control on the agent's own server.
  await extTab(app, 'MCP');
  await expect(base).toBeHidden();
  const mcp = app.locator('[data-mcp="agents"]');
  await expect(mcp).toContainText('github');
  await expect(mcp).toContainText('GITHUB_TOKEN');
  await expect(mcp.getByRole('button')).toHaveCount(0);
  // The home folder reads as ~, as everywhere else in the app.
  await expect(mcp).toContainText('claude: ~/.local/bin/gh-mcp --stdio');
  await expect(mcp).not.toContainText('/Users/');
});

test('extensions_tabs_by_keyboard: arrows, Home and End move between the tabs and keep the focus on them', async ({ app }) => {
  await stub(app);
  await openWindow(app);
  await openExtensions(app);
  const tab = (name: string) => app.locator('.settings').getByRole('tab', { name, exact: true });
  await tab('Skills').focus();
  for (const [key, name] of [['ArrowRight', 'Hooks'], ['End', 'MCP'], ['ArrowRight', 'Skills'], ['ArrowLeft', 'MCP'], ['Home', 'Skills']] as const) {
    await app.keyboard.press(key);
    await expect(tab(name)).toBeFocused();
    await expect(tab(name)).toHaveAttribute('aria-selected', 'true');
  }
  await expect(app.locator('.settings > nav button[data-page="extensions"]')).toHaveAttribute('aria-current', 'page');
});

test('extensions_reach_dots: each row says which agents get it, only as far as a launch passes it', async ({ app }) => {
  await stub(app, { extensions_list: { ...LIST, mcp: [...LIST.mcp, { agent: 'codex', name: 'docs', command: ['docs-mcp'], env: [] }], own: [{ agent: 'nunchiro', name: 'mine', command: ['mine-mcp'], env: [] }] } });
  await openWindow(app);
  await openExtensions(app);
  const reach = (row: string) => app.locator(`[data-row="${row}"]`).getByRole('img', { name: /Claude/ });
  await expect(reach('ext:nunchiro')).toHaveAccessibleName('Works with: Claude. Not with: Antigravity, Codex');
  await extTab(app, 'Hooks');
  await expect(reach('ext:nunchiro-hooks')).toHaveAccessibleName('Works with: Claude. In part: Codex. Not with: Antigravity');
  await expect(reach('ext:custom:lint-hook')).toHaveAccessibleName('Works with: Claude. Not with: Antigravity, Codex');
  await extTab(app, 'MCP');
  const server = (list: string, name: string) => app.locator(`[data-mcp="${list}"] .srow`, { hasText: name }).getByRole('img', { name: /Claude|Codex/ });
  await expect(server('agents', 'github')).toHaveAccessibleName('Works with: Claude. Not with: Antigravity, Codex');
  await expect(server('agents', 'docs')).toHaveAccessibleName('Works with: Codex. Not with: Claude, Antigravity');
  await expect(server('own', 'mine')).toHaveAccessibleName('Works with: Claude, Codex. Not with: Antigravity');
});

test('mcp_removed_says_restart: removing a server of yours says running sessions keep it, with a way to start anew', async ({ app }) => {
  const mine = { agent: 'nunchiro', name: 'mine', command: ['mine-mcp'], env: [] };
  await stub(app, { extensions_list: { ...LIST, own: [mine] }, extensions_mcp_remove: { ...LIST, own: [] } });
  await openWindow(app);
  await openExtensions(app);
  await extTab(app, 'MCP');
  const own = app.locator('[data-mcp="own"]');
  await expect(own.getByRole('status')).toHaveCount(0);
  await own.getByRole('button', { name: 'Remove mine' }).click();
  await expect(own.getByRole('status')).toHaveText('Removed mine. A running session that already has it keeps it until it restarts.');
  await expect(own.getByRole('button', { name: 'New session' })).toBeVisible();
});

test('agent_config_too_large_is_named_not_empty: a config past the core read cap shows its size, not "No MCP servers"', async ({ app }) => {
  await stub(app, { extensions_list: { ...LIST, mcp: [], mcp_too_large: [{ file: '~/.claude.json', bytes: 20 * 2 ** 20 }] } });
  await openWindow(app);
  await openExtensions(app);
  await extTab(app, 'MCP');
  const mcp = app.locator('[data-mcp="agents"]');
  await expect(mcp).toContainText('~/.claude.json is too large to read (20 MB).');
  await expect(mcp).not.toContainText('No MCP servers configured');
});

test('widgets_section_links_library_and_shows_approval_read_only: the link opens the Widget library; states are text', async ({ app }) => {
  await stub(app);
  await openWindow(app);
  await openWidgets(app);
  await expect(widgets(app).locator('[data-row="widget:clock"]')).toContainText('approved');
  await expect(widgets(app).locator('[data-row="widget:weather"]')).toContainText('changed since approval');
  await widgets(app).getByRole('button', { name: 'Open Widget library' }).click();
  await expect(app.getByRole('complementary', { name: 'Widget library' })).toBeVisible();
  // Look 1117 v16 C: Settings closes first, so the edit bar (Done, Cancel) is not left behind the sheet.
  await expect(app.getByRole('dialog', { name: 'Settings' })).toBeHidden();
});

// F24: an old core answers an op it does not know with this fixed refusal; the window never shows it raw.
test('old_core_refusal_reads_as_a_plain_sentence: an op the core does not know says the core is older', async ({ app }) => {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op === 'extensions_list') return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'malformed request' } }));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await openWindow(app);
  await openExtensions(app);
  await expect(app.getByText("The background service is older than this window").first()).toBeVisible();
  await expect(app.getByText('malformed request')).toHaveCount(0);
});

// F24: a kept old core is named in plain words, and the notice leaves with the boot the shell hands after the swap.
test('kept_core_notice_leaves_when_the_core_is_replaced: the toast follows the boot object', async ({ app }) => {
  await openWindow(app, { coreKept: true });
  const notice = app.locator('.toast', { hasText: 'the old background service still runs' });
  await expect(notice).toBeVisible();
  await app.evaluate(() => {
    window.__NUNCHIRO__ = { ...window.__NUNCHIRO__!, coreKept: false };
    window.dispatchEvent(new Event('nunchiro:boot'));
  });
  await expect(notice).toHaveCount(0);
});

test('widgets_section_has_no_toggle: no switch, checkbox or approve control in the widgets section', async ({ app }) => {
  await stub(app);
  await openWindow(app);
  await openWidgets(app);
  await expect(widgets(app).locator('[data-row^="widget:"]')).toHaveCount(2);
  await expect(widgets(app).locator('[data-row^="widget:"]').getByRole('switch')).toHaveCount(0);
  await expect(widgets(app).getByRole('checkbox')).toHaveCount(0);
  await expect(widgets(app).getByRole('button')).toHaveCount(1); // the library link alone
  await expect(widgets(app).getByRole('switch')).toHaveCount(1); // the script widgets switch alone
});

test('mcp_command_keeps_quotes_and_spaces_as_arguments: the core gets the exact words and the row reads back to them', async ({ app }) => {
  const words = ['/Applications/My Tools/srv', '--name', 'a b', "it's", '--x=1'];
  const frames: { op: string; command?: string[] }[] = [];
  await stub(app, { extensions_mcp_add: { ...LIST, own: [{ agent: 'nunchiro', name: 'srv', command: words, env: [] }] } }, frames);
  await openWindow(app);
  await openExtensions(app);
  await extTab(app, 'MCP');
  const own = app.locator('[data-mcp="own"]');
  await own.getByRole('textbox', { name: 'Server name' }).fill('srv');
  const command = own.getByRole('textbox', { name: 'Command' });
  const add = own.getByRole('button', { name: 'Add for Nunchiro sessions' });
  // An unclosed quote is refused, not split into guessed words.
  await command.fill('/bin/srv "a b');
  await expect(own.locator('[data-field="mcp-problem"]')).toHaveText('The command line has an unclosed quote.');
  await expect(add).toBeDisabled();
  await command.fill(`"/Applications/My Tools/srv" --name 'a b' "it's" --x=1`);
  await add.click();
  await expect.poll(() => frames.find((f) => f.op === 'extensions_mcp_add')?.command).toEqual(words);
  await expect(own).toContainText(String.raw`nunchiro: '/Applications/My Tools/srv' --name 'a b' 'it'\''s' --x=1`);
});

test('extensions_rows_reach_the_settings_search: a search result opens the page on its control', async ({ app }) => {
  await stub(app);
  await openWindow(app);
  await app.getByRole('button', { name: 'Settings', exact: true }).click();
  await app.getByRole('searchbox').fill('MCP servers');
  await app.getByRole('button', { name: /MCP servers/ }).first().click();
  await expect(app.locator('.settings .phd h1')).toHaveText('Extensions');
  await expect(app.locator('[data-mcp="own"]').getByRole('textbox', { name: 'Command' })).toBeFocused(); // ticket 1123: the one field comes first
});

// Ticket 391: the shipped skill's switch moved into the Nunchiro defaults card, and the custom rows still write the same list.
test('nunchiro_skill_off_survives_a_custom_toggle: turning a custom folder on keeps the shipped skill off', async ({ app, core }) => {
  await stub(app);
  await openWindow(app);
  await openExtensions(app);
  const stored = () => JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features?.['extensions.enabled'];
  // The switches follow the core's reply, so a click, then the stored value.
  await app.getByRole('region', { name: 'Nunchiro defaults' }).getByRole('switch', { name: 'Nunchiro skill' }).click();
  await expect.poll(stored).toEqual([]);
  await extTab(app, 'Hooks');
  await app.getByRole('switch', { name: 'lint-hook' }).click();
  await app.getByRole('alertdialog', { name: 'Turn on the hook “lint-hook”?' }).getByRole('button', { name: 'Turn on', exact: true }).click(); // ticket 456
  await expect.poll(stored).toEqual(['custom:lint-hook']);
  await extTab(app, 'Skills');
  await expect(app.getByRole('switch', { name: 'Nunchiro skill' })).not.toBeChecked();
});

// Ticket 991 C11: a skill the user made can be removed in the app: Remove asks first and says where the folder goes; the
// folder moves under extensions/.removed (files kept), the row leaves, and its switch is off first.
test('custom_item_remove_C11: Remove asks, then moves the folder aside and drops the row and its switch', async ({ app, core }) => {
  ownerOk(core, { op: 'extensions_skill_new', name: 'review', description: 'Checks a diff.', hook: false });
  ownerOk(core, { op: 'quit_settings', patch: { features: { 'extensions.enabled': ['nunchiro', 'custom:review'] }, extensions_confirmed: ['custom:review'] } });
  await openWindow(app);
  await openExtensions(app);
  await app.getByRole('button', { name: 'Remove review', exact: true }).click();
  const ask = app.getByRole('group', { name: 'Remove review', exact: true });
  await expect(ask).toContainText('extensions/.removed, so its files are kept');
  await ask.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(app.getByRole('switch', { name: 'review' })).toHaveCount(0);
  const removed = fs.readdirSync(path.join(core.home, 'extensions/.removed'));
  expect(removed).toHaveLength(1);
  expect(fs.existsSync(path.join(core.home, 'extensions/.removed', removed[0], 'skills/review/SKILL.md'))).toBe(true);
  const stored = JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features?.['extensions.enabled'];
  expect(stored).toEqual(['nunchiro']);
});

const RESTART_SEATS: [string, Partial<Session>, number][] = [
  ['claude', {}, 1],
  ['ACP', { kind: 'acp', acp_agent: 'antigravity' }, 0],
  ['Home-locked claude', { home_lock: true }, 0],
];
for (const [seat, patch, offered] of RESTART_SEATS) {
  test(`mcp_restart_keep: ${seat} seat ${offered ? 'is offered' : 'is not offered'} a restart for a server of all projects`, async ({ app, core }) => {
    core.cli('session', 'start', '--kind', 'claude', '--project', core.project('api-server'), '--label', 'api-server');
    const added = { agent: 'nunchiro', name: 'srv', command: ['srv-mcp'], env: [] };
    await stub(app, { extensions_mcp_add: { ...LIST, own: [added] } }, [], patch);
    await openWindow(app, {}, core);
    await app.locator('.grp[data-project="api-server"] .row.head .n b').click(); // the project's only session
    await openExtensions(app);
    await extTab(app, 'MCP');
    const own = app.locator('[data-mcp="own"]');
    await own.getByRole('textbox', { name: 'Server name' }).fill('srv');
    await own.getByRole('textbox', { name: 'Command' }).fill('srv-mcp');
    await own.getByRole('button', { name: 'Add for Nunchiro sessions' }).click();
    await expect(own.getByRole('button', { name: 'New session' })).toBeVisible();
    await expect(own.getByRole('button', { name: /^Restart .* with it$/ })).toHaveCount(offered);
  });
}

test('mcp_changed_outside_reaches_no_agent: a server edited outside Nunchiro shows no reach until added again', async ({ app }) => {
  await stub(app, { extensions_list: { ...LIST, own: [{ agent: 'nunchiro', name: 'mine', command: ['mine-mcp'], env: [], changed: true }] } });
  await openWindow(app);
  await openExtensions(app);
  await extTab(app, 'MCP');
  await expect(app.locator('[data-mcp="own"] .srow', { hasText: 'mine' }).getByRole('img', { name: /Claude/ })).toHaveAccessibleName('Not with: Claude, Antigravity, Codex');
});

test('widgets_read_error_is_said_not_empty: a failed widget read shows the error, not "no widgets"', async ({ app }) => {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op === 'widget_list') return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'widget folder is unreadable' } }));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await openWindow(app);
  await openWidgets(app);
  await expect(widgets(app)).toContainText('widget folder is unreadable');
  await expect(widgets(app).locator('.empty')).toHaveCount(0);
});
