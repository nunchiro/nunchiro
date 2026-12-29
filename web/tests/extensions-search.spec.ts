// Settings search on the Skill Library page. The page's alias names hooks and
// orchestration, so every row of the page matched either word and Enter took the first listed (the hook switch). A hit
// whose own label matches comes first; each hit is titled with its switch's own label.
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';

const HOOKS = 'Add Nunchiro hooks to new sessions';
const ORCH = 'Orchestration skill for new sessions';
const found = (app: Page) => app.getByRole('list', { name: 'Matching settings' }).getByRole('button');

for (const [query, label] of [
  ['orchestration', ORCH],
  ['hooks', HOOKS],
] as const) {
  test(`extensions search: "${query}" and Enter focuses the switch "${label}", and its hit is titled with that label`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'alpha');
    await openWindow(app);
    await openSettings(app);
    const search = app.getByRole('searchbox', { name: 'Search settings' });
    await search.fill(query);
    await expect(found(app).first()).toHaveText(`${label} · Skill Library`);
    // Every hit on the page is titled with the label its switch shows (the hook hit read the opposite: "Do not add").
    await expect(found(app).filter({ hasText: 'Do not add' })).toHaveCount(0);
    await search.press('Enter');
    const control = app.getByRole('switch', { name: label, exact: true });
    await expect(control).toBeFocused();
  });
}

test('settings_search_clears_the_page_search: a hit of the Settings search is not hidden by the words of the page', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await app.locator('.settings > nav button[data-page="extensions"]').click();
  const words = app.getByRole('searchbox', { name: 'Search skills' });
  const control = app.getByRole('switch', { name: ORCH, exact: true });
  await expect(control).toBeVisible();
  await words.fill('nothing-here');
  await expect(control).toBeHidden();
  const search = app.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('orchestration');
  await search.press('Enter');
  await expect(control).toBeFocused();
  await expect(words).toHaveValue('');
});

test('skill_library_is_the_name: the menu, the title and the palette name the page Skill Library', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  const page = app.locator('.settings > nav button[data-page="extensions"]');
  await expect(page).toHaveText('Skill Library');
  await page.click();
  await expect(app.locator('.settings .phd h1')).toHaveText('Skill Library');
  await expect(app.locator('.settings')).not.toContainText(/\bExtensions\b/);
});

test('old_names_still_find_the_page: a search for an old name lists its switches', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  const search = app.getByRole('searchbox', { name: 'Search settings' });
  for (const name of ['Skill Library', 'Extensions', 'Skills & hooks', '확장', '拡張機能', '扩展', '擴充功能', 'Extensiones', 'Extensões']) {
    await search.fill(name);
    await expect(found(app).filter({ hasText: `${ORCH} · Skill Library` }), name).toHaveCount(1);
  }
});

for (const [locale, old] of [['en-US', 'Extensions'], ['ko-KR', '확장'], ['ja-JP', '拡張機能'], ['zh-CN', '扩展'], ['zh-TW', '擴充功能'], ['es-ES', 'Extensiones'], ['fr-FR', 'Extensions'], ['pt-BR', 'Extensões']] as const)
  test.describe(locale, () => {
    test.use({ locale });
    test(`old_name_in_the_palette_${locale}: the old name of the page still finds its settings`, async ({ app, core }) => {
      const s = core.shell(core.project('demo'), 'alpha');
      await app.goto('/'); // not openWindow: its Connected check is English
      await app.locator(`.tab[data-tab="${s.id}"]`).waitFor();
      await app.keyboard.press('Meta+KeyK');
      await app.getByRole('dialog').getByRole('combobox').first().fill(old);
      for (const key of ['extSkills', 'extMcp', 'orchEnabled']) await expect(app.locator(`#palette-list [data-command="settings.extensions.${key}"]`), key).toHaveCount(1);
    });
  });
