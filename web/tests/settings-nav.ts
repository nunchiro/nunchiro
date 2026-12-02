// The Settings nav's built-in pages, in one place for every spec that checks the nav (coordinator, ticket 267). The list is
// BUILTIN_PAGES itself (src/features/builtin.ts), so a new built-in page is added there once; settings-shell.spec.ts checks
// that list against final.html. A feature page registered through the ticket 250 seams (features/*.tsx, absorb tickets
// 251-278) joins its group after that group's built-in pages, so the specs check the built-in pages in final order and
// allow registered pages after them, instead of pinning the whole nav.
import { expect, type Locator, type Page } from '@playwright/test';
import { BUILTIN_PAGES } from '../src/features/builtin';
import { sectionOf } from '../src/settings/shell/sections';
import { en as common } from '../src/i18n/areas/common';
import { en as settingsArea } from '../src/i18n/areas/settings';

const LABELS: Record<string, string> = { ...common, ...settingsArea };

/** The built-in pages' English nav titles, in nav order. */
export const BUILTIN_TITLES = BUILTIN_PAGES.map((id) => LABELS[`settings.page.${id}`]);

/** Every built-in page button (a selector list matches in document order). */
export const BUILTIN_BUTTONS = BUILTIN_PAGES.map((id) => `button[data-page="${id}"]`).join(', ');

/** In each nav group: [built-in ids, registered ids, whether every registered page comes after the group's built-ins]. */
export const groupsOf = (nav: Locator) =>
  nav.getByRole('group').evaluateAll(
    (groups, builtin) =>
      groups.map((g) => {
        const ids = [...g.querySelectorAll('button[data-page]')].map((b) => b.getAttribute('data-page')!);
        const mine = ids.filter((id) => !builtin.includes(id));
        return { builtin: ids.filter((id) => builtin.includes(id)), registered: mine, after: ids.every((id, i) => builtin.includes(id) || ids.slice(i).every((x) => !builtin.includes(x))) };
      }),
    BUILTIN_PAGES,
  );

// Phase 3 (settings shell): the rail has five sections and each page is a fold inside one. `goPage` does what a click on the
// old page button did: it chooses the page's section, opens the page's fold and waits until the page is drawn. `page` is a
// page id or its English title (the name the old button carried).
const TITLE_ID: Record<string, string> = {
  'Skills & hooks': 'extensions', Team: 'team', Assistants: 'assistants', Notes: 'notes', Plugins: 'plugins', Projects: 'projects',
  'In-app browser': 'inapp-browser', Permissions: 'permissions', About: 'about', Onboarding: 'onboarding',
  'Phone and web access': 'browser', 'Artifact libraries': 'libraries', 'SSH machines': 'machines',
};
/** Every page id the shell hosts, in rail order (each section's folds read in turn); leaves the last section shown. */
export async function allPageIds(app: Page) {
  const ids: string[] = [];
  for (const id of ['general', 'accounts', 'machines', 'safety', 'appearance']) {
    await app.locator(`.settings > nav button[data-section="${id}"]`).click();
    ids.push(...(await app.locator('.settings .sfoldhd').evaluateAll((els) => els.map((e) => e.getAttribute('data-page')!))));
  }
  return ids;
}

export async function goPage(from: Page | Locator, page: string) {
  const app = 'page' in from && typeof from.page === 'function' ? from.page() : (from as Page); // a Locator names its window
  const id = TITLE_ID[page] ?? BUILTIN_PAGES.find((p) => p === page || LABELS[`settings.page.${p}`] === page) ?? page;
  const rail = app.locator(`.settings > nav button[data-section="${sectionOf(id)}"]`);
  if ((await rail.getAttribute('aria-current')) !== 'page') await rail.click();
  const fold = app.locator(`.settings button.sfoldhd[data-page="${id}"]`);
  if ((await fold.getAttribute('aria-expanded')) !== 'true') await fold.click();
  await expect(fold).toHaveAttribute('aria-expanded', 'true');
}
