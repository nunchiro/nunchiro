// Command palette Reload window (`window.reload`): reloads the window cleanly and leaves Cmd+R to the native menu / browser.
import { DEFAULT_BINDINGS, areaOf } from '../src/keys';
import { expect, openWindow, test } from './fixtures';

test('window_reload_command_is_unbound_and_in_window_area', () => {
  expect(DEFAULT_BINDINGS['window.reload']).toBeUndefined();
  expect(Object.values(DEFAULT_BINDINGS).flat()).not.toContain('Meta+KeyR');
  expect(areaOf('window.reload')).toBe('Palette and window');
});

test('command_palette_reload_window_reloads_page_and_reconnects', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await app.evaluate(() => {
    (window as unknown as { __reloadMarker?: string }).__reloadMarker = 'before';
  });

  await app.keyboard.press('Meta+KeyK');
  const input = app.locator('.palette input');
  await input.waitFor();
  await input.fill('reload window');
  const row = app.locator('#palette-list [data-command="window.reload"]');
  await expect(row).toBeVisible();
  await expect(row).toContainText('Reload window');

  await Promise.all([app.waitForEvent('load'), row.click()]);
  await expect(app.locator('.status')).toContainText('Connected');
  const marker = await app.evaluate(() => (window as unknown as { __reloadMarker?: string }).__reloadMarker);
  expect(marker).toBeUndefined();
});
