// Settings shell parity: 1-click grouped rail, every page opened directly, zero folds, nothing lost.
import type { Page } from '@playwright/test';
import { FIELDS } from '../src/settings';
import { NAV } from '../src/features/builtin';
import { expect, openWindow, test, stripOnTop } from './fixtures';
import { openSettings } from './settings-modal';
import { allPageIds, goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

const rail = (app: Page) => app.getByRole('navigation', { name: 'Settings pages' });
const navBtn = (app: Page, id: string) => rail(app).locator(`button[data-page="${id}"]`);

// A page opened by an old caller (a stored page id, a palette command, a link) must land on that page directly.
const reopenOn = async (app: Page, settingsPage: string) => {
  await app.evaluate((p) => {
    const key = 'nunchiro.settings.v1';
    localStorage.setItem(key, JSON.stringify({ ...JSON.parse(localStorage.getItem(key) ?? '{}'), settingsPage: p }));
  }, settingsPage);
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openSettings(app);
};

test('shell_grouped_rail: one click per page, no folds, "/" focuses search and Esc clears before closing', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await expect(rail(app).locator('button[data-section]')).toHaveCount(0);
  await expect(app.locator('.pfold, .sfoldhd, kbd.skey')).toHaveCount(0);
  await navBtn(app, 'providers').click();
  await expect(navBtn(app, 'providers')).toHaveAttribute('aria-current', 'page');
  await expect(app.locator('.settings .phd h1')).toHaveText('Providers');
  // "/" brings focus back to search while no field takes typing; Esc clears query first, second Esc closes Settings.
  const search = rail(app).getByRole('searchbox', { name: 'Search settings' });
  await app.locator('.settings .phd h1').focus();
  await app.keyboard.press('/');
  await expect(search).toBeFocused();
  await search.fill('font');
  await expect(search).toHaveValue('font');
  await app.keyboard.press('Escape');
  await expect(search).toHaveValue('');
  await expect(app.getByRole('dialog', { name: 'Settings' })).toBeVisible();
});

// Each page and one control that proves its component is rendered intact.
const PARITY: [page: string, at: string][] = [
  ['general', '[data-setting="language"]'],
  ['general', 'input[name="lifetime"]'],
  ['alerts', 'input[name="strip"]'],
  ['alerts', '[data-setting="soundDone"]'],
  ['keys', '[data-setting="hintKeys"]'],
  ['keys', '[data-setting="hintKinds"]'],
  ['keys', '.ksearch input[type="search"]'],
  ['git', '[data-setting="autoPull"]'],
  ['git', '[data-setting="branchPrefix"]'],
  ['history', '[data-setting="history"]'],
  ['providers', '#s-accounts'],
  ['usage', '#s-usage'],
  ['extensions', '[data-setting="hooks"]'],
  ['machines', '#h-machines'],
  ['browser', '[data-setting="browserAccess"]'],
  ['libraries', '[data-setting="artifactLibs"]'],
  ['appearance', '[data-setting="themes"]'],
  ['appearance', '[data-setting="themeBrowse"]'],
  ['appearance', '[data-setting="themeImport"]'],
  ['terminal', '[data-setting="termFontSize"]'],
  ['layout', '[data-setting="barsAutohide"]'],
];
// Pages with no catalogue field: their component draws something under `.sbody`.
const PLAIN = ['onboarding', 'inapp-browser', 'notes', 'projects', 'about', 'team', 'assistants', 'plugins'];

for (const [page, at] of PARITY) {
  test(`shell_parity: ${page} opened by saved page id renders ${at}`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'alpha');
    await openWindow(app);
    await reopenOn(app, page);
    await expect(navBtn(app, page)).toHaveAttribute('aria-current', 'page');
    await expect(app.locator(`.settings .sbody[data-page-host="${page}"] ${at}`).first()).toBeAttached();
  });
}

test('shell_parity: every other page opens in one click and draws its component', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  for (const page of PLAIN) {
    await goPage(app, page);
    await expect(navBtn(app, page)).toHaveAttribute('aria-current', 'page');
    await expect(app.locator(`.settings .sbody[data-page-host="${page}"] > *`).first(), page).toBeAttached();
  }
  const listed = new Set([...Object.values(NAV).flat(), 'history']);
  expect(FIELDS.filter((f) => !listed.has(f.page)).map((f) => f.key)).toEqual([]);
});

test('shell_search: a match opens its page directly, focused on the setting', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  const allCount = (await allPageIds(app)).length;
  const search = rail(app).getByRole('searchbox', { name: 'Search settings' });
  const results = app.getByRole('list', { name: 'Matching settings' });
  for (const [label, page, at] of [
    ['Browse themes online', 'appearance', '[data-setting="themeBrowse"]'],
    ['Auto-clean merged worktrees', 'git', '[data-setting="autoCleanWorktrees"]'],
    ['Allow phone and web access', 'browser', '[data-setting="browserAccess"]'],
    ['Keep terminal history', 'history', '[data-setting="history"]'],
    ['Terminal font size', 'terminal', '[data-setting="termFontSize"]'],
  ] as const) {
    await search.fill(label);
    await results.getByRole('button').first().click();
    await expect(navBtn(app, page), label).toHaveAttribute('aria-current', 'page');
    await expect(app.locator(`.settings .sbody[data-page-host="${page}"] ${at}`).first(), label).toBeFocused();
  }
  // A query keeps only the matching pages in the rail; clearing it brings them all back.
  await search.fill('Browse themes online');
  await expect(rail(app).locator('button[data-page]')).toHaveCount(1);
  await search.fill('');
  await expect(rail(app).locator('button[data-page]')).toHaveCount(allCount);
});
