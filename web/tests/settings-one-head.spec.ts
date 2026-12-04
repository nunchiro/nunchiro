// One head per Settings page: the window draws exactly one h1 (the page's title) and its own description.
import { BUILTIN_PAGES } from '../src/features/builtin';
import { en as common } from '../src/i18n/areas/common';
import { en as settingsArea } from '../src/i18n/areas/settings';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { openSettings } from './settings-modal';
import { allPageIds, goPage } from './settings-nav';

const LABELS: Record<string, string> = { ...common, ...settingsArea };

test.beforeEach(({ core }) => stripOnTop(core));

test('settings_one_head: every Settings page has exactly one head, with its own title', async ({ app, core }) => {
  test.setTimeout(90_000);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  const pages = await allPageIds(app);
  // Every built-in page is walked, and the registered ones with them.
  expect(pages.filter((id) => BUILTIN_PAGES.includes(id)).sort()).toEqual([...BUILTIN_PAGES].sort());
  expect(pages.length).toBeGreaterThan(BUILTIN_PAGES.length);
  await goPage(app, 'terminal'); // so General, first in the loop, is a change
  for (const id of pages) {
    await goPage(app, id);
    await expect(app.locator(`.settings > nav button[data-page="${id}"]`), id).toHaveAttribute('aria-current', 'page');
    await expect(app.locator('.settings h1'), id).toHaveCount(1);
    const builtin = BUILTIN_PAGES.includes(id);
    expect(!builtin || LABELS[`settings.page.${id}`], id).toBeTruthy();
    if (!builtin) {
      await expect(app.locator('.settings .phd h1'), id).toHaveText(/\S/);
      continue;
    }
    await expect(app.locator('.settings .phd h1'), id).toHaveText(LABELS[`settings.page.${id}`]);
    await expect(app.locator('.settings .phd .sdesc'), id).toHaveText(LABELS[`settings.desc.${id}`]);
  }
});
