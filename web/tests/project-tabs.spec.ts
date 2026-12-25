// Settings > Projects > a project: its settings stand on tabs. A search result opens the tab that holds the setting, and
// a search shows the matches of every tab.
import { execFileSync } from 'node:child_process';
import { expect, openWindow, test, type Core } from './fixtures';
import type { Page } from '@playwright/test';
import { owner } from './leader-990';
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
  await app.keyboard.press('End');
  await expect(tab(app, 'Lead and rules')).toBeFocused();
  await expect(titles(app)).toHaveText(['Lead', 'Checks', 'While it works']);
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

test('project_tabs_old_rules_link: a link to the rules at their old page opens the rules of the chosen project', async ({ app, core }) => {
  await openProject(app, core);
  await expect(tab(app, 'General')).toHaveAttribute('aria-selected', 'true');
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:settings.field', { detail: { page: 'team', key: 'place' } })));
  await expect(app.locator('.settings .phd h1')).toHaveText('Projects');
  await expect(tab(app, 'Lead and rules')).toHaveAttribute('aria-selected', 'true');
  await expect(one(app).getByRole('radiogroup', { name: 'Reviews' }).getByRole('radio', { name: 'Auto', exact: true })).toBeFocused();
});

test('project_lead_card_opens_bots: the Lead card names no Lead yet and its button opens the Bots view', async ({ app, core }) => {
  await openProject(app, core);
  const lead = (await projectTab(app, 'Lead and rules')).getByRole('region', { name: 'Lead', exact: true });
  await expect(lead).toContainText('No Lead yet');
  await lead.getByRole('button').click();
  await expect(app.locator('.botsv')).toBeVisible();
});

test('project_merge_ask_is_one_control: a choice sets both stored rules, the note follows the branch, and a stored Custom stays until a choice', async ({ app, core }) => {
  const dir = core.project('alpha');
  execFileSync('git', ['init', '-q', '-b', 'main', dir]);
  execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-q', '--allow-empty', '-m', 'first']);
  const rules = () => {
    const p = owner(core, { op: 'task', operation: 'list', project: dir }).Ok.place;
    return [p.ask_main !== false, p.ask_merge === true];
  };
  owner(core, { op: 'task', operation: 'main-ask', project: dir, text: 'off' });
  owner(core, { op: 'task', operation: 'merge-ask', project: dir, text: 'on' });
  await openProject(app, core);
  const wt = await projectTab(app, 'Worktrees');
  const row = wt.locator('[data-row="projects.mergeAsk"]');
  await expect(row.getByRole('radio', { name: 'Custom' })).toBeChecked();
  expect(rules()).toEqual([false, true]);
  await row.getByRole('radio', { name: 'Default branch' }).click();
  await expect.poll(rules).toEqual([true, false]);
  await expect(row.getByRole('radio', { name: 'Custom' })).toHaveCount(0);
  await expect(row).toContainText('With an automatic branch, every merge asks you.');
  await wt.getByRole('combobox', { name: 'Default branch', exact: true }).selectOption('main');
  await expect(row).toContainText('Reviewed task work joins the branch of the Lead without a card.', { timeout: 5_000 });
  await row.getByRole('radio', { name: 'Every merge' }).click();
  await expect.poll(rules).toEqual([true, true]);
  await row.getByRole('button', { name: /Reset/ }).click();
  await expect.poll(rules).toEqual([true, false]);
});
