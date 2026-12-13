// SET-IA-01 (OD-13): Settings IA and the locked nouns. `Machines` is the one machine list, page `browser` (Phone & web access)
// is the phone door of This Mac only, `What comes to you` lives on Notifications, and the two Claude Studio catalogue themes
// are the default themes (owner 2026-12-13, ending the OD-8 wait). RAIL_MAX stays 22 (settings-rail-fit.spec.ts).
import { expect, openWindow, test } from './fixtures';
import { mockMachines, row } from './machines-mock';
import { goPage } from './settings-nav';
import { card, cards, harness, openTheme, search, stored, token } from './theme-harness';
import { BUILTIN_FIELDS } from '../src/features/builtin';

const openSettings = (app: import('@playwright/test').Page) => app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();

test('browser_page_has_no_machine_list: Phone & web access describes This Mac only; Machines is the one list', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await mockMachines(app, [row('macbook', 'up', { access: 'auto' }), row('studio', 'down')]);
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'browser');
  const settings = app.locator('.settings');
  await expect(settings.locator('.phd h1')).toHaveText('Phone & web access');
  await expect(settings.locator('> nav button[data-page="browser"]')).toHaveText(/Phone & web access/);
  await expect(settings.getByRole('switch', { name: 'Allow phone & web access', exact: true })).toBeVisible();
  // No Paired machines card, no machine row, no machine alias anywhere on the page.
  await expect(settings.locator('#sec-paired-machines')).toHaveCount(0);
  await expect(settings.locator('[data-paired]')).toHaveCount(0);
  await expect(settings).not.toContainText('Paired machines');
  await expect(settings).not.toContainText('macbook');
  await expect(settings).not.toContainText('studio');
  // The machine list is the Machines page, and a search for `machines` lands there.
  await expect(settings.locator('> nav button[data-page="machines"]')).toHaveText(/^Machines$/);
  await app.getByRole('searchbox', { name: 'Search settings' }).fill('machines');
  await app.getByRole('list', { name: 'Matching settings' }).getByRole('button', { name: /Machines$/ }).first().click();
  await expect(settings.locator('.phd h1')).toHaveText('Machines');
  await expect(settings.locator('> nav button[data-page="machines"]')).toHaveAttribute('aria-current', 'page');
});

test('what_comes_to_you_lives_on_notifications: the 7 digest rows left Team for Notifications, search included', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'alerts');
  const settings = app.locator('.settings');
  await expect(settings.locator('section.dg-set #h-digest')).toHaveText('Reporting (Card vs Digest)');
  for (const k of ['merged', 'reviews', 'suggestions']) await expect(settings.locator(`input[data-setting="digest.${k}"]`).first(), k).toHaveCount(1);
  for (const k of ['schedules', 'notes', 'stalls']) await expect(settings.locator(`input[data-setting="digest.${k}"]`), k).toHaveCount(0);
  await expect(settings.locator('[data-setting="digest.shows"]').first()).toBeVisible();
  await goPage(app, 'team');
  await expect(settings.locator('section.dg-set')).toHaveCount(0);
  await expect(settings.locator('[data-setting^="digest."]')).toHaveCount(0);
  // The searchable fields and the search itself follow: every digest.* field is registered on alerts, none on team.
  const digest = BUILTIN_FIELDS.filter((f) => f.key.startsWith('digest.'));
  expect(digest.map((f) => f.key).sort()).toEqual(['digest.merged', 'digest.reviews', 'digest.shows', 'digest.suggestions']);
  expect(digest.every((f) => f.page === 'alerts')).toBe(true);
  await app.getByRole('searchbox', { name: 'Search settings' }).fill('What comes to you');
  await expect(app.getByRole('list', { name: 'Matching settings' }).getByRole('button').first()).toContainText('Notifications');
});

test('claude_studio_themes_are_the_defaults: they carry Nunchiro names, apply on their own and are found by search', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.emulateMedia({ colorScheme: 'dark' }); // the dark slot is the one a pick writes
  await harness(app, [], () => {
    throw new Error('no online theme file in this spec');
  });
  await openWindow(app);
  const before = JSON.parse((await stored(app)) ?? '{}') as { themeLight?: { id: string }; themeDark?: { id: string } };
  expect(before.themeLight?.id).toBe('catalog:Stone Light');
  expect(before.themeDark?.id).toBe('catalog:Warm Charcoal');
  await openTheme(app, false);
  // On the short list; the cards carry Nunchiro names, never the codename.
  await expect(card(app, 'Warm Charcoal')).toBeVisible();
  await expect(card(app, 'Stone Light')).toBeVisible();
  await expect(app.locator('.settings')).not.toContainText('Claude Studio');
  await search(app, 'charcoal');
  await expect(cards(app)).toHaveCount(1);
  expect(await token(app, '--text')).not.toBe('');
});
