// Settings > Model routing, "Auto may use": what each row shows, and what a check stores. A real core with fake agents; what
// OpenRouter and the usage records say comes from this file (both would need the net or days of records).
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { ownerOk } from './acp-fakes';
import { REPO, codexFake, expect, openWindow, stripOnTop, test, type Core } from './fixtures';
import { en, es, fr, ja, ko, pt, zhHans, zhHant } from '../src/i18n/areas/auto-accounts';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

type Features = Record<string, any>;
const features = (core: Core): Features => JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features ?? {};
const elsewhere = (core: Core, patch: Features) => ownerOk(core, { op: 'quit_settings', patch: { features: patch } });
/** What the file holds, past the core's own checks: the core reads it at its next start. */
async function storedAs(app: Page, core: Core, patch: Features) {
  core.run(['serve', 'stop']);
  const file = path.join(core.home, 'settings.json');
  const now = JSON.parse(fs.readFileSync(file, 'utf8'));
  fs.writeFileSync(file, JSON.stringify({ ...now, features: { ...now.features, ...patch } }));
  await core.restart();
  // The new core has its own port and token.
  await app.addInitScript((boot) => void (window.__NUNCHIRO__ = boot), core.boot());
}

const SECOND = '0123456789abcdef0123456789abcdef';
const CAPS = { mode: 'per_day', per_run_micro_usd: 1_000_000, per_day_micro_usd: 20_000_000, harness: 'codex' };
const registry = (core: Core) => path.join(core.home, 'accounts.toml');
const entry = (agent: string, id: string, label: string) => `\n[[accounts]]\nagent = "${agent}"\nid = "${id}"\nlabel = "${label}"\n`;

/** Signed-in fake agents, and one more Codex account. A folder with `.out` in it is signed out. */
function agents(core: Core) {
  const fake = (name: string, dir: string, status: string, yes: string, no: string) =>
    `#!/bin/sh\nD="\${${dir}}"\ncase "$1" in --version) echo "${name} 1.0.0"; exit 0;; esac\nif [ "$1 $2" = "${status}" ]; then [ -e "$D/.out" ] && { ${no}; exit 1; }; ${yes}; exit 0; fi\nexec /bin/cat\n`;
  const claude = `echo '{"loggedIn": true, "authMethod": "claude.ai", "apiProvider": "firstParty", "subscriptionType": "max"}'`;
  fs.writeFileSync(path.join(core.home, 'bin/claude'), fake('claude', 'CLAUDE_CONFIG_DIR', 'auth status', claude, `echo '{"loggedIn": false}'`), { mode: 0o700 });
  fs.writeFileSync(path.join(core.home, 'bin/codex'), codexFake(fake('codex', 'CODEX_HOME', 'login status', `echo 'Logged in using ChatGPT' >&2`, `echo 'Not logged in' >&2`)), { mode: 0o700 });
  for (const dir of ['claude-home', 'codex-home', `accounts/codex/${SECOND}`]) fs.mkdirSync(path.join(core.home, dir), { recursive: true, mode: 0o700 });
  fs.writeFileSync(registry(core), `version = 1\n${entry('codex', SECOND, 'second')}`);
}

/** `settings`: an answer to a settings request in place of the core's. */
type Said = { router?: object | null; usage?: object[]; agy?: boolean; settings?: (request: Features) => object | undefined };
/** Puts `said` in place of the core's answers. Returns the saves that the window sends. */
async function answer(app: Page, said: Said = {}) {
  const saves: Features[] = [];
  const now = Math.floor(Date.now() / 1000);
  const usage = said.usage ?? [
    { agent: 'claude', id: 'own', session: { left_pct: 80, resets_at: now + 3600 }, weekly: { left_pct: 40, resets_at: now + 3 * 86_400 } },
    { agent: 'codex', id: 'own', weekly: { left_pct: 8, resets_at: now + 3 * 86_400 } },
  ];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      const answer = (Ok: object) => ws.send(JSON.stringify({ id: f.id, response: { Ok } }));
      const op = f?.request?.op;
      if (op === 'account_usage') return answer({ type: 'account_usage', rows: usage });
      if (op === 'provider_openrouter_status' && said.router) return answer({ type: 'openrouter_status', status: { connected: true, fresh: true, harness: 'claude', overflow_cap: 'off', hermes_installed: false, ...said.router } });
      if (op === 'acp_agents' && said.agy) return answer({ type: 'acp_agents', terminal: [], acp: [{ name: 'antigravity', label: 'Antigravity', command: 'agy', args: [], env: [], source: 'known', state: 'approved' }], file: '' });
      if (op === 'quit_settings' && f.request.patch) saves.push(f.request.patch);
      const instead = op === 'quit_settings' ? said.settings?.(f.request) : undefined;
      if (instead) return ws.send(JSON.stringify({ id: f.id, response: instead }));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return saves;
}

/** The page, with `said` in place of the core's answers. */
async function open(app: Page, said: Said = {}) {
  const saves = await answer(app, said);
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'team');
  const list = app.getByRole('region', { name: 'Auto may use' });
  await expect(list.getByText('Checking…')).toHaveCount(0);
  const row = (id: string) => list.locator(`[data-auto-row="${id}"]`);
  return { list, row, check: (name: string) => list.getByRole('checkbox', { name, exact: true }), saves };
}

test.beforeEach(({ core }) => {
  stripOnTop(core);
  core.shell(core.project('demo'), 'alpha');
  agents(core);
});

test('auto_use_defaults: the default accounts are checked, with room and reset, and the page writes nothing', async ({ app }) => {
  const { list, row, check, saves } = await open(app, { agy: true });
  await expect(list.getByText('Applies to all styles. An account that is off still works in a session that you open yourself.')).toBeVisible();
  await expect(check('Claude')).toBeChecked();
  await expect(check('Codex · Default')).toBeChecked();
  await expect(check('Codex · second')).not.toBeChecked();
  await expect(row('claude:own')).toContainText(/40% left · resets \w{3}/);
  await expect(row('codex:own')).toContainText('8% left');
  await expect(row(`codex:${SECOND}`)).toContainText('Room left is not known yet');
  await expect(row('antigravity')).toContainText('Auto cannot use it yet: Nunchiro cannot check its plan. It works when a task names it.');
  await expect(row('antigravity').getByRole('checkbox')).toHaveCount(0);
  await expect(row('openrouter'), 'no key and no limit stored').toHaveCount(0);
  expect(await list.locator('[data-auto-row]').evaluateAll((rows) => rows.map((r) => (r as HTMLElement).dataset.autoRow))).toEqual(['claude:own', 'codex:own', `codex:${SECOND}`, 'antigravity']);
  expect(saves).toEqual([]);
});

test('auto_use_first_save: the first change writes every checked row and is built on the defaults', async ({ app, core }) => {
  const { row, check, saves } = await open(app);
  await row(`codex:${SECOND}`).click(); // the whole row is the check's label
  await expect(check('Codex · second')).toBeChecked();
  await expect.poll(() => features(core)['accounts.auto']).toEqual(['claude:own', 'codex:own', `codex:${SECOND}`]);
  expect(Object.keys(saves[0].expected).sort()).toEqual(['accounts.auto', 'accounts.default.claude', 'accounts.default.codex']);
  await check('Claude').focus();
  await app.keyboard.press('Space');
  await expect.poll(() => features(core)['accounts.auto']).toEqual(['codex:own', `codex:${SECOND}`]);
  await expect(check('Claude')).not.toBeChecked();
  expect(Object.keys(saves[1].expected)).toEqual(['accounts.auto']);
});

test('auto_use_keeps_and_drops: an account without a row stays in the list, and the other kinds go', async ({ app, core }) => {
  elsewhere(core, { 'accounts.auto': ['codex:gone', 'openrouter', 'claude:own', 'acp:antigravity'] });
  const { check } = await open(app);
  await expect(check('Claude')).toBeChecked();
  await expect(check('Codex · Default')).not.toBeChecked();
  await check('Codex · Default').click();
  await expect.poll(() => features(core)['accounts.auto']).toEqual(['claude:own', 'codex:own', 'codex:gone']);
});

test('auto_use_default_gone: a default account that no longer exists does not turn on the built-in one', async ({ app, core }) => {
  elsewhere(core, { 'accounts.default.codex': 'gone' });
  const { check } = await open(app);
  await expect(check('Codex · Default')).not.toBeChecked();
  await check('Codex · second').click();
  await expect.poll(() => features(core)['accounts.auto']).toEqual(['claude:own', `codex:${SECOND}`]);
});

test('auto_use_default_changed: the first change is refused when another window changed a default account', async ({ app, core }) => {
  const { list, check } = await open(app);
  elsewhere(core, { 'accounts.default.codex': SECOND });
  await check('Claude').click();
  await expect(list.getByRole('alert')).toContainText('This setting was changed in another window.');
  await expect(check('Codex · second')).toBeChecked();
  await expect(check('Codex · Default')).not.toBeChecked();
  await expect(check('Claude')).toBeChecked();
  expect(features(core)['accounts.auto']).toBeUndefined();
  await check('Claude').click();
  await expect.poll(() => features(core)['accounts.auto']).toEqual([`codex:${SECOND}`]);
  await expect(list.getByRole('alert')).toHaveCount(0);
});

test('auto_use_default_changed_paid: a change of OpenRouter takes the message of the refused plan away', async ({ app, core }) => {
  elsewhere(core, { 'team.overflow': { enabled: false, ...CAPS } });
  const { list, check } = await open(app, { router: {} });
  elsewhere(core, { 'accounts.default.codex': SECOND });
  await check('Claude').click();
  await expect(list.getByRole('alert')).toContainText('This setting was changed in another window.');
  await check('OpenRouter $').click();
  await expect(check('OpenRouter $')).toBeChecked();
  await expect(list.getByRole('alert')).toHaveCount(0);
});

test('auto_use_two_windows: the older of two windows is refused and shows the new list', async ({ app, core }) => {
  const { list, check } = await open(app);
  elsewhere(core, { 'accounts.auto': ['claude:own'] });
  await check('Codex · second').click();
  await expect(list.getByRole('alert')).toContainText('This setting was changed in another window.');
  await expect(check('Codex · Default')).not.toBeChecked();
  await expect(check('Codex · second')).not.toBeChecked();
  expect(features(core)['accounts.auto']).toEqual(['claude:own']);
});

test('auto_use_states: a row that cannot work says why, and its check still shows and changes the choice', async ({ app, core }) => {
  fs.writeFileSync(path.join(core.home, 'claude-home/.out'), '');
  fs.rmSync(path.join(core.home, `accounts/codex/${SECOND}`), { recursive: true });
  elsewhere(core, { 'accounts.auto': ['claude:own', `codex:${SECOND}`], 'accounts.metered': ['codex:own'] });
  const { row, check } = await open(app);
  await expect(row('claude:own')).toContainText('Signed out');
  await expect(row('codex:own')).toContainText('Pays per use here');
  await expect(row(`codex:${SECOND}`)).toContainText("This account's folder cannot be read");
  await expect(check('Codex · second')).toBeChecked();
  await check('Claude').click();
  await expect.poll(() => features(core)['accounts.auto'], 'the account whose folder is away stays on').toEqual([`codex:${SECOND}`]);
});

test('auto_use_openrouter: its check is the switch of its limit, and off and on again keeps the limit', async ({ app, core }) => {
  elsewhere(core, { 'accounts.auto': ['claude:own'], 'team.overflow': { enabled: true, ...CAPS } });
  const { row, check, list } = await open(app, { router: { overflow_left_micro_usd: 14_000_000 } });
  await expect(check('OpenRouter $')).toBeChecked();
  await expect(row('openrouter')).toContainText('Used when no plan has room');
  await expect(row('openrouter')).toContainText('$14 left today');
  await check('OpenRouter $').click();
  await expect.poll(() => features(core)['team.overflow']).toEqual({ enabled: false, ...CAPS });
  await check('OpenRouter $').click();
  await expect.poll(() => features(core)['team.overflow']).toEqual({ enabled: true, ...CAPS });
  expect(features(core)['accounts.auto'], 'the plans are another setting').toEqual(['claude:own']);
  await check('Claude').click();
  await expect(list).toContainText('Auto uses only paid accounts now.');
});

test('auto_use_limit_reached: with nothing left today the list says that Auto starts nothing at OpenRouter', async ({ app, core }) => {
  elsewhere(core, { 'team.overflow': { enabled: true, ...CAPS } });
  const { row, check, list } = await open(app, { router: { overflow_left_micro_usd: 0 } });
  await expect(row('openrouter')).toContainText('$0 left today');
  await expect(list.getByRole('status')).toHaveText('OpenRouter limit reached. Auto starts no work there.');
  await check('OpenRouter $').click();
  await expect(list.getByRole('status'), 'off: its limit does not matter').toHaveCount(0);
});

test('auto_use_under_a_cent: an amount that a start can still use never reads as nothing', async ({ app, core }) => {
  elsewhere(core, { 'team.overflow': { enabled: true, ...CAPS, per_run_micro_usd: 1_000 } });
  const { row, list } = await open(app, { router: { overflow_left_micro_usd: 5_000 } });
  await expect(row('openrouter')).toContainText('<$0.01 left today');
  await expect(list.getByRole('status')).toHaveCount(0);
});

test('auto_use_no_limit: without a limit OpenRouter cannot be checked, and the link opens its page', async ({ app }) => {
  const { row, check } = await open(app, { router: {} });
  await expect(check('OpenRouter $')).toBeDisabled();
  await expect(check('OpenRouter $')).not.toBeChecked();
  await expect(row('openrouter')).toContainText('Set a limit first');
  await row('openrouter').getByRole('button', { name: 'Open its page in Providers' }).click();
  await expect(app.locator('#s-accounts').getByRole('group', { name: 'OpenRouter' })).toBeVisible();
});

test('auto_use_everything_off: the list says that Auto starts nothing', async ({ app, core }) => {
  const { list, check } = await open(app);
  await check('Claude').click();
  await expect(check('Claude')).not.toBeChecked();
  await expect(list).not.toContainText('No account is on for Auto');
  await check('Codex · Default').click();
  await expect(list.getByRole('status')).toHaveText('No account is on for Auto, so it starts no work.');
  await expect.poll(() => features(core)['accounts.auto']).toEqual([]);
});

test('auto_use_unreadable_list: a stored list that cannot be read shows no check, and a choice repairs only what it says', async ({ app, core }) => {
  await storedAs(app, core, { 'accounts.auto': 'broken', 'team.overflow': { enabled: true, ...CAPS } });
  const { list, check } = await open(app, { router: {} });
  await expect(list).toContainText('The saved list cannot be read. Choose again.');
  for (const name of ['Claude', 'Codex · Default', 'Codex · second', 'OpenRouter $']) await expect(check(name)).not.toBeChecked();
  await check('Claude').click();
  await expect.poll(() => features(core)['accounts.auto']).toEqual(['claude:own']);
  await expect(check('OpenRouter $'), 'paid use was shown as off').not.toBeChecked();
  expect(features(core)['team.overflow']).toEqual({ enabled: false, ...CAPS });
  await expect(list).not.toContainText('The saved list cannot be read');
});

test('auto_use_unreadable_name: a name that only the core refuses makes the list unreadable, and paid use shows as off', async ({ app, core }) => {
  await storedAs(app, core, { 'accounts.auto': ['claude:own', 'acp:BAD'], 'team.overflow': { enabled: true, ...CAPS } });
  const { list, check, saves } = await open(app, { router: {} });
  await expect(list).toContainText('The saved list cannot be read. Choose again.');
  for (const name of ['Claude', 'Codex · Default', 'OpenRouter $']) await expect(check(name)).not.toBeChecked();
  await check('Claude').click();
  await check('Codex · Default').click(); // at once: built on the first choice, which may still be on its way
  await expect.poll(() => features(core)['accounts.auto']).toEqual(['claude:own', 'codex:own']);
  await expect(check('OpenRouter $')).not.toBeChecked();
  expect(features(core)['team.overflow']).toEqual({ enabled: false, ...CAPS });
  expect(saves.map((s) => Object.keys(s.features)), 'the core turns paid use off, not the window').toEqual([['accounts.auto'], ['accounts.auto']]);
  await expect(list).not.toContainText('The saved list cannot be read');
});

test('auto_use_unreadable_paid: a choice of OpenRouter beside an unreadable list turns it on, with no plan', async ({ app, core }) => {
  await storedAs(app, core, { 'accounts.auto': 'broken', 'team.overflow': { enabled: true, ...CAPS } });
  const { list, check } = await open(app, { router: {} });
  await expect(check('OpenRouter $')).not.toBeChecked();
  await check('OpenRouter $').click();
  await expect(check('OpenRouter $')).toBeChecked();
  await expect.poll(() => features(core)['accounts.auto']).toEqual([]);
  expect(features(core)['team.overflow']).toEqual({ enabled: true, ...CAPS });
  await expect(list).toContainText('Auto uses only paid accounts now.');
});

test('auto_use_unreadable_refused: a refused repair changes nothing, and the list still says that it cannot be read', async ({ app, core }) => {
  await storedAs(app, core, { 'accounts.auto': 'broken', 'team.overflow': { enabled: true, ...CAPS } });
  let refuse = true;
  const { list, check } = await open(app, { router: {}, settings: (r) => (refuse && r.patch ? { Err: 'settings unreadable' } : undefined) });
  await check('Claude').click();
  await expect(list.getByRole('alert')).toBeVisible();
  await expect(list).toContainText('The saved list cannot be read. Choose again.');
  for (const name of ['Claude', 'OpenRouter $']) await expect(check(name)).not.toBeChecked();
  refuse = false;
  await check('Claude').click();
  await expect.poll(() => features(core)['accounts.auto']).toEqual(['claude:own']);
  await expect(check('Claude')).toBeChecked();
  await expect(check('OpenRouter $')).not.toBeChecked();
});

test('auto_use_incomplete_paid: OpenRouter cannot be changed while the account list is incomplete', async ({ app, core }) => {
  elsewhere(core, { 'accounts.auto': [], 'team.overflow': { enabled: false, ...CAPS } });
  fs.writeFileSync(registry(core), 'version = 9\n');
  const { list, check } = await open(app, { router: {} });
  await expect(list).toContainText('Nothing is saved until it is repaired.');
  await expect(check('OpenRouter $')).toBeDisabled();
});

test('auto_use_incomplete: a registry of another version disables the plans until it is repaired', async ({ app, core }) => {
  elsewhere(core, { 'accounts.default.codex': SECOND });
  fs.writeFileSync(registry(core), 'version = 9\n');
  const { list, check, saves } = await open(app);
  await expect(list).toContainText('The account list could not be read completely. Nothing is saved until it is repaired.');
  await expect(check('Claude')).toBeDisabled();
  await expect(check('Codex')).toBeDisabled();
  await expect(check('Codex'), 'the default is another account').not.toBeChecked();
  expect(saves).toEqual([]);
  // Repaired, beside the old set-aside file: Codex is still on.
  fs.writeFileSync(registry(core), `version = 1\n${entry('codex', SECOND, 'second')}`);
  await goPage(app, 'git');
  await goPage(app, 'team');
  await expect(check('Codex · second')).toBeChecked();
  await expect(check('Codex · second')).toBeEnabled();
  await check('Claude').click();
  await expect.poll(() => features(core)['accounts.auto']).toEqual([`codex:${SECOND}`]);
});

test('auto_use_unreadable_registry: the reason is on the page with Try again, and nothing can be saved', async ({ app, core }) => {
  fs.writeFileSync(registry(core), 'version = ');
  const { list, check } = await open(app);
  await expect(list).toContainText('Nothing is saved until it is repaired.');
  await expect(check('Claude')).toBeDisabled();
  await expect(list.locator('[data-auto-row="claude:own"]')).toContainText('The plan could not be checked');
  fs.writeFileSync(registry(core), `version = 1\n${entry('codex', SECOND, 'second')}`);
  await list.getByRole('button', { name: 'Try again' }).click();
  await expect(check('Codex · second')).toBeEnabled();
  await expect(list.getByRole('alert')).toHaveCount(0);
});

test('auto_use_languages: each language has its own words, and no row is wider than the card', async ({ app, core }) => {
  test.setTimeout(120_000);
  elsewhere(core, { 'accounts.auto': [], 'team.overflow': { enabled: false, ...CAPS } });
  await answer(app, { agy: true, router: { overflow_left_micro_usd: 14_000_000 } });
  await app.goto('/');
  await openSettings(app);
  await goPage(app, 'team'); // a reload keeps the page
  for (const [language, words] of Object.entries({ en, ko, ja, 'zh-Hans': zhHans, 'zh-Hant': zhHant, es, fr, pt })) {
    await app.evaluate((l) => {
      const key = 'nunchiro.settings.v1';
      localStorage.setItem(key, JSON.stringify({ ...JSON.parse(localStorage.getItem(key) ?? '{}'), language: l }));
    }, language);
    await app.reload();
    const list = app.getByRole('region', { name: words['autoUse.title'], exact: true });
    await expect(list, language).toContainText(words['autoUse.desc']);
    await expect(list.locator('[data-auto-row="antigravity"]')).toContainText(words['autoUse.antigravity']);
    await expect(list.locator('[data-auto-row="openrouter"]')).toContainText(words['autoUse.paid']);
    await expect(list.locator('[data-auto-row="claude:own"]')).toContainText(words['autoUse.left'].replace('{pct}', '40'));
    await expect(list.getByRole('status')).toHaveText(words['autoUse.nothing']);
    for (const width of [1440, 700]) {
      await app.setViewportSize({ width, height: 900 });
      const wide = await list.locator('.auto-row, .auto-row *').evaluateAll((all) => all.filter((e) => e.clientWidth > 0 && e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent));
      expect(wide, `${language} at ${width}`).toEqual([]);
    }
  }
});

test('auto_use_shots @shots: the list with every kind of row, in light and dark, and in a narrow window', async ({ app, core }) => {
  const shots = path.join(REPO, '.nunchiro-shots');
  fs.mkdirSync(shots, { recursive: true });
  elsewhere(core, { 'accounts.auto': ['claude:own', 'codex:own'], 'team.overflow': { enabled: true, ...CAPS } });
  const { list, check } = await open(app, { agy: true, router: { overflow_left_micro_usd: 14_000_000 } });
  for (const scheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    await app.setViewportSize({ width: 1440, height: 900 });
    await list.scrollIntoViewIfNeeded();
    await app.screenshot({ path: path.join(shots, `auto-may-use-page-${scheme}.png`) });
    await list.screenshot({ path: path.join(shots, `auto-may-use-${scheme}.png`) });
    await app.setViewportSize({ width: 640, height: 900 });
    await list.screenshot({ path: path.join(shots, `auto-may-use-narrow-${scheme}.png`) });
  }
  await app.setViewportSize({ width: 1440, height: 900 });
  for (const name of ['Claude', 'Codex · Default', 'OpenRouter $']) await check(name).click();
  await expect(list.getByRole('status')).toBeVisible();
  await list.screenshot({ path: path.join(shots, 'auto-may-use-off-dark.png') });
});
