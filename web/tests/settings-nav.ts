// The Settings nav's built-in pages, in one place for every spec that checks the nav (coordinator, ticket 267). The list is
// BUILTIN_PAGES itself (src/features/builtin.ts), so a new built-in page is added there once.
import { expect, type Locator, type Page } from '@playwright/test';
import { BUILTIN_PAGES } from '../src/features/builtin';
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

// 1-click grouped rail: `goPage` clicks `nav button[data-page="<id>"]` directly and waits for aria-current="page".
// Accepts page ids, current English titles, and legacy titles so existing specs keep working cleanly.
const TITLE_ID: Record<string, string> = {
  Extensions: 'extensions',
  'Skill Library': 'extensions',
  Team: 'team',
  'Permissions & Approvals': 'approvals',
  Notes: 'notes',
  'Nunchiro plugins': 'plugins',
  Projects: 'projects',
  'In-app browser': 'inapp-browser',
  Browser: 'inapp-browser',
  'macOS permissions': 'permissions',
  About: 'about',
  Onboarding: 'onboarding',
  'Artifact libraries': 'libraries',
  'SSH machines': 'machines',
};

/** Every page id the rail currently lists, in rail order. */
export async function allPageIds(app: Page) {
  return app.locator('.settings > nav button[data-page]').evaluateAll((els) => els.map((e) => e.getAttribute('data-page')!));
}

export async function goPage(from: Page | Locator, page: string) {
  const app = 'page' in from && typeof from.page === 'function' ? from.page() : (from as Page); // a Locator names its window
  const id = TITLE_ID[page] ?? BUILTIN_PAGES.find((p) => p === page || LABELS[`settings.page.${p}`] === page) ?? page;
  const btn = app.locator(`.settings > nav button[data-page="${id}"]`);
  if ((await btn.getAttribute('aria-current')) !== 'page') await btn.click();
  await expect(btn).toHaveAttribute('aria-current', 'page');
}

/** Skill Library, the Skills tab: one entry of the menu "Add skill" beside the search. */
export async function addSkill(app: Page, entry: 'New skill' | 'Add a skill from a folder') {
  await app.locator('.ext-bar').getByRole('button', { name: 'Add skill', exact: true }).click();
  await app.getByRole('menu', { name: 'Add skill' }).getByRole('menuitem', { name: entry, exact: true }).click();
}

/** Settings > Projects, one project's page: shows one of its tabs and returns its panel. */
export const projectTab = async (app: Page, name: 'General' | 'Worktrees' | 'Lead and rules') => {
  const tab = app.locator('.pj-one').getByRole('tab', { name, exact: true });
  await tab.click();
  await expect(tab).toHaveAttribute('aria-selected', 'true');
  return app.locator('.pj-one').getByRole('tabpanel', { name, exact: true });
};

/** The project page's Lead and rules tab, which a link to the rules opens. */
export const rulesPanel = (app: Page) => app.locator('.settings .pj-one').getByRole('tabpanel', { name: 'Lead and rules', exact: true });

/** Settings > Extensions: shows one of its four tabs. */
export const extTab = async (app: Page, name: 'Skills' | 'MCP servers' | 'Hooks' | 'Agent plugins') => {
  const tab = app.locator('.settings').getByRole('tab', { name: new RegExp(`^${name}( \\d+)?$`) }); // the number of its rows follows the name
  await tab.click();
  await expect(tab).toHaveAttribute('aria-selected', 'true');
};
