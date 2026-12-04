// Phase 3 PR 2: the one default picker (Provider, Model, Thinking) at the top of Settings > Accounts & Models > Providers.
// Real core, fake ACP agents on its PATH (a started one lists its models and levels); the settings are read where the
// window keeps them (localStorage `nunchiro.settings.v1`). Nothing here signs in anywhere.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { STORE_VERSION } from '../src/settings';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { REPO, expect, openWindow, test, type Core } from './fixtures';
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
  await expect(app.locator('.settings button.sfoldhd[aria-current="page"] .sfoldtt')).toHaveText('Providers');
}
const col = (app: Page, name: 'provider' | 'model' | 'thinking') => app.locator(`[data-row="newDefaultAgent"] [data-col="${name}"]`);
/** One radio by its own words (`.pk3-l`); a state word beside it ("Approve", "Not ready") is not part of the name. */
const opt = (app: Page, name: 'provider' | 'model' | 'thinking', label: string) => col(app, name).locator('[role="radio"]').filter({ has: app.locator('.pk3-l', { hasText: new RegExp(`^${label.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`) }) });
const labels = (app: Page, name: 'provider' | 'model' | 'thinking') => col(app, name).locator('[role="radio"] .pk3-l').allTextContents();
const checked = (app: Page, name: 'provider' | 'model' | 'thinking') => col(app, name).locator('[role="radio"][aria-checked="true"] .pk3-l');
const preview = (app: Page) => app.locator('[data-pk3="preview"]');

/** An approved fake ACP agent that has listed its models (Fast, Smart) and levels (Low, High): it was started once. */
function acp(core: Core, name = 'acme') {
  fs.writeFileSync(agentsToml(core), tomlEntry(name, fakeAcp(core, name === 'antigravity' ? 'agy' : name, `${name} 0.9.1`)));
  ownerOk(core, { op: 'acp_agent_grant', name, hash: ownerOk(core, { op: 'acp_agent_status', name }).view.hash });
  ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: [name], model: null, effort: null, resume: null } });
}
/** A found, not approved Antigravity: the picker offers it, disabled, with "Approve". */
const unapprovedAgy = (core: Core) => fakeAcp(core, 'agy', 'agy 1.0');
/** Codex's own list (the core serves it): Sol with six levels, Lite with two. */
function codexList(core: Core) {
  const level = (effort: string) => ({ effort, description: 'd' });
  const models = [
    { slug: 'gpt-6.2-sol', display_name: 'GPT-6.2 Sol', supported_reasoning_levels: ['low', 'medium', 'high', 'ultra'].map(level), visibility: 'list', priority: 0 },
    { slug: 'gpt-6.0-lite', display_name: 'GPT-6.0 Lite', supported_reasoning_levels: ['low', 'medium'].map(level), visibility: 'list', priority: 1 },
  ];
  fs.mkdirSync(path.join(core.home, 'codex-home'), { recursive: true });
  fs.writeFileSync(path.join(core.home, 'codex-home/models_cache.json'), JSON.stringify({ fetched_at: new Date().toISOString(), client_version: '0.161.0', models }));
}

test('lists_last_used_claude_codex_approved_acp_and_terminal_without_off_agents', async ({ app, core }) => {
  unapprovedAgy(core);
  acp(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect.poll(() => labels(app, 'provider')).toEqual(['Last used', 'Claude', 'Codex', 'Antigravity', 'acme', 'Plain shell']);
  // Antigravity is found but not approved: disabled, with the word the provider row uses.
  await expect(opt(app, 'provider', 'Antigravity')).toHaveAttribute('aria-disabled', 'true');
  await expect(opt(app, 'provider', 'Antigravity')).toContainText('Approve');
  // Turning Codex off takes it out of the list.
  await app.locator('#s-accounts [data-row="codex"]').getByRole('switch', { name: 'Use Codex' }).click();
  await expect.poll(() => labels(app, 'provider')).toEqual(['Last used', 'Claude', 'Antigravity', 'acme', 'Plain shell']);
});

test('arrow_keys_move_inside_and_across_columns_and_skip_disabled_options', async ({ app, core }) => {
  unapprovedAgy(core);
  acp(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect(opt(app, 'provider', 'acme')).toBeVisible();
  await opt(app, 'provider', 'Claude').click();
  await expect(checked(app, 'provider')).toHaveText('Claude');
  // One tab stop per column: only the checked option is tabbable.
  await expect(col(app, 'provider').locator('[role="radio"][tabindex="0"]')).toHaveCount(1);
  await opt(app, 'provider', 'Claude').focus();
  await app.keyboard.press('ArrowDown');
  await expect(checked(app, 'provider')).toHaveText('Codex');
  await app.keyboard.press('ArrowDown'); // the disabled Antigravity is skipped
  await expect(checked(app, 'provider')).toHaveText('acme');
  await app.keyboard.press('ArrowUp');
  await expect(checked(app, 'provider')).toHaveText('Codex');
  await app.keyboard.press('End');
  await expect(checked(app, 'provider')).toHaveText('Plain shell');
  await app.keyboard.press('Home');
  await expect(checked(app, 'provider')).toHaveText('Last used');
  // Left and Right only move focus to the neighbouring column's checked option; nothing is written by them.
  await opt(app, 'provider', 'Claude').click();
  const before = await features(app);
  await opt(app, 'provider', 'Claude').focus();
  await app.keyboard.press('ArrowRight');
  await expect(col(app, 'model').locator('[role="radio"][aria-checked="true"]')).toBeFocused();
  await app.keyboard.press('ArrowRight');
  await expect(col(app, 'thinking').locator('[role="radio"][aria-checked="true"]')).toBeFocused();
  await app.keyboard.press('ArrowLeft');
  await app.keyboard.press('ArrowLeft');
  await expect(opt(app, 'provider', 'Claude')).toBeFocused();
  expect(await features(app)).toEqual(before);
  // Down and Up inside the model column pick, as native radios do.
  await app.keyboard.press('ArrowRight');
  await app.keyboard.press('ArrowDown');
  await expect(checked(app, 'model')).toHaveText('Fable');
});

test('a_pick_writes_default_agent_and_all_projects_model_and_effort', async ({ app, core }) => {
  acp(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await opt(app, 'provider', 'Claude').click();
  await opt(app, 'model', 'Opus').click();
  await opt(app, 'thinking', 'high').click();
  expect(await feature(app, 'onboarding.default_agent')).toBe('claude');
  expect(((await feature(app, 'agents.new_session_defaults')) as { all: { claude: Record<string, string> } }).all.claude).toMatchObject({ model: 'opus', effort: 'high' });
  // An ACP agent keeps its own values, in its own key.
  await opt(app, 'provider', 'acme').click();
  await expect.poll(() => labels(app, 'model')).toEqual(['Agent default', 'Fast', 'Smart']);
  await opt(app, 'model', 'Smart').click();
  await opt(app, 'thinking', 'Low').click();
  expect(await feature(app, 'onboarding.default_agent')).toBe('acp:acme');
  expect(await feature(app, 'agents.acp_new_defaults')).toEqual({ acme: { model: 'smart', effort: 'low' } });
  // Each column has its Reset while it differs from the default.
  await col(app, 'thinking').getByRole('button', { name: /Reset/ }).click();
  expect(await feature(app, 'agents.acp_new_defaults')).toEqual({ acme: { model: 'smart' } });
});

test('a_model_change_drops_an_effort_the_new_model_lacks', async ({ app, core }) => {
  codexList(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await opt(app, 'provider', 'Codex').click();
  await opt(app, 'model', 'GPT-6.2 Sol').click();
  await opt(app, 'thinking', 'ultra').click();
  await expect(checked(app, 'thinking')).toHaveText('ultra');
  await opt(app, 'model', 'GPT-6.0 Lite').click();
  await expect(checked(app, 'thinking')).toHaveText('Agent default');
  const all = ((await feature(app, 'agents.new_session_defaults')) as { all: { codex: Record<string, string | undefined> } }).all.codex;
  expect(all.model).toBe('gpt-6.0-lite');
  expect(all.effort).toBeUndefined();
});

test('the_preview_uses_the_composer_chip_words', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect(preview(app)).toHaveAttribute('aria-live', 'polite');
  await expect(preview(app)).toHaveText('Last used');
  await opt(app, 'provider', 'Claude').click();
  await expect(preview(app)).toHaveText('Claude › Agent default › Agent default');
  await opt(app, 'model', 'Opus').click();
  await opt(app, 'thinking', 'xHigh').click(); // the composer names the level "xHigh"
  await expect(preview(app)).toHaveText('Claude › Opus › xHigh');
  await opt(app, 'provider', 'Plain shell').click();
  await expect(preview(app)).toHaveText('Plain shell');
  await expect(col(app, 'model')).toContainText('A terminal has no model');
});

test('opening_the_page_writes_nothing_and_an_unknown_or_not_ready_default_is_shown_as_stored', async ({ app, core }) => {
  const stored = { 'onboarding.default_agent': 'acp:gone' };
  await seed(app, stored);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect(checked(app, 'provider')).toHaveText('acp:gone');
  await expect(opt(app, 'provider', 'acp:gone')).toContainText('Not ready');
  await expect(app.locator('[data-row="newDefaultAgent"]')).toContainText('New sessions start with the first agent in the list until this one is ready.');
  await app.waitForTimeout(500);
  expect(await features(app)).toEqual(stored);
});

test('antigravity_is_offered_after_sign_in_with_its_reported_models_and_levels', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  acp(core, 'antigravity');
  await openWindow(app);
  await providers(app);
  // Approved: the option is live, first among the ACP agents, and its models and levels are the ones the agent reported.
  await expect.poll(() => labels(app, 'provider')).toEqual(['Last used', 'Claude', 'Codex', 'Antigravity', 'Plain shell']);
  await expect(opt(app, 'provider', 'Antigravity')).not.toHaveAttribute('aria-disabled', 'true');
  await opt(app, 'provider', 'Antigravity').click();
  await expect.poll(() => labels(app, 'model')).toEqual(['Agent default', 'Fast', 'Smart']);
  await expect.poll(() => labels(app, 'thinking')).toEqual(['Agent default', 'Low', 'High']);
  await expect(preview(app)).toHaveText('Antigravity › Agent default › Agent default');
});

test('a_model_turned_off_is_left_out_except_the_stored_one_marked_off', async ({ app, core }) => {
  await seed(app, { 'onboarding.default_agent': 'claude', 'agents.models_off': { claude: ['sonnet', 'haiku'] }, 'agents.new_session_defaults': { all: { claude: { model: 'sonnet' } }, projects: {} } });
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect.poll(() => labels(app, 'model')).toEqual(['Agent default', 'Fable', 'Opus', 'Sonnet (off)', 'Type a model…']);
  await expect(checked(app, 'model')).toHaveText('Sonnet (off)');
  await opt(app, 'model', 'Opus').click();
  await expect.poll(() => labels(app, 'model')).toEqual(['Agent default', 'Fable', 'Opus', 'Type a model…']); // the stored one is gone from the list once changed
});

test('a_typed_model_name_is_checked_and_stored_like_today', async ({ app, core }) => {
  await seed(app, { 'onboarding.default_agent': 'claude' });
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await opt(app, 'model', 'Type a model…').click();
  const field = app.getByRole('textbox', { name: 'Claude model name' });
  await field.fill('bad name!');
  await expect(col(app, 'model').getByRole('alert')).toContainText('Nothing was saved');
  expect(((await feature(app, 'agents.new_session_defaults')) as { all: { claude?: { model?: string } } } | undefined)?.all.claude?.model).toBeUndefined();
  await field.fill('claude-opus-5-5');
  await expect(col(app, 'model').getByRole('alert')).toHaveCount(0);
  await expect.poll(async () => ((await feature(app, 'agents.new_session_defaults')) as { all: { claude: { model: string } } }).all.claude.model).toBe('claude-opus-5-5');
  await expect(preview(app)).toHaveText('Claude › Opus 5.5 › Agent default'); // the composer names a full id the same way;
});

test('per_project_values_keep_their_source_tag', async ({ app, core }) => {
  const demo = core.project('demo');
  await seed(app, { 'onboarding.default_agent': 'claude', 'agents.new_session_defaults': { all: {}, projects: { [demo]: { claude: { model: 'haiku', effort: 'low' } } } } });
  core.shell(demo, 'alpha');
  await openWindow(app);
  await providers(app);
  await expect(col(app, 'model').locator('.ssrc')).toContainText('Changed in demo');
  await expect(col(app, 'thinking').locator('.ssrc')).toContainText('Changed in demo');
});

test('settings_search_for_default_agent_focuses_the_provider_column', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  const search = app.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('Default agent');
  await search.press('Enter');
  await expect(col(app, 'provider').locator('[role="radio"][aria-checked="true"]')).toBeFocused();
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
  // The core applied them once the agent listed its options.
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
  // The started session's tab closes any open modal when it arrives (the first acme session is acp()'s): wait for it, or
  // a slow start shuts the Settings opened next.
  await expect(app.locator('[role="tab"][aria-selected="true"]')).toHaveText('New acme session 2');
  // A terminal default starts a terminal, not a start the core refuses.
  await providers(app);
  await opt(app, 'provider', 'Plain shell').click();
  await closeSettings(app);
  const shells = () => (core.cli('snapshot', '--json').sessions as { kind: string }[]).filter((s) => s.kind === 'shell').length;
  const before = shells();
  await head.hover();
  await head.getByRole('button', { name: 'New session in demo' }).click();
  await expect.poll(shells).toBe(before + 1);
});

test('an_unready_stored_default_says_so_and_the_arrow_keys_enter_the_live_options', async ({ app, core }) => {
  await seed(app, { 'onboarding.default_agent': 'acp:gone' });
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect(opt(app, 'provider', 'acp:gone')).toHaveAttribute('aria-disabled', 'true');
  await expect(app.locator('[data-row="newDefaultAgent"]')).toContainText('until this one is ready');
  await opt(app, 'provider', 'acp:gone').focus();
  await app.keyboard.press('ArrowDown');
  await expect(checked(app, 'provider')).toHaveText('Last used');
  await expect(app.locator('[data-row="newDefaultAgent"]')).not.toContainText('until this one is ready');
});

test('antigravity_signed_out_shows_sign_in_before_its_row_is_opened_and_a_click_opens_the_row', async ({ app, core }) => {
  const cmd = path.join(core.home, 'bin/antigravity-fake');
  fs.writeFileSync(cmd, `#!/bin/sh\n[ "$1" = --version ] && { echo 'antigravity 1.5.21'; exit 0; }\nexec /usr/bin/python3 ${path.join(REPO, 'crates/nunchiro-core/tests/fixtures/acp/signin_agent.py')} ${path.join(core.home, 'agy.state')} methods:google "$@"\n`, { mode: 0o700 });
  fs.writeFileSync(agentsToml(core), tomlEntry('antigravity', cmd));
  ownerOk(core, { op: 'acp_agent_grant', name: 'antigravity', hash: ownerOk(core, { op: 'acp_agent_status', name: 'antigravity' }).view.hash });
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await expect(opt(app, 'provider', 'Antigravity')).toContainText('Sign in', { timeout: 20_000 });
  await expect(opt(app, 'provider', 'Antigravity')).toHaveAttribute('aria-disabled', 'true');
  await opt(app, 'provider', 'Antigravity').click({ force: true }); // aria-disabled: Playwright would wait for it
  await expect(app.locator('#s-accounts [data-row="antigravity"] .prv-chv')).toHaveAttribute('aria-expanded', 'true');
});
