// Phase 3 settings shell: five sections in the rail, every older page rehoused inside one as a fold, nothing lost.
// The section, fold and search tests failed on the 22-page rail (no `data-section` buttons, no `.sfoldhd` folds). The parity
// tests pass on both: they prove that every older page still shows its own content, which the move must not change.
import type { Page } from '@playwright/test';
import { FIELDS } from '../src/settings';
import { SECTIONS, sectionOf } from '../src/settings/shell/sections';
import { expect, openWindow, test, stripOnTop } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

const rail = (app: Page) => app.getByRole('navigation', { name: 'Settings pages' });
const section = (app: Page, id: string) => rail(app).locator(`button[data-section="${id}"]`);
const fold = (app: Page, id: string) => app.locator(`.settings button.sfoldhd[data-page="${id}"]`);
const NAMES = ['General', 'Accounts & Models', 'Machines', 'Safety & Trust', 'Appearance'];

// A page opened by an old caller (a stored page id, a palette command, a link) must land on its section and fold.
const reopenOn = async (app: Page, settingsPage: string) => {
  await app.evaluate((p) => {
    const key = 'nunchiro.settings.v1';
    localStorage.setItem(key, JSON.stringify({ ...JSON.parse(localStorage.getItem(key) ?? '{}'), settingsPage: p }));
  }, settingsPage);
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openSettings(app);
};

test('shell_five_sections: the rail has exactly five sections; a click or the keys 1 to 5 switch them', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await expect(rail(app).locator('button[data-section]')).toHaveText(NAMES.map((n, i) => new RegExp(`^${n}\\s*${i + 1}$`)));
  await expect(rail(app).locator('button[data-page]')).toHaveCount(0); // the 22 page buttons are gone from the rail
  await section(app, 'accounts').click();
  await expect(section(app, 'accounts')).toHaveAttribute('aria-current', 'page');
  await expect(app.locator('.settings h1')).toHaveText('Accounts & Models');
  // Keys 1 to 5 while no field has the typing.
  await app.locator('.settings h1').focus();
  for (const [i, name] of NAMES.entries()) {
    await app.keyboard.press(String(i + 1));
    await expect(app.locator('.settings h1')).toHaveText(name);
    await expect(section(app, SECTIONS[i].id)).toHaveAttribute('aria-current', 'page');
  }
  // A digit typed into the search box is text, not a section key; "/" brings the focus back to the box.
  const search = rail(app).getByRole('searchbox', { name: 'Search settings' });
  await search.fill('');
  await search.press('2');
  await expect(search).toHaveValue('2');
  await expect(app.locator('.settings h1')).toHaveText('Appearance');
  await app.locator('.settings h1').focus();
  await app.keyboard.press('/');
  await expect(search).toBeFocused();
  await expect(search).toHaveValue('2'); // the "/" key itself was not typed
  // Esc clears the query first; a second Esc (empty box) closes Settings.
  await app.keyboard.press('Escape');
  await expect(search).toHaveValue('');
  await expect(app.getByRole('dialog', { name: 'Settings' })).toBeVisible();
});

test('shell_folds: a fold opens its page in place and closes again; General has ten', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await section(app, 'general').click();
  const ids = await app.locator('.settings .sfoldhd').evaluateAll((els) => els.map((e) => e.getAttribute('data-page')));
  expect(ids).toEqual(expect.arrayContaining(['general', 'onboarding', 'inapp-browser', 'alerts', 'keys', 'notes', 'git', 'projects', 'history', 'about']));
  await goPage(app, 'keys');
  await expect(app.locator('#spage-keys .keys-page')).toBeVisible();
  await expect(fold(app, 'keys')).toHaveAttribute('aria-current', 'page');
  await fold(app, 'keys').click();
  await expect(fold(app, 'keys')).toHaveAttribute('aria-expanded', 'false');
  await expect(app.locator('#spage-keys')).toHaveCount(0);
  await fold(app, 'keys').click();
  await expect(app.locator('#spage-keys .keys-page')).toBeVisible();
});

// Each older page and one control that proves its component is the whole one (the Online Themes gallery, the key hint
// alphabet, the usage dashboard, the machine list, ...): found inside the page's fold.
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
// Pages with no catalogue field: their component draws something under the fold.
const PLAIN = ['onboarding', 'inapp-browser', 'notes', 'projects', 'about', 'team', 'assistants', 'plugins'];

for (const [page, at] of PARITY) {
  test(`shell_parity: ${page} opened by an old page id lands on ${sectionOf(page)} with ${at}`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'alpha');
    await openWindow(app);
    await reopenOn(app, page);
    await expect(section(app, sectionOf(page))).toHaveAttribute('aria-current', 'page');
    await expect(fold(app, page)).toHaveAttribute('aria-expanded', 'true');
    await expect(fold(app, page)).toHaveAttribute('aria-current', 'page');
    await expect(app.locator(`#spage-${page} ${at}`).first()).toBeAttached();
  });
}

test('shell_parity: every other older page opens inside its section and draws its component', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  for (const page of PLAIN) {
    await goPage(app, page);
    await expect(section(app, sectionOf(page))).toHaveAttribute('aria-current', 'page');
    await expect(app.locator(`#spage-${page} .sbody > *`).first(), page).toBeAttached();
  }
  // The registry still lists every field: each one is on a page some section hosts.
  const hosted = SECTIONS.flatMap((s) => s.pages);
  expect(FIELDS.filter((f) => !hosted.includes(f.page)).map((f) => f.key)).toEqual([]);
});

test('shell_search: a match in any section opens that section and its fold, focused on the setting', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  const search = rail(app).getByRole('searchbox', { name: 'Search settings' });
  const results = app.getByRole('list', { name: 'Matching settings' });
  for (const [label, sec, page, at] of [
    ['Browse themes online', 'appearance', 'appearance', '[data-setting="themeBrowse"]'],
    ['Auto-clean merged worktrees', 'general', 'git', '[data-setting="autoCleanWorktrees"]'],
    ['Allow phone and web access', 'machines', 'browser', '[data-setting="browserAccess"]'],
    ['Keep terminal history', 'general', 'history', '[data-setting="history"]'],
    ['Terminal font size', 'appearance', 'terminal', '[data-setting="termFontSize"]'],
  ] as const) {
    await search.fill(label);
    await results.getByRole('button').first().click();
    await expect(section(app, sec), label).toHaveAttribute('aria-current', 'page');
    await expect(fold(app, page), label).toHaveAttribute('aria-expanded', 'true');
    await expect(app.locator(`#spage-${page} ${at}`).first(), label).toBeFocused();
  }
  // A query keeps only the sections with a match in the rail; clearing it brings the five back.
  await search.fill('Browse themes online');
  await expect(rail(app).locator('button[data-section]')).toHaveCount(1);
  await search.fill('');
  await expect(rail(app).locator('button[data-section]')).toHaveCount(5);
});
