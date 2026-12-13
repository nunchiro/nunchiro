// Provider update badges (status-bar chip, Settings rail badge, provider row badge) and opt-in idle auto-update toggle.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import { REPO, expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const FAKE = path.join(REPO, 'crates/nunchiro-core/tests/fixtures/accounts/update-fake.sh');
const servers: http.Server[] = [];
test.afterEach(() => {
  for (const s of servers.splice(0)) s.close();
});

async function registry(answers: Record<string, string>) {
  const server = http.createServer((req, res) => {
    const body = answers[req.url ?? ''];
    res.writeHead(body === undefined ? 404 : 200, { 'Content-Type': 'application/json' });
    res.end(body ?? '');
  });
  servers.push(server);
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  return `http://127.0.0.1:${(server.address() as AddressInfo).port}/`;
}

const version = (v: string) => JSON.stringify({ version: v });

function install(from: string, to: string) {
  fs.mkdirSync(path.dirname(to), { recursive: true });
  fs.copyFileSync(from, to);
  fs.chmodSync(to, 0o700);
}

async function setupTools(
  app: Page,
  core: Core,
  opts: {
    claudeInstalled: string;
    claudeLatest?: string;
    codexInstalled: string;
    codexLatest?: string;
    codexCask?: boolean;
  },
) {
  const user = core.env.HOME!;
  const bin = path.join(core.home, 'bin');
  fs.writeFileSync(path.join(user, 'fake-version-claude'), `${opts.claudeInstalled} (Claude Code)\n`);
  fs.writeFileSync(path.join(user, 'fake-version-codex'), `codex-cli ${opts.codexInstalled}\n`);
  fs.writeFileSync(path.join(user, 'fake-next-version'), `${opts.claudeLatest ?? opts.claudeInstalled} (Claude Code)\n`);

  const claude = path.join(user, '.local/share/claude/versions', opts.claudeInstalled);
  install(FAKE, claude);
  fs.rmSync(path.join(bin, 'claude'), { force: true });
  fs.symlinkSync(claude, path.join(bin, 'claude'));

  fs.rmSync(path.join(bin, 'codex'), { force: true });
  if (opts.codexCask) {
    const brewed = path.join(user, 'homebrew/Caskroom/codex', opts.codexInstalled, 'codex-aarch64-apple-darwin');
    install(FAKE, brewed);
    fs.symlinkSync(brewed, path.join(bin, 'codex'));
  } else {
    install(FAKE, path.join(bin, 'codex'));
  }

  const answers: Record<string, string> = {};
  if (opts.claudeLatest) answers['/@anthropic-ai/claude-code/latest'] = version(opts.claudeLatest);
  if (opts.codexLatest) answers['/@openai/codex/latest'] = version(opts.codexLatest);

  core.run(['serve', 'stop'], 10_000);
  core.env.NUNCHIRO_UPDATE_REGISTRY = await registry(answers);
  await core.restart();

  await app.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, core.boot());
  await openWindow(app);
}

test('status_bar_chip_and_badges_hidden_when_zero_updates', async ({ app, core }) => {
  await setupTools(app, core, {
    claudeInstalled: '2.1.320',
    claudeLatest: '2.1.320',
    codexInstalled: '0.170.0',
    codexLatest: '0.170.0',
  });

  // Status-bar chip is completely hidden when 0 updates exist.
  await expect(app.locator('footer.status [data-field="cli-updates-chip"]')).toHaveCount(0);

  await openSettings(app);
  await expect(app.locator('.settings > nav button[data-page="providers"] [data-field="providers-update-badge"]')).toHaveCount(0);

  await goPage(app, 'providers');
  const listbox = app.locator('#s-accounts [role="listbox"]');
  await expect(listbox).toBeVisible();
  await expect(listbox.locator('[data-field="provider-update-badge"]')).toHaveCount(0);

  // Opt-in idle auto-update toggle defaults OFF.
  const toggle = app.locator('[data-row="providers.auto_update_idle"] input[role="switch"]');
  await expect(toggle).toBeVisible();
  await expect(toggle).not.toBeChecked();
});

test('status_bar_chip_clicks_to_providers_and_shows_rail_and_row_badges', async ({ app, core }) => {
  await setupTools(app, core, {
    claudeInstalled: '2.1.319',
    claudeLatest: '2.1.320',
    codexInstalled: '0.161.0',
    codexLatest: '0.170.0',
    codexCask: true,
  });

  // Status bar right side shows "2 CLI updates" chip and clicks straight into Settings > Providers.
  const chip = app.locator('footer.status [data-field="cli-updates-chip"]');
  await expect(chip).toBeVisible({ timeout: 15_000 });
  await expect(chip).toContainText('2 CLI updates');
  await expect(chip).toHaveAttribute('data-count', '2');

  await chip.click();
  await expect(app.locator('.settings[role="region"][data-page="providers"]')).toBeVisible();

  // Providers rail item shows calm numeric count badge "2" and accessible label announcing the count.
  const railBtn = app.locator('.settings > nav button[data-page="providers"]');
  await expect(railBtn).toHaveAttribute('aria-label', 'Providers, 2 updates available');
  const railBadge = railBtn.locator('[data-field="providers-update-badge"]');
  await expect(railBadge).toBeVisible();
  await expect(railBadge).toHaveText('2');

  // Outdated provider rows show inline non-button status badge directly in the left list without clicking each one.
  const listbox = app.locator('#s-accounts [role="listbox"]');
  await expect(listbox.locator('[role="option"][data-agent="claude"] [data-field="provider-update-badge"]')).toHaveText('New version');
  await expect(listbox.locator('[role="option"][data-agent="codex"] [data-field="provider-update-badge"]')).toHaveText('New version');
  await expect(listbox.locator('[role="option"][data-agent="antigravity"] [data-field="provider-update-badge"]')).toHaveCount(0);
});

test('idle_auto_update_toggle_defaults_off_persists_on_and_updates_supported_tool_only', async ({ app, core }) => {
  await setupTools(app, core, {
    claudeInstalled: '2.1.319',
    claudeLatest: '2.1.320',
    codexInstalled: '0.161.0',
    codexLatest: '0.170.0',
    codexCask: true,
  });

  const readAutoUpdate = () => {
    const file = path.join(core.home, 'settings.json');
    if (!fs.existsSync(file)) return undefined;
    return (JSON.parse(fs.readFileSync(file, 'utf8')) as { features?: Record<string, unknown> }).features?.['providers.auto_update_idle'];
  };

  // Before opting in: Claude has not been auto-updated.
  const chip = app.locator('footer.status [data-field="cli-updates-chip"]');
  await expect(chip).toHaveText(/2 CLI updates/, { timeout: 15_000 });
  expect(fs.existsSync(path.join(core.env.HOME!, 'update.log'))).toBe(false);

  await chip.click();
  const toggle = app.locator('[data-row="providers.auto_update_idle"] input[role="switch"]');
  await expect(toggle).toBeVisible();
  await expect(toggle).not.toBeChecked();

  // Turn ON and verify persistence in settings.json + automatic update of supported Claude (not Homebrew Cask Codex).
  fs.writeFileSync(path.join(core.env.HOME!, 'fake-mode'), 'ok');
  await toggle.click();
  await expect(toggle).toBeChecked();
  await expect.poll(readAutoUpdate).toBe(true);

  // Supported Claude auto-updates quietly while idle (0 live sessions); Homebrew Cask Codex stays untouched and leaves 1 CLI update.
  await expect
    .poll(() => {
      const p = path.join(core.env.HOME!, 'update.log');
      return fs.existsSync(p) ? fs.readFileSync(p, 'utf8') : '';
    }, { timeout: 15_000 })
    .toBe('claude update\n');

  await expect(app.locator('#s-accounts .acct-agent[data-agent="claude"] .prv-ver')).toHaveText('2.1.320', { timeout: 15_000 });
  const railBtn = app.locator('.settings > nav button[data-page="providers"]');
  const railBadge = railBtn.locator('[data-field="providers-update-badge"]');
  await expect(railBadge).toHaveText('1', { timeout: 15_000 });
  await expect(railBtn).toHaveAttribute('aria-label', 'Providers, 1 update available');
  await expect(app.locator('footer.status [data-field="cli-updates-chip"]')).toContainText('1 CLI update');

  // Reload confirms persisted ON state, and toggling OFF clears it.
  await app.reload();
  await openSettings(app);
  await goPage(app, 'providers');
  const reloadedToggle = app.locator('[data-row="providers.auto_update_idle"] input[role="switch"]');
  await expect(reloadedToggle).toBeChecked({ timeout: 15_000 });
  await reloadedToggle.click();
  await expect(reloadedToggle).not.toBeChecked();
  await expect.poll(readAutoUpdate).toBeUndefined();
});

test('status_bar_uses_calm_background_cadence_when_providers_closed', async ({ app, core }) => {
  await setupTools(app, core, {
    claudeInstalled: '2.1.319',
    claudeLatest: '2.1.320',
    codexInstalled: '0.170.0',
    codexLatest: '0.170.0',
  });

  // Track every `agent_update_state` RPC sent from the window.
  let updateStateCalls = 0;
  await app.route('**/api', async (route) => {
    const body = route.request().postData() ?? '';
    if (body.includes('"agent_update_state"')) updateStateCalls++;
    await route.continue();
  });

  // Wait for the initial checked chip to appear in StatusBar while Providers page stays closed.
  const chip = app.locator('footer.status [data-field="cli-updates-chip"]');
  await expect(chip).toContainText('1 CLI update', { timeout: 15_000 });

  // Wait 6.5s (> 5s active idle cadence) with Providers closed: zero extra polls should fire.
  const settledCount = updateStateCalls;
  await app.waitForTimeout(6_500);
  expect(updateStateCalls).toBe(settledCount);
});
