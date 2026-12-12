// Verifies the web half of macOS Reduce Transparency and native menu nunchiro:command dispatch.
import { expect, openWindow, test } from './fixtures';

test('reduce transparency event toggles html attribute and removes glass blur', async ({ app, core }) => {
  core.project('demo');
  await openWindow(app);
  const readState = () =>
    app.evaluate(() => {
      const root = document.documentElement;
      const rootStyle = getComputedStyle(root);
      return {
        attr: root.hasAttribute('data-reduce-transparency'),
        glassFilter: rootStyle.getPropertyValue('--glass-filter').trim(),
      };
    });
  expect((await readState()).attr).toBe(false);
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:reduce-transparency', { detail: true })));
  await expect.poll(async () => (await readState()).attr).toBe(true);
  await expect.poll(async () => (await readState()).glassFilter).toBe('none');
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:reduce-transparency', { detail: false })));
  await expect.poll(async () => (await readState()).attr).toBe(false);
  await expect.poll(async () => (await readState()).glassFilter).not.toBe('none');
});

test('native menu command events reach the command registry through useGlobalKeys', async ({ app, core }) => {
  const p = core.project('demo');
  core.shell(p, 'one');
  await openWindow(app);
  // View > Command Palette… and View > Show/Hide Toolbars dispatch via nunchiro:command.
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:command', { detail: 'palette.open' })));
  await expect(app.getByRole('dialog', { name: 'Command palette' })).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(app.getByRole('dialog', { name: 'Command palette' })).toHaveCount(0);
  // Edit > Find in Files… opens the search pane.
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:command', { detail: 'search.open' })));
  await expect(app.locator('.search, [data-widget="search"], input[placeholder*="Search"]').first()).toBeVisible();
});
