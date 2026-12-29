// A registered Settings page (Extensions is one) keeps the focus on its title after the click that opened it, as a
// built-in page does: its own field no longer takes the focus once its list loads.
import { expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test('registered_page_title_takes_focus: Extensions opened from the nav focuses its title, also after its MCP list loads', async ({ app, core }) => {
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'Extensions');
  const title = app.locator('.settings .phd h1');
  await expect(title).toHaveText('Skill Library');
  await expect(app.locator('.ext-dir').first()).toBeVisible(); // the list loaded
  await app.waitForTimeout(300);
  await expect(title).toBeFocused();
});
