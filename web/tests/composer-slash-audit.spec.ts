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

// `quiet`: the fake claude asks no first question (composer-menus.spec.ts), so a send goes straight to it.
function setup(core: Core, kind: 'claude' | 'codex', quiet = false) {
  const p = core.project(`slash-${kind}`);
  execFileSync('git', ['init', '-q'], { cwd: p });
  if (kind === 'codex') fs.copyFileSync(path.join(REPO, 'crates/nunchiro/tests/fixtures/codex'), path.join(core.home, 'bin/codex'));
  return core.cli('session', 'start', '--kind', kind, '--project', p, '--label', kind, ...(quiet ? ['--model', 'never'] : [])).session as { id: string };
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

const put = (dir: string, rel: string, text: string) => {
  fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
  fs.writeFileSync(path.join(dir, rel), text);
};
const settings = (app: Page) => app.getByRole('dialog', { name: 'Settings' });
const usage = (app: Page) => app.getByRole('dialog', { name: 'Usage' });

test('slash_alias_picks: /cost and /stats open Usage, /settings opens Settings, /new is written into the box', async ({ app, core }) => {
  record(core, 30);
  setup(core, 'claude');
  const sent = await spy(app);
  await openWindow(app);
  for (const name of ['cost', 'stats']) {
    await ta(app).click();
    await ta(app).pressSequentially(`/${name}`);
    await expect(opt(app, new RegExp(`^/${name} `))).toContainText('Opens Usage');
    await ta(app).press('Enter');
    await expect(usage(app)).toBeVisible();
    await expect(ta(app)).toHaveValue('');
    await app.keyboard.press('Escape');
    await expect(usage(app)).toHaveCount(0);
  }
  await ta(app).click();
  await ta(app).pressSequentially('/settings');
  await expect(opt(app, /^\/settings /)).toContainText('Opens Settings');
  await opt(app, /^\/settings /).click();
  await expect(settings(app)).toBeVisible();
  await expect(ta(app)).toHaveValue('');
  await app.keyboard.press('Escape');
  await expect(settings(app)).toHaveCount(0);
  await ta(app).click();
  await ta(app).pressSequentially('/new');
  await ta(app).press('Enter');
  await expect(ta(app)).toHaveValue('/new ');
  expect(sent.some(isSend)).toBe(false);
});

test('slash_usage_falls_back_to_settings: with no usage block shown, /usage opens Settings on Usage', async ({ app, core }) => {
  record(core, 30);
  setup(core, 'claude');
  await openWindow(app);
  await app.addStyleTag({ content: '.status .usg { display: none !important; }' });
  await ta(app).click();
  await ta(app).pressSequentially('/usage');
  await ta(app).press('Enter');
  await expect(settings(app)).toBeVisible();
  await expect(app.locator('.settings .phd h1')).toHaveText('Usage');
  await expect(usage(app)).toHaveCount(0);
});

test('slash_usage_focuses_open_popover: a /usage while the popover is already open moves focus into it', async ({ app, core }) => {
  record(core, 30);
  setup(core, 'claude');
  await openWindow(app);
  await app.locator('.status button.usg').click();
  await expect(usage(app)).toBeVisible();
  await ta(app).focus(); // no pointerdown: the popover stays open
  await ta(app).pressSequentially('/usage');
  await ta(app).press('Enter');
  await expect(usage(app)).toBeFocused();
  await expect(ta(app)).toHaveValue('');
});

test('slash_project_rows_beside_builtin: a project command or skill named like a built-in keeps its own row', async ({ app, core }) => {
  setup(core, 'claude');
  const p = core.project('slash-claude');
  for (const n of ['usage', 'config', 'plan', 'diff', 'focus']) put(p, `.claude/commands/${n}.md`, `# ${n}\n`);
  put(p, '.claude/skills/plan/SKILL.md', '# plan\n');
  const sent = await spy(app);
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('/plan');
  const cmds = slash(app).getByRole('group', { name: 'Commands' });
  await expect(cmds.getByRole('option', { name: /^\/plan / })).toHaveCount(2);
  await expect(cmds.getByRole('option', { name: /^\/plan Project command/ })).toBeVisible();
  await expect(slash(app).getByRole('group', { name: 'Skills' }).getByRole('option', { name: /^\/plan / })).toHaveCount(1);
  for (const n of ['diff', 'focus']) {
    await ta(app).fill('');
    await ta(app).pressSequentially(`/${n}`);
    await expect(cmds.getByRole('option', { name: new RegExp(`^/${n} `) })).toHaveCount(2);
    const own = cmds.getByRole('option', { name: new RegExp(`^/${n} Project command`) });
    await expect(own).toBeVisible();
    await expect(own).not.toContainText('Opens terminal'); // the badge is the built-in row's
  }
  for (const n of ['usage', 'config']) {
    await ta(app).fill('');
    await ta(app).pressSequentially(`/${n}`);
    const own = cmds.getByRole('option', { name: new RegExp(`^/${n} Project command`) });
    await expect(own).not.toContainText('Opens');
    await own.click(); // the project's command is written into the box, not routed to Nunchiro's view
    await expect(ta(app)).toHaveValue(`/${n} `);
    await expect(settings(app)).toHaveCount(0);
    await expect(usage(app)).toHaveCount(0);
  }
  expect(sent.some(isSend)).toBe(false);
});

test('slash_alias_collision_rows: a project command named like a built-in alias is its own row, never a twin', async ({ app, core }) => {
  setup(core, 'claude');
  put(core.project('slash-claude'), '.claude/commands/stats.md', '# stats\n');
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('/st');
  await ta(app).pressSequentially('ats');
  await ta(app).press('Backspace');
  await ta(app).pressSequentially('s');
  const rows = opt(app, /^\/stats /);
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toContainText('Opens Usage');
  await expect(rows.nth(1)).toContainText('Project command');
  const ids = await rows.evaluateAll((els) => els.map((e) => e.id));
  expect(new Set(ids).size).toBe(2);
  await rows.nth(1).click();
  await expect(ta(app)).toHaveValue('/stats ');
});

test('slash_typed_native_send: a typed /config, /usage or alias sent with Enter opens the view and sends nothing', async ({ app, core }) => {
  record(core, 30);
  setup(core, 'claude');
  const sent = await spy(app);
  await openWindow(app);
  const typed = async (text: string) => {
    await ta(app).click();
    await ta(app).fill(text);
    if (!text.endsWith(' ')) await ta(app).press('Escape'); // the menu closes; the text stays
    await ta(app).press('Enter');
    await expect(ta(app)).toHaveValue('');
  };
  for (const text of ['/config', '/config ', '/settings ']) {
    await typed(text);
    await expect(settings(app)).toBeVisible();
    await app.keyboard.press('Escape');
    await expect(settings(app)).toHaveCount(0);
  }
  for (const text of ['/usage ', '/cost', '/stats ']) {
    await typed(text);
    await expect(usage(app)).toBeVisible();
    await app.keyboard.press('Escape');
    await expect(usage(app)).toHaveCount(0);
  }
  expect(sent.some(isSend)).toBe(false);
});

test('slash_typed_native_own_command: a typed /config goes to the agent when the project has its own /config', async ({ app, core }) => {
  setup(core, 'claude', true);
  put(core.project('slash-claude'), '.claude/commands/config.md', '# config\n');
  const sent = await spy(app);
  await openWindow(app);
  // A send while the agent is still starting is held (held.ts); this one is meant to go straight in.
  await expect.poll(() => (core.cli('session', 'list') as { sessions: { starting?: boolean }[] }).sessions[0].starting ?? false).toBe(false);
  await ta(app).click();
  await ta(app).fill('/config ');
  await ta(app).press('Enter');
  await expect.poll(() => sent.some(isSend)).toBe(true);
  await expect(settings(app)).toHaveCount(0);
});
