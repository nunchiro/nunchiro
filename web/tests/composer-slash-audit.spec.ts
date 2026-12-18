// OD28-01f: the `/` menu lists the agent CLIs' current commands (web/src/chat/slashCommands.ts, sources in its head
// comment). A command whose answer only the agent's terminal can draw carries an "Opens terminal" badge, so the terminal
// never appears without warning; a command Nunchiro has its own view for opens that view instead of reaching the agent.
import type { Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, openWindow, REPO, test } from './fixtures';
import { EN } from './i18n-tables';
import { record } from './usage-seed';
import { SLASH_COMMANDS } from '../src/chat/slashCommands';

function setup(core: Core, kind: 'claude' | 'codex') {
  const p = core.project(`slash-${kind}`);
  execFileSync('git', ['init', '-q'], { cwd: p });
  if (kind === 'codex') fs.copyFileSync(path.join(REPO, 'crates/nunchiro/tests/fixtures/codex'), path.join(core.home, 'bin/codex'));
  return core.cli('session', 'start', '--kind', kind, '--project', p, '--label', kind).session as { id: string };
}

/** Every request the window sends, in order. */
async function spy(app: Page) {
  const sent: { op: string }[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      if (typeof m === 'string' && JSON.parse(m).request) sent.push(JSON.parse(m).request);
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return sent;
}

const ta = (app: Page) => app.locator('.cbox').first().locator('textarea:not(.hoff-edit)');
const slash = (app: Page) => app.getByRole('listbox', { name: 'Commands and skills' });
const opt = (app: Page, name: RegExp) => slash(app).getByRole('option', { name });
const isSend = (r: { op: string }) => r.op === 'send_text' || r.op === 'send_keys';

test('slash_table_keys_exist: every command row has an English hint and one name per agent', () => {
  for (const [kind, list] of Object.entries(SLASH_COMMANDS)) {
    const names = list.flatMap((c) => [c.name, ...(c.aliases ?? [])]);
    expect(names.filter((n, i) => names.indexOf(n) !== i), kind).toEqual([]);
    expect(list.filter((c) => !(c.hint in EN)).map((c) => c.name), kind).toEqual([]);
  }
  // Gone from the CLIs: Codex 0.178 has no /approvals (now /permissions) and no /undo.
  expect(SLASH_COMMANDS.codex.map((c) => c.name)).not.toContain('approvals');
  expect(SLASH_COMMANDS.codex.map((c) => c.name)).not.toContain('undo');
});

test('slash_usage_matches: /usage and the commands Claude Code added since the old list are offered', async ({ app, core }) => {
  setup(core, 'claude');
  await openWindow(app);
  await ta(app).click();
  for (const name of ['usage', 'effort', 'fast', 'plan']) {
    await ta(app).fill('');
    await ta(app).pressSequentially(`/${name}`);
    await expect(opt(app, new RegExp(`^/${name} `))).toBeVisible();
    await expect(slash(app)).not.toContainText('No match');
  }
  // An alias finds its command under the name typed.
  await ta(app).fill('');
  await ta(app).pressSequentially('/stats');
  await expect(opt(app, /^\/stats/)).toBeVisible();
});

test('slash_tui_command_badged: a command that draws a terminal panel says so; a chat command does not', async ({ app, core }) => {
  setup(core, 'claude');
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('/mcp');
  await expect(opt(app, /^\/mcp/)).toContainText('Opens terminal');
  await ta(app).fill('');
  await ta(app).pressSequentially('/context');
  await expect(opt(app, /^\/context/)).toBeVisible();
  await expect(opt(app, /^\/context/)).not.toContainText('Opens terminal');
});

test('slash_config_opens_settings: /config opens Nunchiro Settings and sends nothing to the agent', async ({ app, core }) => {
  setup(core, 'claude');
  const sent = await spy(app);
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('/config');
  await expect(opt(app, /^\/config/)).toContainText('Opens Settings');
  await ta(app).press('Enter');
  await expect(app.getByRole('dialog', { name: 'Settings' })).toBeVisible();
  await expect(ta(app)).toHaveValue('');
  expect(sent.some(isSend)).toBe(false);
});

test('slash_usage_opens_usage_popover: /usage opens the status bar Usage popover, for Claude and Codex', async ({ app, core }) => {
  record(core, 30);
  const c = setup(core, 'claude');
  const x = setup(core, 'codex');
  const sent = await spy(app);
  await openWindow(app);
  for (const s of [c, x]) {
    await app.locator(`button.row.wt2[data-menu-session="${s.id}"]`).click();
    await ta(app).click();
    await ta(app).pressSequentially('/usage');
    await expect(opt(app, /^\/usage /)).toContainText('Opens Usage');
    await opt(app, /^\/usage /).click();
    await expect(app.getByRole('dialog', { name: 'Usage' })).toBeVisible();
    await expect(ta(app)).toHaveValue('');
    await app.keyboard.press('Escape');
    await expect(app.getByRole('dialog', { name: 'Usage' })).toHaveCount(0);
  }
  expect(sent.some(isSend)).toBe(false);
});

test('slash_codex_current_list: Codex offers /permissions with the badge and no longer /approvals', async ({ app, core }) => {
  setup(core, 'codex');
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('/approvals');
  await expect(slash(app)).toContainText('No match');
  await ta(app).fill('');
  await ta(app).pressSequentially('/permissions');
  await expect(opt(app, /^\/permissions/)).toContainText('Opens terminal');
});
