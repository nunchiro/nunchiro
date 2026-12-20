// Phase 3 PR 2 & PR 1A Commit 6 (§4.10): the New sessions card (Default agent, conditional Model/Effort sub-rows,
// Permissions) at the top of Settings > Providers. Real core, fake ACP agents on its PATH; nothing here signs in anywhere.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { STORE_VERSION } from '../src/settings';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { expect, openWindow, test, type Core } from './fixtures';
import { closeSettings, openSettings } from './settings-modal';
import { goPage } from './settings-nav';
import { startOf } from './start-op';

type Features = Record<string, unknown>;
/** Seeds the window's settings once (the first load only), as the older specs do. */
const seed = (app: Page, features: Features) =>
  app.addInitScript(
    ([version, f]) => {
      if (!sessionStorage.getItem('seeded')) {
        localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ version, features: f }));
        sessionStorage.setItem('seeded', '1');
      }
    },
    [STORE_VERSION, features] as const,
  );
const features = (app: Page) => app.evaluate(() => JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}').features ?? {}) as Promise<Features>;
const feature = async (app: Page, key: string) => (await features(app))[key];
async function providers(app: Page) {
  await openSettings(app);
  await goPage(app, 'Providers');
  await expect(app.locator('.settings .phd h1')).toHaveText('Providers');
}

const agentRow = (app: Page) => app.locator('[data-row="newDefaultAgent"]');
const agentSelect = (app: Page) => agentRow(app).locator('select');
const modelRow = (app: Page) => app.locator('[data-row="newDefaultModel"]');
const modelSelect = (app: Page) => modelRow(app).locator('select');
const effortRow = (app: Page) => app.locator('[data-row="newDefaultEffort"]');
const preview = (app: Page) => agentRow(app).locator('.sds');
const optionLabels = (sel: ReturnType<Page['locator']>) => sel.locator('option').allTextContents();

async function pickEffort(app: Page, value: string) {
  const row = effortRow(app);
  const sel = row.locator('select');
  if ((await sel.count()) > 0) {
    await sel.selectOption(value);
  } else {
    await row.locator(`input[type="radio"][value="${value}"]`).check();
  }
}

async function effortValue(app: Page) {
  const row = effortRow(app);
  const sel = row.locator('select');
  if ((await sel.count()) > 0) return sel.inputValue();
  return row.locator('input[type="radio"]:checked').inputValue();
}

async function effortLabels(app: Page) {
  const row = effortRow(app);
  const sel = row.locator('select');
  if ((await sel.count()) > 0) return sel.locator('option').allTextContents();
  return row.locator('.sseg label span').allTextContents();
}

/** An approved fake ACP agent that has listed its models (Fast, Smart) and levels (Low, High): it was started once. */
function acp(core: Core, name = 'acme') {
  fs.writeFileSync(agentsToml(core), tomlEntry(name, fakeAcp(core, name === 'antigravity' ? 'agy' : name, `${name} 0.9.1`)));
  ownerOk(core, { op: 'acp_agent_grant', name, hash: ownerOk(core, { op: 'acp_agent_status', name }).view.hash });
  ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: [name], model: null, effort: null, resume: null } });
}
/** A found, not approved Antigravity: not offered in the Default agent select until approved. */
const unapprovedAgy = (core: Core) => fakeAcp(core, 'agy', 'agy 1.0');
/** Codex's own list (the core serves it): Sol with four levels, Lite with two. */
function codexList(core: Core) {
  const level = (effort: string) => ({ effort, description: 'd' });
  const models = [
    { slug: 'gpt-6.2-sol', display_name: 'GPT-6.2 Sol', supported_reasoning_levels: ['low', 'medium', 'high', 'ultra'].map(level), visibility: 'list', priority: 0 },
    { slug: 'gpt-6.0-lite', display_name: 'GPT-6.0 Lite', supported_reasoning_levels: ['low', 'medium'].map(level), visibility: 'list', priority: 1 },
  ];
  fs.mkdirSync(path.join(core.home, 'codex-home'), { recursive: true });
  fs.writeFileSync(path.join(core.home, 'codex-home/models_cache.json'), JSON.stringify({ fetched_at: new Date().toISOString(), client_version: '0.161.0', models }));
}

test('lists_last_used_claude_codex_approved_acp_and_terminal_without_off_or_unapproved_agents', async ({ app, core }) => {
  unapprovedAgy(core);
  acp(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect.poll(() => optionLabels(agentSelect(app))).toEqual(['Last used', 'Claude', 'Codex', 'acme', 'Plain shell']);
  // Turning Codex off in its detail header removes it from the Default agent select.
  await app.locator('#s-accounts [role="listbox"] [role="option"][data-agent="codex"]').click();
  await app.locator('#s-accounts [data-agent-detail="codex"]').getByRole('switch', { name: 'Use Codex' }).click();
  await expect.poll(() => optionLabels(agentSelect(app))).toEqual(['Last used', 'Claude', 'acme', 'Plain shell']);
});

test('a_pick_writes_default_agent_and_all_projects_model_and_effort', async ({ app, core }) => {
  acp(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await agentSelect(app).selectOption('claude');
  await modelSelect(app).selectOption('opus');
  await pickEffort(app, 'high');
  expect(await feature(app, 'onboarding.default_agent')).toBe('claude');
  expect(((await feature(app, 'agents.new_session_defaults')) as { all: { claude: Record<string, string> } }).all.claude).toMatchObject({ model: 'opus', effort: 'high' });

  // An ACP agent keeps its own values, in its own key.
  await agentSelect(app).selectOption('acp:acme');
  await expect.poll(() => optionLabels(modelSelect(app))).toEqual(['Agent default', 'Fast', 'Smart']);
  await modelSelect(app).selectOption('smart');
  await pickEffort(app, 'low');
  expect(await feature(app, 'onboarding.default_agent')).toBe('acp:acme');
  expect(await feature(app, 'agents.acp_new_defaults')).toEqual({ acme: { model: 'smart', effort: 'low' } });

  // Reset clears the effort row back to agent default.
  await effortRow(app).getByRole('button', { name: /Reset/ }).click();
  expect(await feature(app, 'agents.acp_new_defaults')).toEqual({ acme: { model: 'smart' } });
});

test('a_model_change_drops_an_effort_the_new_model_lacks', async ({ app, core }) => {
  codexList(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await agentSelect(app).selectOption('codex');
  await modelSelect(app).selectOption('gpt-6.2-sol');
  await pickEffort(app, 'ultra');
  expect(await effortValue(app)).toBe('ultra');
  await modelSelect(app).selectOption('gpt-6.0-lite');
  expect(await effortValue(app)).toBe('');
  const all = ((await feature(app, 'agents.new_session_defaults')) as { all: { codex: Record<string, string | undefined> } }).all.codex;
  expect(all.model).toBe('gpt-6.0-lite');
  expect(all.effort).toBeUndefined();
});

test('the_preview_help_text_updates_with_agent_model_and_effort', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect(preview(app)).toHaveText('A new session starts with the agent you used last.');
  await expect(modelRow(app)).toHaveCount(0);
  await expect(effortRow(app)).toHaveCount(0);

  await agentSelect(app).selectOption('claude');
  await expect(preview(app)).toHaveText('A new session starts with Claude · Agent default.');
  await modelSelect(app).selectOption('opus');
  await pickEffort(app, 'xhigh');
  await expect(preview(app)).toHaveText('A new session starts with Claude · Opus · xHigh.');

  await agentSelect(app).selectOption('terminal');
  await expect(preview(app)).toHaveText('A new session starts with Plain shell.');
  await expect(modelRow(app)).toHaveCount(0);
  await expect(effortRow(app)).toHaveCount(0);
});

test('opening_the_page_writes_nothing_and_an_unknown_or_not_ready_default_is_shown_as_stored', async ({ app, core }) => {
  const stored = { 'onboarding.default_agent': 'acp:gone' };
  await seed(app, stored);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect(agentSelect(app)).toHaveValue('acp:gone');
  await expect(agentSelect(app).locator('option:checked')).toHaveText('acp:gone (Not ready)');
  await app.waitForTimeout(500);
  expect(await features(app)).toEqual(stored);
});

test('antigravity_is_offered_after_sign_in_with_its_reported_models_and_levels', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  acp(core, 'antigravity');
  await openWindow(app);
  await providers(app);
  // Approved: offered first among ACP agents, with its reported models and levels.
  await expect.poll(() => optionLabels(agentSelect(app))).toEqual(['Last used', 'Claude', 'Codex', 'Antigravity', 'Plain shell']);
  await agentSelect(app).selectOption('acp:antigravity');
  await expect.poll(() => optionLabels(modelSelect(app))).toEqual(['Agent default', 'Fast', 'Smart']);
  await expect.poll(() => effortLabels(app)).toEqual(['Agent default', 'Low', 'High']);
  await expect(preview(app)).toHaveText('A new session starts with Antigravity · Agent default.');
});

test('a_model_turned_off_is_left_out_except_the_stored_one_marked_off', async ({ app, core }) => {
  await seed(app, { 'onboarding.default_agent': 'claude', 'agents.models_off': { claude: ['sonnet', 'haiku'] }, 'agents.new_session_defaults': { all: { claude: { model: 'sonnet' } }, projects: {} } });
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect.poll(() => optionLabels(modelSelect(app))).toEqual(['Agent default', 'Fable', 'Opus', 'Sonnet (off)', 'Type a model…']);
  await expect(modelSelect(app)).toHaveValue('sonnet');
  await modelSelect(app).selectOption('opus');
  await expect.poll(() => optionLabels(modelSelect(app))).toEqual(['Agent default', 'Fable', 'Opus', 'Type a model…']);
});

test('a_typed_model_name_is_checked_and_stored_like_today', async ({ app, core }) => {
  await seed(app, { 'onboarding.default_agent': 'claude' });
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await modelSelect(app).selectOption('__custom');
  const field = app.getByRole('textbox', { name: 'Claude model name' });
  await field.fill('bad name!');
  await expect(modelRow(app).getByRole('alert')).toContainText('Nothing was saved');
  expect(((await feature(app, 'agents.new_session_defaults')) as { all: { claude?: { model?: string } } } | undefined)?.all.claude?.model).toBeUndefined();
  await field.fill('claude-opus-5-5');
  await expect(modelRow(app).getByRole('alert')).toHaveCount(0);
  await expect.poll(async () => ((await feature(app, 'agents.new_session_defaults')) as { all: { claude: { model: string } } }).all.claude.model).toBe('claude-opus-5-5');
  await expect(preview(app)).toHaveText('A new session starts with Claude · Opus 5.5.');
});

test('per_project_values_keep_their_source_tag', async ({ app, core }) => {
  const demo = core.project('demo');
  await seed(app, { 'onboarding.default_agent': 'claude', 'agents.new_session_defaults': { all: {}, projects: { [demo]: { claude: { model: 'haiku', effort: 'low' } } } } });
  core.shell(demo, 'alpha');
  await openWindow(app);
  await providers(app);
  await expect(modelRow(app).locator('.ssrc')).toContainText('Changed in demo');
  await expect(effortRow(app).locator('.ssrc')).toContainText('Changed in demo');
});

test('settings_search_for_default_agent_focuses_the_default_agent_select', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  const search = app.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('Default agent');
  await search.press('Enter');
  await expect(agentSelect(app)).toBeFocused();
});

/** The start requests the window sends (the socket passed through; a remote start is wrapped). */
async function record(app: Page) {
  const sent: Record<string, any>[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const r = typeof m === 'string' ? JSON.parse(m).request : null;
      if (r) sent.push(r);
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return sent;
}
const starts = (sent: Record<string, any>[]) => sent.map((r) => startOf(r) ?? (r.op === 'remote' ? startOf(r.request) : null)).filter((r) => r) as Record<string, any>[];

test('a_new_acp_session_sends_the_stored_acp_model_and_level', async ({ app, core }) => {
  acp(core);
  await seed(app, { 'agents.acp_new_defaults': { acme: { model: 'smart', effort: 'low' } } });
  core.shell(core.project('demo'), 'alpha');
  const sent = await record(app);
  await openWindow(app);
  await app.locator('.tadd').click();
  await app.getByRole('dialog', { name: 'New tab' }).getByRole('option', { name: /acme/ }).click();
  await expect.poll(() => starts(sent).filter((s) => s.session.kind === 'acp').length).toBe(1);
  expect(starts(sent).find((s) => s.session.kind === 'acp')!.session).toMatchObject({ kind: 'acp', args: ['acme'], model: 'smart', effort: 'low' });
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as { acp_agent?: string; model?: string }[]).filter((s) => s.acp_agent === 'acme' && s.model === 'smart').length).toBeGreaterThan(0);
});

test('a_session_on_another_machine_sends_no_local_defaults', async ({ app, core }) => {
  acp(core);
  await seed(app, { 'agents.acp_new_defaults': { acme: { model: 'smart', effort: 'low' } } });
  core.shell(core.project('demo'), 'alpha');
  const sent: Record<string, any>[] = [];
  const up = { machine: 'macbook', host: 'macbook.local', user: 'me', port: 22, keys: [], fingerprint: null, channel: { state: 'up', since_ms: Date.now(), remote_version: '0.9.4', remote_protocol: 2, local_protocol: 2 } };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const r = msg.request;
      if (r?.op === 'machine_details') return ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machine_details', machines: [up] } } }));
      if (r?.op === 'remote' && startOf(r.request)) {
        sent.push(r);
        return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'stood in' } }));
      }
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
  await openWindow(app);
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:session.new', { detail: { project: '/srv/app', machine: 'macbook' } })));
  await app.getByRole('dialog', { name: 'New tab' }).getByRole('option', { name: /acme/ }).click();
  await expect.poll(() => sent.length).toBe(1);
  expect(startOf(sent[0].request)!.session).toMatchObject({ kind: 'acp', args: ['acme'], model: null, effort: null });
});

test('tree_plus_with_an_acp_or_terminal_default_starts_that_agent', async ({ app, core }) => {
  acp(core);
  const demo = core.project('demo');
  core.shell(demo, 'alpha');
  await seed(app, { 'onboarding.default_agent': 'acp:acme', 'agents.acp_new_defaults': { acme: { model: 'smart', effort: 'low' } } });
  const sent = await record(app);
  await openWindow(app);
  const head = app.locator('.row.head', { hasText: 'demo' });
  await head.hover();
  await head.getByRole('button', { name: 'New session in demo' }).click();
  await expect.poll(() => starts(sent).filter((s) => s.session.kind === 'acp').length).toBe(1);
  expect(starts(sent).find((s) => s.session.kind === 'acp')!.session).toMatchObject({ project: demo, args: ['acme'], model: 'smart', effort: 'low' });
  await expect(app.locator('.newtab')).toHaveCount(0);
  await expect(app.locator('[role="tab"][aria-selected="true"] .tname')).toHaveText('New acme session 2');
  // A terminal default starts a terminal, not a start the core refuses.
  await providers(app);
  await agentSelect(app).selectOption('terminal');
  await closeSettings(app);
  const shells = () => (core.cli('snapshot', '--json').sessions as { kind: string }[]).filter((s) => s.kind === 'shell').length;
  const before = shells();
  await head.hover();
  await head.getByRole('button', { name: 'New session in demo' }).click();
  await expect.poll(shells).toBe(before + 1);
});
