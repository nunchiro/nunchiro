// Settings > Projects > a project: its settings stand on tabs. A search result opens the tab that holds the setting, and
// a search shows the matches of every tab.
import { expect, openWindow, test, type Core } from './fixtures';
import type { Page } from '@playwright/test';
import { goPage, projectTab } from './settings-nav';
import { openSettings } from './settings-modal';

const one = (app: Page) => app.locator('.settings .pj-one');
const tab = (app: Page, name: string) => one(app).getByRole('tab', { name, exact: true });
const titles = (app: Page) => one(app).locator('section h2:visible');

async function openProject(app: Page, core: Core) {
  const dir = core.project('alpha');
  core.shell(dir, 'a');
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'projects');
  await app.locator(`.pj-row[data-project="${dir}"] .pj-open`).click();
  await expect(one(app)).toBeVisible();
  return dir;
}

test('project_tabs_split_the_page: General opens first, each tab shows its own cards, and the arrow keys move between tabs', async ({ app, core }) => {
  await openProject(app, core);
  await expect(tab(app, 'General')).toHaveAttribute('aria-selected', 'true');
  await expect(titles(app)).toHaveText(['Project', 'Sessions you start', 'Remove']);
  await tab(app, 'General').focus();
  await app.keyboard.press('ArrowRight');
  await expect(tab(app, 'Worktrees')).toBeFocused();
  await expect(tab(app, 'Worktrees')).toHaveAttribute('aria-selected', 'true');
  await expect(titles(app)).toHaveText(['Branch and merging', 'Setup', 'Files']);
  // The page list did not move with the arrow key.
  await expect(app.locator('.settings > nav button[data-page="projects"]')).toHaveAttribute('aria-current', 'page');
  await app.keyboard.press('Home');
  await expect(tab(app, 'General')).toBeFocused();
  await expect(titles(app)).toHaveText(['Project', 'Sessions you start', 'Remove']);
});

test('project_tabs_follow_a_search_result: the tab of the setting opens and the setting takes the focus', async ({ app, core }) => {
  await openProject(app, core);
  await expect(tab(app, 'General')).toHaveAttribute('aria-selected', 'true');
  const search = app.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('cleanup script');
  // While the search stands, its match shows although General is the open tab.
  await expect(one(app).getByLabel('Cleanup script', { exact: true })).toBeVisible();
  await expect(one(app).getByLabel('Setup script', { exact: true })).toBeHidden();
  await app.getByRole('list', { name: 'Matching settings' }).getByRole('button', { name: /Cleanup script/ }).click();
  await expect(tab(app, 'Worktrees')).toHaveAttribute('aria-selected', 'true');
  await expect(one(app).getByLabel('Cleanup script', { exact: true })).toBeFocused();
  // Another project opens at General again.
  await one(app).locator('.pj-crumb').click();
  await app.locator('.pj-row .pj-open').first().click();
  await expect(tab(app, 'General')).toHaveAttribute('aria-selected', 'true');
});

test('project_tabs_fit_a_narrow_window: the tab row stays inside the page', async ({ app, core }) => {
  await app.setViewportSize({ width: 760, height: 700 });
  await openProject(app, core);
  await projectTab(app, 'Worktrees');
  const over = await one(app).evaluate((el) => {
    const page = el.getBoundingClientRect();
    return [...el.querySelectorAll('[role="tab"]')].filter((b) => b.getBoundingClientRect().right > page.right + 1 || b.getBoundingClientRect().height < 24).length;
  });
  expect(over).toBe(0);
});
