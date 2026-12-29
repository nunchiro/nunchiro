// A project that the owner renamed reads by that name on every Settings page, never by its folder.
import type { Page } from '@playwright/test';
import { expect, openWindow, stripOnTop, test, type Core } from './fixtures';
import { mockMachines, openPage, openPairForm } from './machines-mock';
import { openSettings } from './settings-modal';
import { extTab, goPage } from './settings-nav';
import { seed } from './tree-seed';

test.beforeEach(({ core }) => stripOnTop(core));

const NAME = 'Docs site';
/** Starts the project `alpha`, renamed to `Docs site`. */
function renamed(core: Core) {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  seed(core, { op: 'project_name', project: alpha, name: NAME });
}
const open = async (app: Page, page: string) => {
  await openWindow(app);
  await openSettings(app);
  await goPage(app, page);
};
const pick = async (app: Page, name: string) => {
  await app.locator('.settings [data-scope-trigger]').click();
  await app.locator('.settings .sbar-menu').getByRole('option', { name: new RegExp(`^${name}`) }).click();
};

test('project_name_on_the_marks_of_a_row: set for it, changed in it, and the button that goes to it', async ({ app, core }) => {
  renamed(core);
  await open(app, 'providers');
  await app.locator('[data-row="newDefaultAgent"] select').selectOption('claude');
  await pick(app, NAME);
  const row = app.locator('[data-row="newDefaultModel"]');
  await row.locator('select').selectOption('sonnet');
  await expect(row.locator('[data-source="set"]')).toHaveText(`Set for ${NAME}`);
  await pick(app, 'All projects');
  await expect(row.locator('.ns-own-go')).toHaveText(NAME);
  await expect(row.locator('[data-source="project"]')).toHaveText(`Changed in ${NAME}`);
});

test('project_name_in_the_list_of_an_mcp_server', async ({ app, core }) => {
  renamed(core);
  await open(app, 'Extensions');
  await extTab(app, 'MCP servers');
  await expect(app.getByRole('combobox', { name: 'Sessions that get the server' }).locator('option')).toHaveText(['All projects', 'Home only', NAME]);
});

test('project_name_in_the_form_of_a_note', async ({ app, core }) => {
  renamed(core);
  await open(app, 'notes');
  const body = app.locator('.spage > .sbody');
  await body.getByRole('button', { name: 'Add a note' }).click();
  const form = body.getByRole('group', { name: 'Note', exact: true });
  await form.getByRole('radio', { name: 'project' }).check();
  await expect(form.locator('select option')).toHaveText([NAME]);
  await form.getByRole('textbox', { name: 'Note text' }).fill('Titles are short.');
  await form.getByRole('button', { name: 'Save' }).click();
  await expect(body.locator('[data-row^="note:"]')).toContainText(`${NAME} · you wrote this`);
});

test('project_name_in_the_folders_of_a_new_machine', async ({ app, core }) => {
  renamed(core);
  await mockMachines(app, []);
  await openPage(app, 'SSH machines');
  await openPairForm(app);
  const form = app.locator('form.machine-add');
  await form.getByRole('combobox', { name: 'Host', exact: true }).fill('mini');
  for (let i = 0; i < 3; i++) await form.getByRole('button', { name: 'Continue', exact: true }).click();
  await form.getByRole('button', { name: 'Add a folder', exact: true }).click();
  await expect(form.getByRole('combobox', { name: 'Project on this Mac' }).locator('option')).toHaveText([NAME]);
  await expect(form.getByRole('textbox', { name: `Folder on mini for ${NAME}`, exact: true })).toBeVisible();
  await expect(form.getByRole('button', { name: `Remove the folder for ${NAME}`, exact: true })).toBeVisible();
});

/** The projects `alpha` and `beta`, each with a name of the owner. */
function two(core: Core, a: string, b: string) {
  const [alpha, beta] = [core.project('alpha'), core.project('beta')];
  core.shell(alpha, 'a1');
  core.shell(beta, 'b1');
  seed(core, { op: 'project_name', project: alpha, name: a }, { op: 'project_name', project: beta, name: b });
  return { alpha, beta };
}
const mcpFor = (app: Page, name = 'Sessions that get the server') => app.getByRole('combobox', { name }).locator('option');

test('same_name_of_two_projects: each says its path, in the lists and in the names of the buttons', async ({ app, core }) => {
  const { alpha, beta } = two(core, 'Docs', 'Docs');
  await mockMachines(app, []);
  await openPage(app, 'SSH machines');
  await openPairForm(app);
  const form = app.locator('form.machine-add');
  await form.getByRole('combobox', { name: 'Host', exact: true }).fill('mini');
  for (let i = 0; i < 3; i++) await form.getByRole('button', { name: 'Continue', exact: true }).click();
  await form.getByRole('button', { name: 'Add a folder', exact: true }).click();
  await form.getByRole('button', { name: 'Add a folder', exact: true }).click();
  for (const project of [alpha, beta]) await expect(form.getByRole('button', { name: `Remove the folder for Docs · ${project}`, exact: true })).toBeVisible();
});

test('same_name_as_a_special_choice: a project never reads as "All projects" or "Home only"', async ({ app, core }) => {
  const { alpha, beta } = two(core, 'All  projects', 'home only'); // two spaces: a list shows one
  await open(app, 'Extensions');
  await extTab(app, 'MCP servers');
  await expect(mcpFor(app)).toHaveText(['All projects', 'Home only', `All projects · ${alpha}`, `home only · ${beta}`]);
});

test('same_name_as_a_special_choice_in_korean', async ({ app, core }) => {
  const { alpha } = two(core, '모든 프로젝트', 'All projects');
  await open(app, 'general');
  await app.getByRole('combobox', { name: /Language/ }).selectOption('ko');
  await app.locator('.settings [data-page="extensions"]').click();
  await app.locator('.settings [data-tab="mcp"]').click();
  await expect(app.locator('[data-mcp="own"] select option')).toHaveText(['모든 프로젝트', 'Home 전용', `모든 프로젝트 · ${alpha}`, 'All projects']);
});

test('same_folder_of_two_gone_projects: a server for a project that left the tree says the path', async ({ app, core }) => {
  renamed(core);
  const gone = ['/a/app', '/b/app'];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const { id, request: req } = JSON.parse(String(raw));
      if (req?.op !== 'extensions_list') return server.send(raw);
      const own = gone.map((project, i) => ({ agent: 'nunchiro', name: `server-${i}`, command: ['run'], env: [], project }));
      ws.send(JSON.stringify({ id, response: { Ok: { type: 'extensions', dir: '/srv/extensions', items: [], mcp: [], own, too_large: [] } } }));
    });
    server.onMessage((m) => ws.send(m));
  });
  await open(app, 'Extensions');
  await extTab(app, 'MCP servers');
  for (const project of gone) await expect(app.locator('[data-mcp="own"]')).toContainText(`only ${project}`);
});

test('name_on_another_mac: only a linked folder has the name of this Mac, any other one its path', async ({ app, core }) => {
  const { alpha, beta } = two(core, 'Payroll', 'Docs');
  const far = { machine: 'macbook', host: 'macbook.local', user: 'me', port: 22, keys: [], fingerprint: null, role_note: null, max_workers: 4, active_workers: 0, projects: { [beta]: '/srv/docs' }, channel: { state: 'up', since_ms: 1_700_000_000_000, remote_version: '0.1.101', remote_protocol: 2, local_protocol: 2 } };
  const own = [alpha, '/srv/docs'].map((project, i) => ({ agent: 'nunchiro', name: `server-${i}`, command: ['run'], env: [], project }));
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const { id, request: req } = JSON.parse(String(raw));
      const ok = (Ok: object) => ws.send(JSON.stringify({ id, response: { Ok } }));
      if (req?.op === 'machine_details') return ok({ type: 'machine_details', local: { label: 'This Mac', role_note: null, max_workers: 2, active_workers: 0 }, machines: [far] });
      if (req?.op !== 'machine_settings') return server.send(raw);
      if (req.inner?.op === 'extensions_list') return ok({ type: 'extensions', dir: '/srv/extensions', items: [], mcp: [], own, too_large: [] });
      if (req.inner?.op === 'feature_get') return ok({ type: 'feature', key: req.inner.key, value: null });
      if (req.inner?.op === 'quit_settings') return ok({ type: 'quit_settings', settings: { features: {}, disable_hook_injection: false, orchestration: { enabled: true }, orchestration_override: '' } });
      ws.send(JSON.stringify({ id, response: { Err: 'not here' } }));
    });
    server.onMessage((m) => ws.send(m));
  });
  await open(app, 'Extensions');
  await app.locator('.settings [data-machine-trigger]').click();
  await app.locator('.settings').getByRole('listbox', { name: 'Machine' }).getByRole('option', { name: /^macbook/ }).click();
  await extTab(app, 'MCP servers');
  const list = app.locator('[data-mcp="own"]');
  await expect(list).toContainText('only Docs');
  await expect(list).toContainText(`only ${alpha}`);
  await expect(list).not.toContainText('only Payroll');
});
