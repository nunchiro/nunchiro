// The start screen's session controls: the project, the agent with its model and effort, Claude's permission mode and a
// new worktree, picked before Enter. A real core and a fake `claude` that keeps what each start was given.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { gitRepo } from './decision-rows-seed';
import { expect, goTab, openWindow, test, type Core } from './fixtures';
import { closeSettings, openSettings } from './settings-modal';
import { goPage } from './settings-nav';

type StartOp = { op: string; folder?: string; session: { kind: string; project: string; model: string | null; effort: string | null; args?: string[] } };

/** Writes each start's folder and arguments to `<home>/argv`, and what is typed at it to `got` in its folder. */
function fakeClaude(core: Core) {
  const script = `#!/usr/bin/python3
import json, os, sys, tty
if sys.argv[1:] == ['--version']:
    print('2.1.310 (Claude Code)'); sys.exit(0)
if sys.argv[1:3] == ['auth', 'status']:
    sys.exit(2)
with open(${JSON.stringify(path.join(core.home, 'argv'))}, 'a') as f:
    f.write(json.dumps({'cwd': os.getcwd(), 'args': sys.argv[1:]}) + '\\n')
tty.setraw(0)
os.write(1, 'fake agent ready\\r\\n\\u276f '.encode())
while True:
    b = os.read(0, 4096)
    if not b:
        break
    with open('got', 'ab') as f:
        f.write(b)
`;
  fs.writeFileSync(path.join(core.home, 'bin/claude'), script, { mode: 0o700 });
}
const launches = (core: Core) => {
  const file = path.join(core.home, 'argv');
  return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map((l) => JSON.parse(l) as { cwd: string; args: string[] }) : [];
};

/** The start requests the window sends; with `refuse`, each is answered here and the core never starts anything. */
async function starts(app: Page, refuse = false) {
  const seen: StartOp[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? (JSON.parse(m) as { id: number; request?: StartOp & { start?: StartOp } }) : undefined;
      const start = frame?.request?.op === 'start' ? frame.request : frame?.request?.start?.op === 'start' ? frame.request.start : undefined;
      if (start) seen.push(start);
      if (start && refuse) ws.send(JSON.stringify({ id: frame!.id, response: { Err: 'refused by the test' } }));
      else server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return seen;
}

const composer = (app: Page) => app.locator('.composer[data-landing]');
const box = (app: Page) => composer(app).locator('textarea');
const projectChip = (app: Page) => composer(app).locator('.lc-project');
const agentChip = (app: Page) => composer(app).locator('.lc-agent');
const modeChip = (app: Page) => composer(app).locator('.lc-mode');
const worktreeChip = (app: Page) => composer(app).locator('.lc-worktree');
const agentMenu = (app: Page) => app.getByRole('dialog', { name: 'Agent, model and effort' });
const agentTab = (app: Page, name: string | RegExp) => agentMenu(app).getByRole('tab', { name, exact: typeof name === 'string' });
const column = { Model: 'model', Effort: 'effort' } as const;
const pickIn = (app: Page, group: keyof typeof column, name: string) => agentMenu(app).locator(`[data-menu="${column[group]}"]`).getByRole('menuitemradio', { name, exact: true }).click();
/** Another agent starts with its first model row, Default. */
const pickAgent = async (app: Page, name: string | RegExp) => {
  await agentTab(app, name).click();
  await pickIn(app, 'Model', 'Default');
};

/** The start screen: the window's one tab, a shell of `project`, is closed. */
async function startScreen(app: Page, core: Core, project = gitRepo(core, 'repo')) {
  const shell = core.shell(project, 'sh');
  await openWindow(app);
  await goTab(app, core, shell.id);
  await app.locator('.tab[data-tab][aria-selected="true"]').hover();
  await app.locator('[aria-label^="Close tab "]').first().click();
  await expect(box(app)).toBeEnabled();
  return project;
}

test('landing_controls_project_switcher_keeps_the_draft_and_starts_there', async ({ app, core }) => {
  fakeClaude(core);
  const seen = await starts(app);
  const first = gitRepo(core, 'repo');
  const other = gitRepo(core, 'other');
  core.shell(other, 'ot');
  await startScreen(app, core, first);
  await box(app).fill('kept while switching');
  await expect(box(app)).toHaveAttribute('placeholder', 'Ask anything to start a session in repo');
  await expect(projectChip(app)).toHaveAttribute('aria-expanded', 'false');
  await projectChip(app).click();
  const menu = app.getByRole('menu', { name: 'Project folder' });
  await expect(menu.getByRole('menuitemradio', { name: 'repo' })).toHaveAttribute('aria-checked', 'true');
  await menu.getByRole('menuitemradio', { name: 'other' }).click();
  await expect(menu).toHaveCount(0);
  await expect(box(app)).toHaveAttribute('placeholder', 'Ask anything to start a session in other');
  await expect(box(app)).toHaveValue('kept while switching');
  await box(app).press('Enter');
  await expect.poll(() => seen.map((s) => s.session.project)).toEqual([other]);
  await expect.poll(() => launches(core).map((l) => l.cwd)).toEqual([fs.realpathSync(other)]);
});

test('landing_controls_keyboard_opens_moves_picks_and_escape_closes', async ({ app, core }) => {
  fakeClaude(core);
  const other = gitRepo(core, 'other');
  core.shell(other, 'ot');
  await startScreen(app, core);
  await projectChip(app).focus();
  await app.keyboard.press('Enter');
  const menu = app.getByRole('menu', { name: 'Project folder' });
  await expect(menu.getByRole('menuitemradio', { name: 'repo' })).toBeFocused();
  await expect(projectChip(app)).toHaveAttribute('aria-expanded', 'true');
  await app.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(projectChip(app)).toBeFocused();
  await app.keyboard.press('ArrowDown');
  await expect(menu.getByRole('menuitemradio', { name: 'repo' })).toBeFocused();
  await app.keyboard.press('End');
  await expect(menu.getByRole('menuitem', { name: 'Add folder' })).toBeFocused();
  await app.keyboard.press('Home');
  await app.keyboard.press('ArrowDown');
  const second = await app.evaluate(() => document.activeElement?.textContent ?? '');
  await app.keyboard.press('Enter');
  await expect(menu).toHaveCount(0);
  await expect(box(app)).toHaveAttribute('placeholder', `Ask anything to start a session in ${second.replace('✓', '')}`);
  await expect(projectChip(app)).toBeFocused();
  await projectChip(app).click();
  await app.getByRole('menuitem', { name: 'Add folder' }).click();
  await expect(app.getByRole('dialog', { name: 'Add project' })).toBeVisible();
});

test('landing_controls_model_effort_mode_and_worktree_go_to_the_start', async ({ app, core }) => {
  fakeClaude(core);
  const seen = await starts(app);
  const project = await startScreen(app, core);
  await expect(worktreeChip(app)).toHaveAttribute('aria-pressed', 'false');
  await agentChip(app).click();
  await pickIn(app, 'Model', 'Opus');
  await pickIn(app, 'Effort', 'High'); // the popover stays open for the next choice
  await app.keyboard.press('Escape');
  await expect(agentChip(app)).toContainText('Claude · Opus');
  await expect(agentChip(app)).toContainText('High');
  await modeChip(app).click();
  await app.getByRole('menu', { name: 'Permission modes' }).getByRole('menuitemradio', { name: /^Plan/ }).click();
  await expect(modeChip(app)).toContainText('Plan');
  await worktreeChip(app).click();
  await expect(worktreeChip(app)).toHaveAttribute('aria-pressed', 'true');
  await box(app).fill('all of it');
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(1);
  expect(seen[0].session).toMatchObject({ kind: 'claude', project, model: 'opus', effort: 'high', args: ['--permission-mode', 'plan'] });
  expect(seen[0].folder).toBeTruthy();
  expect(seen[0].folder).not.toBe(project);
  await expect.poll(() => launches(core).length).toBe(1);
  const { cwd, args } = launches(core)[0];
  expect(cwd).toBe(fs.realpathSync(seen[0].folder!));
  expect(args.join(' ')).toContain('--model opus');
  expect(args.join(' ')).toContain('--effort high');
  expect(args.join(' ')).toContain('--permission-mode plan');
  await expect.poll(() => (fs.existsSync(path.join(cwd, 'got')) ? fs.readFileSync(path.join(cwd, 'got'), 'utf8') : '')).toContain('all of it');
  // The picks were for that start: the next one begins at the defaults. The worktree choice stays with the folder.
  await app.locator('.tab[data-tab][aria-selected="true"]').hover();
  await app.locator('[aria-label^="Close tab "]').first().click();
  await expect(worktreeChip(app)).toHaveAttribute('aria-pressed', 'true');
  await expect(modeChip(app)).toContainText('Full access');
});

test('landing_controls_no_pick_starts_as_before', async ({ app, core }) => {
  fakeClaude(core);
  const seen = await starts(app);
  const project = await startScreen(app, core);
  await box(app).fill('plain');
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(1);
  expect(seen[0]).toEqual({ op: 'start', session: { kind: 'claude', project, model: null, effort: null, resume: null } });
});

test('landing_controls_full_access_is_locked_while_allow_full_access_is_off', async ({ app, core }) => {
  fakeClaude(core);
  ownerOk(core, { op: 'quit_settings', patch: { features: { 'permissions.allow_full_access': false } } });
  const seen = await starts(app);
  await startScreen(app, core);
  await expect(modeChip(app)).toContainText('Auto');
  await modeChip(app).click();
  const full = app.getByRole('menu', { name: 'Permission modes' }).getByRole('menuitemradio', { name: /Full access/ });
  await expect(full).toHaveAttribute('aria-disabled', 'true');
  await expect(app.getByRole('menu', { name: 'Permission modes' })).toContainText('Allow Full access in Settings.');
  await full.click({ force: true });
  await app.keyboard.press('Escape');
  await expect(modeChip(app)).toContainText('Auto');
  await box(app).fill('locked');
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(1);
  expect(seen[0].session.args).toBeUndefined();
  await expect.poll(() => launches(core).length).toBe(1);
  expect(launches(core)[0].args.join(' ')).not.toContain('dangerously');
});

test('landing_controls_a_full_access_pick_is_dropped_once_it_is_locked', async ({ app, core }) => {
  fakeClaude(core);
  ownerOk(core, { op: 'quit_settings', patch: { features: { 'agents.permission': { claude: 'ask' } } } });
  const seen = await starts(app);
  await startScreen(app, core);
  await expect(modeChip(app)).toContainText('Manual');
  await modeChip(app).click();
  await app.getByRole('menuitemradio', { name: /Full access/ }).click();
  await expect(modeChip(app)).toContainText('Full access');
  ownerOk(core, { op: 'quit_settings', patch: { features: { 'permissions.allow_full_access': false } } });
  await modeChip(app).click(); // opening reads the lock again
  await expect(modeChip(app)).toContainText('Manual');
  await app.keyboard.press('Escape');
  await box(app).fill('no longer allowed');
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(1);
  expect(seen[0].session.args).toBeUndefined();
});

test('landing_controls_codex_and_acp_have_no_mode_chip_and_get_their_picks', async ({ app, core }) => {
  fakeClaude(core);
  const cmd = fakeAcp(core, 'antigravity', 'antigravity 1.5.28', []);
  fs.writeFileSync(agentsToml(core), tomlEntry('antigravity', cmd));
  const hash = (ownerOk(core, { op: 'acp_agent_status', name: 'antigravity' }) as { view: { hash: string } }).view.hash;
  ownerOk(core, { op: 'acp_agent_grant', name: 'antigravity', hash });
  const seen = await starts(app, true); // refused here: no real Codex or ACP process
  const project = await startScreen(app, core);
  await box(app).fill('keep these words');

  await agentChip(app).click();
  await pickAgent(app, 'Codex');
  await pickIn(app, 'Effort', 'Low');
  await app.keyboard.press('Escape');
  await expect(modeChip(app)).toHaveCount(0);
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(1);
  expect(seen[0].session).toMatchObject({ kind: 'codex', project, model: null, effort: 'low' });
  expect(seen[0].session.args).toBeUndefined();
  await expect(app.getByText(/Not started:/)).toBeVisible();
  await expect(box(app)).toHaveValue('keep these words');

  await agentChip(app).click();
  await pickAgent(app, /antigravity/i);
  await app.keyboard.press('Escape');
  await expect(modeChip(app)).toHaveCount(0);
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(2);
  expect(seen[1].session).toMatchObject({ kind: 'acp', project, args: ['antigravity'], model: null, effort: null });
});

test('landing_controls_agent_turned_off_is_not_offered', async ({ app, core }) => {
  fakeClaude(core);
  await app.addInitScript(() => {
    const key = 'nunchiro.settings.v1';
    const s = JSON.parse(localStorage.getItem(key) ?? '{}');
    localStorage.setItem(key, JSON.stringify({ ...s, features: { ...s.features, 'agents.off': ['codex'] } }));
  });
  await startScreen(app, core);
  await agentChip(app).click();
  await expect(agentTab(app, 'Claude')).toHaveAttribute('aria-selected', 'true');
  await expect(agentTab(app, 'Codex')).toHaveCount(0);
});

test('landing_controls_a_refused_start_keeps_the_words_and_reuses_its_worktree', async ({ app, core }) => {
  fakeClaude(core);
  const seen = await starts(app, true);
  const project = await startScreen(app, core);
  await worktreeChip(app).click();
  await box(app).fill('try twice');
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(1);
  await expect(app.getByText(/Not started:/)).toBeVisible();
  await expect(box(app)).toHaveValue('try twice');
  await expect(worktreeChip(app)).toHaveAttribute('aria-pressed', 'true');
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(2);
  expect(seen[1].folder).toBe(seen[0].folder);
  const trees = execFileSync('git', ['worktree', 'list'], { cwd: project, encoding: 'utf8' }).trim().split('\n');
  expect(trees).toHaveLength(2); // the project's own checkout and the one worktree
});

test('landing_controls_a_level_picked_for_an_agent_since_turned_off_is_not_another_agents', async ({ app, core }) => {
  fakeClaude(core);
  const seen = await starts(app);
  await startScreen(app, core);
  await agentChip(app).click();
  await pickAgent(app, 'Codex');
  await pickIn(app, 'Effort', 'Low');
  await app.keyboard.press('Escape');
  await openSettings(app);
  await goPage(app, 'providers');
  await app.locator('#s-accounts [data-agent="codex"]').first().click();
  await app.locator('#s-accounts [data-agent-detail="codex"]').getByRole('switch', { name: 'Use Codex' }).click();
  await closeSettings(app);
  await expect(agentChip(app)).toHaveText('Claude');
  await box(app).fill('the other agent');
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(1);
  expect(seen[0].session).toMatchObject({ kind: 'claude', model: null, effort: null });
});

const addProject = (app: Page) => app.getByRole('dialog', { name: 'Add project' });
async function openAddFolder(app: Page) {
  await projectChip(app).click();
  await app.getByRole('menuitem', { name: 'Add folder' }).click();
  await expect(addProject(app)).toBeVisible();
}

/** The app's folder panel, answering `picked`. */
const folderPanel = (app: Page, picked: string) =>
  app.addInitScript((dir) => {
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = { invoke: async (cmd: string) => (cmd === 'plugin:dialog|open' ? dir : null), transformCallback: () => 1, metadata: {} };
  }, picked);

test('landing_controls_add_folder_selects_it_keeps_the_draft_and_opens_no_new_tab', async ({ app, core }) => {
  fakeClaude(core);
  const added = gitRepo(core, 'added');
  await folderPanel(app, added);
  const seen = await starts(app);
  await startScreen(app, core);
  await box(app).fill('kept while adding');
  await openAddFolder(app);
  await addProject(app).getByRole('button', { name: /Browse folder/ }).click();
  await expect(box(app)).toHaveAttribute('placeholder', 'Ask anything to start a session in added');
  await expect(addProject(app)).toHaveCount(0);
  await expect(app.getByRole('dialog', { name: 'New tab' })).toHaveCount(0);
  await expect(box(app)).toHaveValue('kept while adding');
  await box(app).press('Enter');
  await expect.poll(() => seen.map((s) => s.session.project)).toEqual([fs.realpathSync(added)]);
});

test('landing_controls_a_folder_created_from_add_folder_is_selected', async ({ app, core }) => {
  fakeClaude(core);
  await startScreen(app, core);
  await box(app).fill('kept while creating');
  await openAddFolder(app);
  await addProject(app).getByRole('button', { name: /Create new/ }).click();
  const form = app.getByRole('dialog', { name: 'New project' });
  await form.getByRole('textbox', { name: 'Name' }).fill('fresh');
  await form.getByRole('textbox', { name: 'Location' }).fill(core.home);
  await form.getByRole('button', { name: 'Create', exact: true }).click();
  await expect(box(app)).toHaveAttribute('placeholder', 'Ask anything to start a session in fresh');
  await expect(app.getByRole('dialog', { name: 'New tab' })).toHaveCount(0);
  await expect(box(app)).toHaveValue('kept while creating');
});

test('landing_controls_a_full_access_pick_locked_after_the_pick_is_not_sent', async ({ app, core }) => {
  fakeClaude(core);
  ownerOk(core, { op: 'quit_settings', patch: { features: { 'agents.permission': { claude: 'ask' } } } });
  const seen = await starts(app);
  await startScreen(app, core);
  await modeChip(app).click();
  await app.getByRole('menuitemradio', { name: /Full access/ }).click();
  await expect(modeChip(app)).toContainText('Full access');
  await box(app).fill('wait for me');
  ownerOk(core, { op: 'quit_settings', patch: { features: { 'permissions.allow_full_access': false } } });
  await box(app).press('Enter'); // the list was not opened again: the start itself reads the lock
  await expect(app.getByText('Allow Full access in Settings.')).toBeVisible();
  await expect(modeChip(app)).toContainText('Manual');
  await expect(box(app)).toHaveValue('wait for me');
  expect(seen).toHaveLength(0);
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(1);
  expect(seen[0].session.args).toBeUndefined();
});

test('landing_controls_worktree_is_each_folders_own_and_shared_with_new_tab', async ({ app, core }) => {
  fakeClaude(core);
  const other = gitRepo(core, 'other');
  core.shell(other, 'ot');
  await startScreen(app, core);
  const choose = async (name: string) => {
    await projectChip(app).click();
    await app.getByRole('menu', { name: 'Project folder' }).getByRole('menuitemradio', { name }).click();
  };
  await worktreeChip(app).click();
  await expect(worktreeChip(app)).toHaveAttribute('aria-pressed', 'true');
  await choose('other');
  await expect(worktreeChip(app)).toHaveAttribute('aria-pressed', 'false');
  await choose('repo');
  await expect(worktreeChip(app)).toHaveAttribute('aria-pressed', 'true');
  await expect.poll(() => app.evaluate(() => (JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}').features ?? {})['newtab.in_worktree'])).toHaveLength(1);
  await app.reload();
  await expect(worktreeChip(app)).toHaveAttribute('aria-pressed', 'true');
});

test('landing_controls_a_folder_under_no_repository_offers_no_worktree', async ({ app, core }) => {
  fakeClaude(core);
  // Outside this checkout: the fixture's home is inside it, so a folder there is under a repository.
  const plain = fs.mkdtempSync(path.join(os.tmpdir(), 'plain-'));
  ownerOk(core, { op: 'tree_edit', edit: { op: 'add', project: plain, added: true } });
  await app.addInitScript((dir) => {
    const s = JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}');
    localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ ...s, features: { ...s.features, 'newtab.in_worktree': [dir] } }));
  }, fs.realpathSync(plain));
  const seen = await starts(app);
  await startScreen(app, core);
  await expect(worktreeChip(app)).toBeVisible();
  await projectChip(app).click();
  await app.getByRole('menu', { name: 'Project folder' }).getByRole('menuitemradio', { name: path.basename(plain) }).click();
  await expect(worktreeChip(app)).toHaveCount(0);
  await box(app).fill('no repository here');
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(1);
  expect(seen[0].folder).toBeUndefined();
  fs.rmSync(plain, { recursive: true, force: true });
});

test('landing_controls_a_level_alone_does_not_pin_the_agent', async ({ app, core }) => {
  fakeClaude(core);
  const seen = await starts(app, true); // refused here: no real Codex process
  await startScreen(app, core);
  await agentChip(app).click();
  await pickIn(app, 'Effort', 'High');
  await app.keyboard.press('Escape');
  await openSettings(app);
  await goPage(app, 'providers');
  await app.getByRole('combobox', { name: 'Default agent', exact: true }).selectOption('codex');
  await closeSettings(app);
  await expect(agentChip(app)).toHaveText('Codex');
  await box(app).fill('the default moved');
  await box(app).press('Enter');
  await expect.poll(() => seen.length).toBe(1);
  expect(seen[0].session).toMatchObject({ kind: 'codex', effort: null });
});

test('landing_controls_escape_closes_only_the_list', async ({ app, core }) => {
  fakeClaude(core);
  await startScreen(app, core);
  await projectChip(app).click();
  await app.evaluate(() => window.addEventListener('keydown', (e) => e.key === 'Escape' && document.body.setAttribute('data-esc-passed', '')));
  await app.keyboard.press('Escape');
  await expect(app.getByRole('menu', { name: 'Project folder' })).toHaveCount(0);
  await expect(app.locator('body')).not.toHaveAttribute('data-esc-passed', '');
});
