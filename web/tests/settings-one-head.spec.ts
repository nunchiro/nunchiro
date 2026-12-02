// One head per Settings page (the scorecard's design check): the window draws exactly one title, the section's, and every
// page inside it, built-in and registered, is one fold whose line carries the page's own name. On a built-in page the name
// and the description are the ones its label table names. English only: the Korean lines used to be compared with a
// mockup that is not part of this repository.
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
    const fold = app.locator(`.sfoldhd[data-page="${id}"]`);
    await expect(fold, id).toHaveAttribute('aria-current', 'page');
    await expect(app.locator('.settings h1'), id).toHaveCount(1); // one title for the window: the section's
    await expect(app.locator('.sfold[data-open]'), id).toHaveCount(1); // one page open at a time
    const builtin = BUILTIN_PAGES.includes(id);
    expect(!builtin || LABELS[`settings.page.${id}`], id).toBeTruthy();
    if (!builtin) {
      await expect(fold.locator('.sfoldtt'), id).toHaveText(/\S/);
      continue;
    }
    await expect(fold.locator('.sfoldtt'), id).toHaveText(LABELS[`settings.page.${id}`]);
    await expect(app.locator(`#spage-${id} .sfoldtop p`), id).toHaveText(LABELS[`settings.desc.${id}`]);
  }
});
