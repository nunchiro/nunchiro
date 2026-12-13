// SET-IA-01 (OD-13): Settings IA and the locked nouns. `Machines` is the one machine list, page `browser` (Phone & web access)
// is the phone door of This Mac only, `What comes to you` lives on Notifications, and the two Claude Studio catalogue themes
// are opt-in while the Mac default stays as it was (OD-8: it changes in UI-TP2). RAIL_MAX stays 22 (settings-rail-fit.spec.ts).
import { expect, openWindow, test } from './fixtures';
import { mockMachines, row } from './machines-mock';
import { goPage } from './settings-nav';
import { card, cards, harness, openTheme, search, stored, token } from './theme-harness';
import { BUILTIN_FIELDS } from '../src/features/builtin';
import { DARK_PICK, LIGHT_PICK } from '../src/themes/nunchiro';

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

test('claude_studio_themes_opt_in_not_default: two catalogue themes exist, none is applied by default', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.emulateMedia({ colorScheme: 'dark' }); // the dark slot is the one a pick writes
  await harness(app, [], () => {
    throw new Error('no online theme file in this spec');
  });
  await openWindow(app);
  // The Mac default is untouched: Nunchiro Light / Dark in the slots, no theme override on the window.
  const before = JSON.parse((await stored(app)) ?? '{}') as { themeLight?: { id: string }; themeDark?: { id: string } };
  expect(before.themeLight?.id ?? LIGHT_PICK.id).toBe('nunchiro:light');
  expect(before.themeDark?.id ?? DARK_PICK.id).toBe('nunchiro:dark');
  await openTheme(app, false);
  // Opt-in: off the short list, found by Show all and by search; the cards carry Nunchiro names, never the codename.
  await expect(card(app, 'Warm Charcoal')).toHaveCount(0);
  await expect(card(app, 'Stone Light')).toHaveCount(0);
  await app.getByRole('button', { name: 'Show all', exact: true }).click();
  await expect(card(app, 'Warm Charcoal')).toBeVisible();
  await expect(card(app, 'Stone Light')).toBeVisible();
  await expect(app.locator('.settings')).not.toContainText('Claude Studio');
  await search(app, 'charcoal');
  await expect(cards(app)).toHaveCount(1);
  // Choosing one applies it through the same role table as any theme; choosing it never happened on its own.
  expect(await token(app, '--text')).not.toBe('');
  await search(app, '');
  await card(app, 'Warm Charcoal').click();
  await expect.poll(async () => JSON.parse((await stored(app)) ?? '{}').themeDark?.id).toBe('catalog:Warm Charcoal');
});
