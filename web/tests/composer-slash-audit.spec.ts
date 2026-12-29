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
import { panelCommand, startsCommand } from '../src/chat/panelCommands';
import { nativeCommand, SLASH_COMMANDS } from '../src/chat/slashCommands';

// `quiet`: the fake claude asks no first question (composer-menus.spec.ts), so a send goes straight to it.
function setup(core: Core, kind: 'claude' | 'codex', quiet = false) {
  const p = core.project(`slash-${kind}`);
  execFileSync('git', ['init', '-q'], { cwd: p });
  if (kind === 'codex') fs.copyFileSync(path.join(REPO, 'crates/nunchiro/tests/fixtures/codex'), path.join(core.home, 'bin/codex'));
  return core.cli('session', 'start', '--kind', kind, '--project', p, '--label', kind, ...(quiet ? ['--model', 'never'] : [])).session as { id: string };
}

/** Every request the window sends, in order. `lag.ms` delays the reads of the project's and the user's own commands
 *  (Infinity: never answered). */
type Req = { op: string; id?: string; text?: string };
async function spy(app: Page, lag = { ms: 0 }) {
  const sent: Req[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const req = typeof m === 'string' ? JSON.parse(m).request : undefined;
      if (req) sent.push(req);
      const ms = req && (req.op === 'files_list' || req.op === 'user_commands') ? lag.ms : 0;
      if (!ms) server.send(m);
      else if (ms < Infinity) setTimeout(() => server.send(m), ms);
    });
    server.onMessage((m) => ws.send(m));
  });
  return sent;
}

const ta = (app: Page) => app.locator('.cbox').first().locator('textarea:not(.hoff-edit)');
/** Each session here is the only one of its project: the project's head opens it. */
const openProject = (app: Page, name: string) => app.locator(`.grp[data-project="${name}"] .row.head .n b`).click();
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

test('slash_config_is_the_agents_own: Claude takes /config and /settings itself, in its terminal; Codex takes /config', () => {
  for (const text of ['/config', '/settings']) {
    expect(nativeCommand('claude', text), text).toBeNull();
    expect(panelCommand('claude', text), text).toBe(true);
  }
  expect(nativeCommand('codex', '/config')).toBeNull();
  expect(panelCommand('codex', '/config')).toBe(true);
  // Codex has no /settings: plain text to it, and no panel follows.
  expect(nativeCommand('codex', '/settings')).toBeNull();
  expect(panelCommand('codex', '/settings')).toBe(false);
});

test('panel_commands_are_the_list: each command that the menu marks "Opens terminal" opens it, by every name', () => {
  for (const kind of ['claude', 'codex'] as const)
    for (const c of SLASH_COMMANDS[kind])
      for (const name of [c.name, ...(c.aliases ?? [])]) {
        expect(panelCommand(kind, `/${name}`), `${kind} /${name}`).toBe(c.opens === 'terminal');
        expect(panelCommand(kind, `/${name} words`), `${kind} /${name} words`).toBe(false);
      }
});

test('no_command_lost_its_terminal: every command that opened the terminal before the lists became one still does', () => {
  const before = {
    claude: ['add-dir', 'agents', 'config', 'doctor', 'help', 'hooks', 'ide', 'login', 'logout', 'mcp', 'memory', 'model', 'permissions', 'plugin', 'resume', 'rewind', 'settings', 'status'],
    codex: ['approvals', 'config', 'model', 'resume', 'review'],
  };
  for (const [kind, names] of Object.entries(before)) expect(names.filter((n) => !panelCommand(kind, `/${n}`)), kind).toEqual([]);
  expect(panelCommand('claude', '/checkup')).toBe(true); // the other name of /doctor
});

test('slash_terminal_marked: the menu says "Opens terminal" for /add-dir, /agents and /doctor', async ({ app, core }) => {
  setup(core, 'claude');
  await openWindow(app);
  await ta(app).click();
  for (const name of ['add-dir', 'agents', 'doctor']) {
    await ta(app).fill('');
    await ta(app).pressSequentially(`/${name}`);
    await expect(opt(app, new RegExp(`^/${name} `))).toContainText('Opens terminal');
  }
});

test('starts_command: the first word is a command of this agent, or the message begins with "!"', () => {
  for (const [kind, texts] of Object.entries({ claude: ['/config', '/settings', '/compact keep the names', '/compact\nkeep', '!ls'], codex: ['/config', '/approvals', '!ls'] }))
    for (const text of texts) expect(startsCommand(kind, text), `${kind} ${text}`).toBe(true);
  for (const kind of ['claude', 'codex', 'acp', 'shell'])
    for (const text of ['', 'hello', 'use /config', '/tmp is full', '/Applications contains two copies', '/Users/me/notes.md', '/my-skill words', '/plugin:skill words']) expect(startsCommand(kind, text), `${kind} ${text}`).toBe(false);
  // An ACP agent has no list here and no shell mode.
  for (const text of ['/config', '!ls']) expect(startsCommand('acp', text), text).toBe(false);
});

test('slash_usage_opens_usage_popover: /usage opens the status bar Usage popover, for Claude and Codex', async ({ app, core }) => {
  record(core, 30);
  const c = setup(core, 'claude');
  const x = setup(core, 'codex');
  const sent = await spy(app);
  await openWindow(app);
  for (const s of [c, x]) {
    await openProject(app, s.id === c.id ? 'slash-claude' : 'slash-codex');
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
/** The window has read the project's and the user's own commands: the menu shows the project's `row` (a typed command
 *  is sent to the agent until then, never taken as Nunchiro's). */
async function ownRead(app: Page, name = 'ready', hint = 'Project command') {
  await ta(app).click();
  await ta(app).fill('');
  await ta(app).pressSequentially(`/${name}`);
  await expect(opt(app, new RegExp(`^/${name} ${hint}`))).toBeVisible();
  await ta(app).fill('');
}
/** A quiet session has shown its input box: a first message goes straight in, not held (held.ts). */
const started = (core: Core) => expect.poll(() => (core.cli('session', 'list') as { sessions: { starting?: boolean }[] }).sessions.every((s) => !s.starting)).toBe(true);
const sends = (sent: Req[]) => sent.filter(isSend);
const sideTerm = (app: Page, id: string) => app.locator(`[data-side-pane] .term[data-session="${id}"]`);
/** `text` reached the agent once, with one Enter; the side terminal shows its panel and Nunchiro's Settings stay closed. */
async function wentToAgent(app: Page, sent: Req[], id: string, text: string) {
  await expect(sideTerm(app, id)).toBeVisible();
  await expect.poll(() => sends(sent).filter((r) => r.op === 'send_keys').length).toBe(1);
  await app.waitForTimeout(1000); // a second send would follow the first one's 120 ms Enter gap
  expect(sends(sent).map((r) => [r.op, r.id, r.text])).toEqual([['send_text', id, text], ['send_keys', id, undefined]]);
  await expect(settings(app)).toHaveCount(0);
}

for (const name of ['config', 'settings']) {
  test(`slash_config_menu_pick: /${name} from the menu says it opens the terminal, and goes to Claude`, async ({ app, core }) => {
    const s = setup(core, 'claude', true);
    put(core.project('slash-claude'), '.claude/commands/ready.md', '# ready\n');
    const sent = await spy(app);
    await openWindow(app);
    await started(core);
    await ownRead(app);
    await ta(app).pressSequentially(`/${name}`);
    await expect(opt(app, new RegExp(`^/${name} `))).toContainText('Opens terminal');
    await opt(app, new RegExp(`^/${name} `)).click();
    await expect(ta(app)).toHaveValue(`/${name} `);
    await expect(sideTerm(app, s.id)).toHaveCount(0);
    await ta(app).press('Enter');
    await wentToAgent(app, sent, s.id, `/${name}`);
  });

  test(`slash_config_typed: a typed /${name} goes to Claude and opens the side terminal`, async ({ app, core }) => {
    const s = setup(core, 'claude', true);
    put(core.project('slash-claude'), '.claude/commands/ready.md', '# ready\n');
    const sent = await spy(app);
    await openWindow(app);
    await started(core);
    await ownRead(app);
    await ta(app).fill(`/${name}`);
    await ta(app).press('Escape'); // the menu closes; the text stays
    await ta(app).press('Enter');
    await wentToAgent(app, sent, s.id, `/${name}`);
  });

  test(`slash_config_held: a first /${name} waits behind the first question, then goes to Claude once`, async ({ app, core }) => {
    const s = setup(core, 'claude'); // the fake asks a first question
    put(core.project('slash-claude'), '.claude/commands/ready.md', '# ready\n');
    const sent = await spy(app);
    await openWindow(app);
    await ownRead(app);
    await ta(app).fill(`/${name} `);
    await ta(app).press('Enter');
    const held = app.locator('.composer .queued.held');
    await expect(held).toContainText(`/${name}`);
    expect(sends(sent)).toEqual([]);
    await app.locator('.composer .deccard.docked [data-act="allow"]').press('Enter');
    await expect(held).toHaveCount(0);
    await wentToAgent(app, sent, s.id, `/${name}`);
  });
}

test('slash_config_codex_menu_pick: /config from the menu of a Codex session says it opens the terminal, and goes to Codex', async ({ app, core }) => {
  const s = setup(core, 'codex');
  const sent = await spy(app);
  await openWindow(app);
  await started(core);
  await ta(app).click();
  await ta(app).pressSequentially('/config');
  await expect(opt(app, /^\/config /)).toContainText('Opens terminal');
  await opt(app, /^\/config /).click();
  await expect(ta(app)).toHaveValue('/config ');
  await expect(sideTerm(app, s.id)).toHaveCount(0);
  await ta(app).press('Enter');
  await wentToAgent(app, sent, s.id, '/config');
});

test('slash_config_codex_typed: a typed /config goes to Codex and opens the side terminal', async ({ app, core }) => {
  const s = setup(core, 'codex');
  const sent = await spy(app);
  await openWindow(app);
  await started(core);
  await ta(app).click();
  await ta(app).fill('/config');
  await ta(app).press('Escape'); // the menu closes; the text stays
  await ta(app).press('Enter');
  await wentToAgent(app, sent, s.id, '/config');
});

test('slash_alias_picks: /cost and /stats open Usage, /new is written into the box', async ({ app, core }) => {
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

test('slash_typed_native_send: a typed /usage or alias sent with Enter opens the view and sends nothing', async ({ app, core }) => {
  record(core, 30);
  setup(core, 'claude');
  put(core.project('slash-claude'), '.claude/commands/ready.md', '# ready\n');
  const sent = await spy(app);
  await openWindow(app);
  await ownRead(app);
  const typed = async (text: string) => {
    await ta(app).click();
    await ta(app).fill(text);
    if (!text.endsWith(' ')) await ta(app).press('Escape'); // the menu closes; the text stays
    await ta(app).press('Enter');
    await expect(ta(app)).toHaveValue('');
  };
  for (const text of ['/usage', '/usage ', '/cost', '/stats ']) {
    await typed(text);
    await expect(usage(app)).toBeVisible();
    await app.keyboard.press('Escape');
    await expect(usage(app)).toHaveCount(0);
  }
  expect(sent.some(isSend)).toBe(false);
});

test('slash_typed_native_own_command: a typed /usage goes to the agent when the project has its own /usage', async ({ app, core }) => {
  setup(core, 'claude', true);
  put(core.project('slash-claude'), '.claude/commands/usage.md', '# usage\n');
  const sent = await spy(app);
  await openWindow(app);
  // A send while the agent is still starting is held (held.ts); this one is meant to go straight in.
  await started(core);
  await ownRead(app, 'usage');
  await ta(app).fill('/usage ');
  await ta(app).press('Enter');
  await expect.poll(() => sent.some(isSend)).toBe(true);
  await expect(usage(app)).toHaveCount(0);
});

test('slash_typed_native_own_skill: a typed /usage goes to the agent when the project has a skill named usage', async ({ app, core }) => {
  setup(core, 'claude', true);
  put(core.project('slash-claude'), '.claude/skills/usage/SKILL.md', '# usage\n');
  const sent = await spy(app);
  await openWindow(app);
  await started(core);
  await ownRead(app, 'usage', 'Project skill');
  await ta(app).fill('/usage ');
  await ta(app).press('Enter');
  await expect.poll(() => sends(sent).find((r) => r.op === 'send_text')?.text).toBe('/usage');
  await expect(usage(app)).toHaveCount(0);
});

test('slash_typed_double_enter: a second Enter on a typed native or own command sends one message, never an empty one', async ({ app, core }) => {
  record(core, 30);
  setup(core, 'claude', true);
  put(core.project('slash-claude'), '.claude/commands/stats.md', '# stats\n');
  const lag = { ms: 0 };
  const sent = await spy(app, lag);
  await openWindow(app);
  await started(core);
  await ownRead(app, 'stats');
  lag.ms = 600; // a read of the own commands on this Enter would leave the box full for both presses
  await ta(app).fill('/usage ');
  await ta(app).press('Enter');
  await ta(app).press('Enter');
  await expect(usage(app)).toBeVisible();
  await expect(ta(app)).toHaveValue('');
  await app.keyboard.press('Escape');
  await expect(usage(app)).toHaveCount(0);
  expect(sends(sent)).toEqual([]);
  await ta(app).click();
  await ta(app).fill('/stats ');
  await ta(app).press('Enter');
  await ta(app).press('Enter');
  await expect.poll(() => sends(sent).filter((r) => r.op === 'send_keys').length).toBe(1);
  await app.waitForTimeout(1500); // a second send would follow the first one's 120 ms Enter gap
  expect(sends(sent).filter((r) => r.op === 'send_text').map((r) => r.text)).toEqual(['/stats']);
  expect(sends(sent).filter((r) => r.op === 'send_keys')).toHaveLength(1);
});

test('slash_typed_then_tab_switch: Enter then a tab switch keeps the other tab draft in its box and sends none of it', async ({ app, core }) => {
  const a = setup(core, 'claude', true);
  put(core.project('slash-claude'), '.claude/commands/stats.md', '# stats\n');
  const pb = core.project('slash-other');
  execFileSync('git', ['init', '-q'], { cwd: pb });
  const b = core.cli('session', 'start', '--kind', 'claude', '--project', pb, '--label', 'other', '--model', 'never').session as { id: string };
  const lag = { ms: 0 };
  const sent = await spy(app, lag);
  await openWindow(app);
  await started(core);
  const tab = (id: string) => openProject(app, id === a.id ? 'slash-claude' : 'slash-other');
  await tab(b.id);
  await ta(app).click();
  await ta(app).fill('draft for B');
  await tab(a.id);
  await expect(ta(app)).toHaveValue('');
  await ownRead(app, 'stats');
  lag.ms = 500; // a read of the own commands on this Enter would end after the switch
  await ta(app).fill('/stats ');
  await ta(app).press('Enter');
  await tab(b.id);
  await expect(ta(app)).toHaveValue('draft for B');
  await app.waitForTimeout(2500);
  await expect(ta(app)).toHaveValue('draft for B');
  const texts = sends(sent).filter((r) => r.op === 'send_text');
  expect(texts.map((r) => [r.id, r.text])).toEqual([[a.id, '/stats']]);
});

test('slash_typed_cache_not_ready: before the own commands are read, a typed /usage goes to the agent', async ({ app, core }) => {
  setup(core, 'claude', true);
  const lag = { ms: Infinity };
  const sent = await spy(app, lag);
  await openWindow(app);
  await started(core);
  await ta(app).click();
  await ta(app).fill('/usage ');
  await ta(app).press('Enter');
  await expect.poll(() => sends(sent).find((r) => r.op === 'send_text')?.text).toBe('/usage');
  await expect(usage(app)).toHaveCount(0);
});

test('slash_typed_native_while_held: a typed /usage opens Usage while a first message waits', async ({ app, core }) => {
  record(core, 30);
  setup(core, 'claude'); // the fake asks a first question, so the first message is held
  put(core.project('slash-claude'), '.claude/commands/ready.md', '# ready\n');
  const sent = await spy(app);
  await openWindow(app);
  await ownRead(app);
  await ta(app).fill('hello');
  await ta(app).press('Enter');
  await expect(app.locator('.composer .queued.held')).toContainText('hello');
  await ta(app).fill('/usage ');
  await ta(app).press('Enter');
  await expect(usage(app)).toBeVisible();
  await expect(ta(app)).toHaveValue('');
  await expect(app.locator('.composer .queued.held')).toContainText('hello');
  expect(sends(sent)).toEqual([]);
});
