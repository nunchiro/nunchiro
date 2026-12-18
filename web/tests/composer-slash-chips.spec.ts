// OD28-01g: `/model` and `/effort` (from the `/` menu or typed and sent) open the session's own composer
// chip, as a click on it does, instead of the agent's terminal picker. A project or user command or skill of that name
// still goes to the agent, and so does every typed command before the window has read them; a session without the chip
// keeps the terminal badge and sends the command. `/permissions` has no chip route (it edits tool rules in Claude Code,
// not the mode the permission chip changes).
import type { Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, openWindow, REPO, test } from './fixtures';

// `quiet`: the fake claude asks no first question (composer-menus.spec.ts), so a send goes straight to it.
function setup(core: Core, kind: 'claude' | 'codex', quiet = false) {
  const p = core.project(`chips-${kind}`);
  execFileSync('git', ['init', '-q'], { cwd: p });
  if (kind === 'codex') fs.copyFileSync(path.join(REPO, 'crates/nunchiro/tests/fixtures/codex'), path.join(core.home, 'bin/codex'));
  return core.cli('session', 'start', '--kind', kind, '--project', p, '--label', kind, ...(quiet ? ['--model', 'never'] : [])).session as { id: string };
}

/** Every request the window sends. `lag.ms` delays the reads of the project's and the user's own commands (Infinity: never). */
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
const slash = (app: Page) => app.getByRole('listbox', { name: 'Commands and skills' });
const opt = (app: Page, name: RegExp) => slash(app).getByRole('option', { name });
const sends = (sent: Req[]) => sent.filter((r) => r.op === 'send_text' || r.op === 'send_keys');
const put = (dir: string, rel: string, text: string) => {
  fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
  fs.writeFileSync(path.join(dir, rel), text);
};
const modelPop = (app: Page) => app.locator('.pk-pop');
const modes = (app: Page) => app.getByRole('menu', { name: 'Permission modes' });
/** The popover each command opens, and the badge its row wears. */
const CHIPS = [
  { cmd: 'model', badge: 'Opens model picker', open: modelPop },
  { cmd: 'effort', badge: 'Opens effort picker', open: modelPop },
] as const;
/** The window has read the project's and the user's own commands: the menu shows the project's `name` row. */
async function ownRead(app: Page, name = 'ready', hint = 'Project command') {
  await ta(app).click();
  await ta(app).fill('');
  await ta(app).pressSequentially(`/${name}`);
  await expect(opt(app, new RegExp(`^/${name} ${hint}`))).toBeVisible();
  await ta(app).fill('');
}
const started = (core: Core) => expect.poll(() => (core.cli('session', 'list') as { sessions: { starting?: boolean }[] }).sessions.every((s) => !s.starting)).toBe(true);
/** Closes what a command opened; focus is in it, so Escape stays there. */
async function shut(app: Page, open: (app: Page) => ReturnType<Page['locator']>) {
  await app.keyboard.press('Escape');
  await expect(open(app)).toHaveCount(0);
}

test('slash_chip_menu_pick: picking /model or /effort opens that chip and sends nothing', async ({ app, core }) => {
  setup(core, 'claude', true);
  const sent = await spy(app);
  await openWindow(app);
  await started(core);
  for (const c of CHIPS) {
    await ta(app).click();
    await ta(app).pressSequentially(`/${c.cmd}`);
    const row = opt(app, new RegExp(`^/${c.cmd} `)).first();
    await expect(row).toContainText(c.badge);
    await expect(row).not.toContainText('Opens terminal');
    await row.click();
    await expect(c.open(app)).toBeVisible();
    await expect(ta(app)).toHaveValue('');
    // Focus moves in as a keyboard click on the chip moves it; `/effort` lands on the levels.
    if (c.cmd === 'effort') await expect(app.locator('.pk-pop [data-menu="effort"] [role="menuitemradio"]:focus')).toHaveCount(1);
    else await expect(app.locator('.pk-pop [data-menu="model"] :focus')).toHaveCount(1);
    await shut(app, c.open);
  }
  expect(sends(sent)).toEqual([]);
});

test('slash_chip_typed: a typed /model or /effort sent with Enter opens the chip and clears the box', async ({ app, core }) => {
  setup(core, 'claude', true);
  put(core.project('chips-claude'), '.claude/commands/ready.md', '# ready\n');
  const sent = await spy(app);
  await openWindow(app);
  await started(core);
  await ownRead(app);
  for (const text of ['/model ', '/effort']) {
    await ta(app).click();
    await ta(app).fill(text);
    if (!text.endsWith(' ')) await ta(app).press('Escape'); // the menu closes; the text stays
    await ta(app).press('Enter');
    await expect(modelPop(app)).toBeVisible();
    await expect(ta(app)).toHaveValue('');
    await shut(app, modelPop);
  }
  expect(sends(sent)).toEqual([]);
});

test('slash_chip_permissions_to_agent: Claude /permissions and /allowed-tools keep the terminal badge and go to the agent', async ({ app, core }) => {
  setup(core, 'claude', true);
  put(core.project('chips-claude'), '.claude/commands/ready.md', '# ready\n');
  const sent = await spy(app);
  await openWindow(app);
  await started(core);
  await ownRead(app);
  for (const text of ['/permissions', '/allowed-tools']) {
    await ta(app).click();
    await ta(app).pressSequentially(text);
    await expect(opt(app, new RegExp(`^${text} `))).toContainText('Opens terminal'); // the alias has its own label
    await ta(app).press('Escape'); // the menu closes; the text stays
    await ta(app).press('Enter');
    await expect.poll(() => sends(sent).filter((r) => r.op === 'send_text').at(-1)?.text).toBe(text);
    await expect(modes(app)).toHaveCount(0);
  }
});

test('slash_chip_codex_model: a Codex session /model opens its model chip', async ({ app, core }) => {
  setup(core, 'codex');
  const sent = await spy(app);
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('/model');
  await expect(opt(app, /^\/model /)).toContainText('Opens model picker');
  await ta(app).press('Enter');
  await expect(modelPop(app)).toBeVisible();
  await expect(ta(app)).toHaveValue('');
  expect(sends(sent)).toEqual([]);
});

test('slash_chip_own_command: a typed /model goes to the agent when the project has its own /model', async ({ app, core }) => {
  setup(core, 'claude', true);
  put(core.project('chips-claude'), '.claude/commands/model.md', '# model\n');
  const sent = await spy(app);
  await openWindow(app);
  await started(core);
  await ownRead(app, 'model');
  await ta(app).fill('/model ');
  await ta(app).press('Enter');
  await expect.poll(() => sends(sent).find((r) => r.op === 'send_text')?.text).toBe('/model');
  await expect(modelPop(app)).toHaveCount(0);
});

test('slash_chip_own_skill: a typed /effort goes to the agent when the project has a skill named effort', async ({ app, core }) => {
  setup(core, 'claude', true);
  put(core.project('chips-claude'), '.claude/skills/effort/SKILL.md', '# effort\n');
  const sent = await spy(app);
  await openWindow(app);
  await started(core);
  await ownRead(app, 'effort', 'Project skill');
  await ta(app).fill('/effort ');
  await ta(app).press('Enter');
  await expect.poll(() => sends(sent).find((r) => r.op === 'send_text')?.text).toBe('/effort');
  await expect(modelPop(app)).toHaveCount(0);
});

test('slash_chip_cache_not_ready: before the own commands are read, a typed /effort goes to the agent', async ({ app, core }) => {
  setup(core, 'claude', true);
  const sent = await spy(app, { ms: Infinity });
  await openWindow(app);
  await started(core);
  await ta(app).click();
  await ta(app).fill('/effort ');
  await ta(app).press('Enter');
  await expect.poll(() => sends(sent).find((r) => r.op === 'send_text')?.text).toBe('/effort');
  await expect(modelPop(app)).toHaveCount(0);
});

test('slash_chip_absent_keeps_terminal: Codex /permissions has no chip route, so it keeps its badge and goes to the agent', async ({ app, core }) => {
  setup(core, 'codex');
  put(path.join(core.home, 'sentinel-home'), '.codex/prompts/ready.md', '---\ndescription: Ready\n---\nbody\n'); // the core's $HOME
  const sent = await spy(app);
  await openWindow(app);
  await ownRead(app, 'ready', 'Ready');
  await ta(app).pressSequentially('/permissions');
  await expect(opt(app, /^\/permissions/)).toContainText('Opens terminal');
  await ta(app).press('Escape');
  await ta(app).press('Enter');
  await expect.poll(() => sends(sent).find((r) => r.op === 'send_text')?.text).toBe('/permissions');
  await expect(modes(app)).toHaveCount(0);
});

test('slash_chip_while_held: a typed /model while a first message waits opens the chip and keeps that message once', async ({ app, core }) => {
  setup(core, 'claude'); // the fake asks a first question, so the first message is held
  put(core.project('chips-claude'), '.claude/commands/ready.md', '# ready\n');
  const sent = await spy(app);
  await openWindow(app);
  await ownRead(app);
  await ta(app).fill('hello');
  await ta(app).press('Enter');
  const held = app.locator('.composer .queued.held');
  await expect(held).toContainText('hello');
  await ta(app).fill('/model ');
  await ta(app).press('Enter');
  await expect(ta(app)).toHaveValue('');
  // As a click on the chip: the popover, or the chip's reason it cannot switch now.
  await expect(modelPop(app).or(app.locator('.pk-msg'))).toBeVisible();
  await expect(held).toHaveCount(1);
  await expect(held).toContainText('hello');
  await expect(held).not.toContainText('/model');
  expect(sends(sent)).toEqual([]);
});
