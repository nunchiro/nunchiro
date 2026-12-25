// Ticket 253 (G22), ticket 1040: Settings › Projects › a project › Worktrees (features/wt-files.tsx) saves per project to
// the core's `worktree.shared`; a path outside the project is refused by the core and never stored.
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, test, type Core } from './fixtures';
import { goPage, projectTab } from './settings-nav';

const stored = (core: Core) => {
  try {
    return JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features?.['worktree.shared'];
  } catch {
    return undefined;
  }
};

test('worktree_paths_are_never_cut: a long path is stored whole, and one that the core refuses stays in its field with the error', async ({ app, core }) => {
  const dir = core.project('one');
  core.shell(dir, 'alpha');
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'projects');
  await app.locator('.pj-row .pj-open').first().click();
  const sec = await projectTab(app, 'Worktrees');
  const long = `${'folder/'.repeat(42)}end`; // 297 characters
  const refused = `${'folder/'.repeat(150)}end`; // over the core's 1,024 bytes
  for (const [button, name, kept] of [['Add a shared file', 'Path to share', () => stored(core)?.[dir]?.files?.map((f: { path: string }) => f.path)], ['Add a folder', 'Folder to check out', () => stored(core)?.[dir]?.sparse]] as const) {
    const field = sec.getByRole('textbox', { name, exact: true });
    await sec.getByRole('button', { name: button, exact: true }).click();
    await field.pressSequentially(long);
    await field.press('Enter');
    await expect.poll(kept).toEqual([long]);
    await sec.getByRole('button', { name: button, exact: true }).click();
    await field.fill(refused);
    await field.press('Enter');
    await expect(sec.locator('.err')).toBeVisible();
    await expect(field).toHaveValue(refused);
    expect(kept()).toEqual([long]);
    await field.press('Escape');
  }
});

test('git_page_shared_files_rows_per_project_scope', async ({ app, core }) => {
  const one = core.project('one');
  const two = core.project('two');
  core.shell(one, 'alpha');
  core.shell(two, 'beta');
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  // Ticket 1040: the settings search finds the rows and opens Projects (the list: the field needs a project); the
  // project's own page holds them, with no project select.
  await app.getByRole('searchbox', { name: 'Search settings' }).fill('sparse checkout');
  await app.getByRole('list', { name: 'Matching settings' }).getByRole('button', { name: /Sparse checkout/ }).click();
  await expect(app.locator('.settings .phd h1')).toHaveText('Projects');
  const openProject = async (name: string) => {
    const back = app.locator('.pj-one').getByRole('button', { name: 'Projects', exact: true });
    if (await back.count()) await back.click();
    await app.locator('.pj-row').filter({ hasText: name }).locator('.pj-open').click();
    await expect(app.locator('.pj-one').getByRole('heading', { level: 2, name })).toBeVisible();
  };
  await app.waitForTimeout(3100); // a search hit keeps looking for its field for 3 s (SettingsView `want`) and would take the focus from the typing below
  await openProject('two');
  const sec = await projectTab(app, 'Worktrees');
  await expect(sec.locator('.srow .snm').filter({ hasText: /Shared files|Sparse checkout/ })).toHaveText(['Shared files', 'Sparse checkout']);
  await expect(sec.locator('select')).toHaveCount(1);
  await expect(sec.getByRole('combobox', { name: 'Default branch', exact: true })).toBeVisible();
  // A path is added as Link, the default, for the chosen project only.
  const plus = sec.getByRole('button', { name: 'Add a shared file', exact: true });
  const add = sec.getByRole('textbox', { name: 'Path to share', exact: true });
  await plus.click();
  await add.fill('.env');
  await add.press('Enter');
  await expect.poll(() => stored(core)?.[two]?.files).toEqual([{ path: '.env', mode: 'link' }]);
  expect(stored(core)?.[one]).toBeUndefined();
  await expect(plus).toBeFocused();
  await sec.getByRole('radiogroup', { name: 'How .env is shared' }).getByRole('radio', { name: 'Copy' }).click();
  await expect.poll(() => stored(core)?.[two]?.files).toEqual([{ path: '.env', mode: 'copy' }]);
  // The core refuses a path outside the project; the row says why and nothing is stored.
  await plus.click();
  await add.fill('../secret');
  await add.press('Enter');
  await expect(sec.locator('.err')).toContainText('outside the project');
  await expect(add).toHaveValue('../secret');
  await add.press('Escape');
  expect(stored(core)?.[two]?.files).toHaveLength(1);
  // Sparse folders are added one by one; leaving the field adds what was typed.
  const folder = sec.getByRole('textbox', { name: 'Folder to check out', exact: true });
  await sec.getByRole('button', { name: 'Add a folder', exact: true }).click();
  await folder.fill('web');
  await folder.press('Enter');
  await expect.poll(() => stored(core)?.[two]?.sparse).toEqual(['web']);
  await sec.getByRole('button', { name: 'Add a folder', exact: true }).click();
  await folder.fill(' docs ');
  await folder.blur();
  await expect.poll(() => stored(core)?.[two]?.sparse).toEqual(['web', 'docs']);
  // The other project has none of it. The way back to the list opened General again.
  await openProject('one');
  await projectTab(app, 'Worktrees');
  await expect(plus).toBeVisible();
  await expect(sec.locator('.wtfiles, .place-path')).toHaveCount(0);
  // Removing the last path and resetting the folders drops the project's entry.
  await openProject('two');
  await projectTab(app, 'Worktrees');
  await sec.getByRole('button', { name: 'Remove .env' }).click();
  await sec.getByRole('button', { name: /Reset Sparse checkout/ }).click();
  await expect.poll(() => stored(core)).toBeUndefined();
});
