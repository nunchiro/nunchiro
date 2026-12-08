// End-to-end window tests for sealed agent browser default, one-time migration card, and Settings > Browser toggle.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, stripOnTop, test, type Core } from './fixtures';
import { icon, sidebar } from './d5b';
import { goPage } from './settings-nav';

type Fake = { __calls: [string, Record<string, unknown>][] };

const fakeApp = (page: Page) =>
  page.addInitScript(() => {
    const w = window as unknown as Fake & { __TAURI_INTERNALS__: unknown };
    w.__calls = [];
    w.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      invoke: (cmd: string, args: Record<string, unknown>) => {
        w.__calls.push([cmd, args]);
        if (cmd === 'browser_profiles') {
          return Promise.resolve({ list: [{ id: 'default', name: '', live: 0 }], default: 'default', picked: null });
        }
        return Promise.resolve(null);
      },
      metadata: {},
    };
  });

const calls = (page: Page, cmd: string) =>
  page.evaluate((c) => (window as unknown as Fake).__calls.filter((x) => x[0] === c).map((x) => x[1]), cmd);

const features = (home: string) =>
  JSON.parse(fs.readFileSync(path.join(home, 'settings.json'), 'utf8')).features ?? {};

const openBrowserSettings = async (app: Page) => {
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'inapp-browser');
  await expect(app.getByRole('region', { name: 'Agent browsers' })).toBeVisible();
};

const restartAsExistingInstall = async (app: Page, core: Core) => {
  core.run(['serve', 'stop', '--yes']);
  const settingsPath = path.join(core.home, 'settings.json');
  const disk = JSON.parse(fs.readFileSync(settingsPath, 'utf8'));
  delete disk.features['browser.agent_default'];
  fs.writeFileSync(settingsPath, JSON.stringify(disk));
  await core.restart();
  await app.addInitScript((boot) => {
    (window as unknown as { __NUNCHIRO__: unknown }).__NUNCHIRO__ = boot;
  }, core.boot());
};

test.beforeEach(({ core }) => stripOnTop(core));

test('settings_agent_browser_toggle_and_red_warning', async ({ app, core }) => {
  await fakeApp(app);
  await openWindow(app);
  await openBrowserSettings(app);
  const section = app.getByRole('region', { name: 'Agent browsers' });
  await expect(section.locator('[data-field="agent-browser-shared"]')).toHaveCount(0);

  await section.getByRole('radio', { name: 'Shared' }).click();
  await expect.poll(() => features(core.home)['browser.agent_default']).toBe('built-in');
  const warn = section.locator('[data-field="agent-browser-shared"]');
  await expect(warn).toBeVisible();
  await expect(warn).toHaveAttribute('role', 'alert');
  await expect(warn).toHaveClass(/conflict/);
  await expect(warn).toHaveText('Agent browsers share your logins');

  await section.getByRole('radio', { name: 'Sealed' }).click();
  await expect.poll(() => features(core.home)['browser.agent_default']).toBe('sealed');
  await expect(section.locator('[data-field="agent-browser-shared"]')).toHaveCount(0);
  await expect.poll(() => calls(app, 'browser_close_legacy_agent_views')).toHaveLength(1);
});

test('existing_install_migration_card_yes_seals_and_closes_legacy_views', async ({ app, core }) => {
  await fakeApp(app);
  await restartAsExistingInstall(app, core);
  await openWindow(app);
  await icon(app, 'right', 'Decisions').click();
  const side = sidebar(app, 'right');
  await expect(side).toContainText('Agent browsers share your logins today. Seal them?');
  await side.getByRole('button', { name: 'Yes' }).click();

  await expect.poll(() => features(core.home)['browser.agent_default']).toBe('sealed');
  await expect.poll(() => calls(app, 'browser_close_legacy_agent_views')).toHaveLength(1);
  await expect(side).toContainText('Nothing waiting');
});

test('existing_install_migration_card_no_writes_built_in_and_shows_warning', async ({ app, core }) => {
  await fakeApp(app);
  await restartAsExistingInstall(app, core);
  await openWindow(app);
  await icon(app, 'right', 'Decisions').click();
  const side = sidebar(app, 'right');
  await expect(side).toContainText('Agent browsers share your logins today. Seal them?');
  await side.getByRole('button', { name: 'No' }).click();

  await expect.poll(() => features(core.home)['browser.agent_default']).toBe('built-in');
  await expect(side).toContainText('Nothing waiting');

  await openBrowserSettings(app);
  await expect(app.locator('[data-field="agent-browser-shared"]')).toHaveText('Agent browsers share your logins');
});
