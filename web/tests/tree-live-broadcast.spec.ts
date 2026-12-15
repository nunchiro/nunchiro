import { expect, openWindow, stripOnTop, test } from './fixtures';
import { openQuiet, seed } from './tree-seed';

test.beforeEach(({ core }) => stripOnTop(core));

test('tree live broadcast: CLI tree edits update an open window without reload', async ({ app, core }) => {
  const keep = core.project('alpha');
  const drop = core.project('beta');
  seed(core, { op: 'add', project: keep, added: true });
  openQuiet(core);
  await openWindow(app);

  await expect(app.locator('.grp[data-project="alpha"]')).toBeVisible();
  await expect(app.locator('.grp[data-project="beta"]')).toHaveCount(0);

  // Adding a project through the Unix socket pushes a live `tree` event to the open window.
  seed(core, { op: 'add', project: drop, added: true });
  await expect(app.locator('.grp[data-project="beta"]')).toBeVisible({ timeout: 5000 });

  // Removing it via `nunchiro tree remove` updates the sidebar live without a page reload.
  expect(core.run(['tree', 'remove', drop])).toContain('removed');
  await expect(app.locator('.grp[data-project="beta"]')).toHaveCount(0, { timeout: 5000 });
  await expect(app.locator('.grp[data-project="alpha"]')).toBeVisible();
});
