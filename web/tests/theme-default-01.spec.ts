// Warm Charcoal (dark) and Stone Light (light) are the default themes, and Settings > Appearance shows both at once, beside
// the two Nunchiro themes (owner 2026-12-13). A theme somebody already has saved is never replaced by the new default.
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { card, cards, colors, harness, openTheme, stored, token } from './theme-harness';
import { DEFAULTS, parse } from '../src/settings';
import { contrast } from '../src/themes/derive';
import { DARK_PICK, LIGHT_PICK } from '../src/themes/nunchiro';

const CHARCOAL = '#1e1c1b';
const STONE = '#fafbf9';
const names = (app: Page) => cards(app).locator('.tname').allInnerTexts();
const saved = async (app: Page) => JSON.parse((await stored(app)) ?? '{}') as Record<string, { id?: string } | undefined>;
const noOnline = (app: Page) =>
  harness(app, [], () => {
    throw new Error('no online theme file in this spec');
  });
const seed = (app: Page, settings: Record<string, unknown>) =>
  app.addInitScript((s) => {
    if (!localStorage.getItem('nunchiro.settings.v1')) localStorage.setItem('nunchiro.settings.v1', JSON.stringify(s));
  }, settings);
const reload = async (app: Page) => {
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
};

for (const [scheme, id, background] of [
  ['dark', 'catalog:Warm Charcoal', CHARCOAL],
  ['light', 'catalog:Stone Light', STONE],
] as const)
  test(`fresh_window_defaults_${scheme}: ${id} paints the window from its first drawn frame`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'alpha');
    await app.emulateMedia({ colorScheme: scheme });
    // The window's background as it stood when React first put something on the page: a later swap would show as a flash.
    await app.addInitScript(() => {
      const watch = new MutationObserver(() => {
        if (!document.getElementById('root')?.firstElementChild) return;
        watch.disconnect();
        (window as { __firstBg?: string }).__firstBg = getComputedStyle(document.documentElement).getPropertyValue('--bg').trim();
      });
      watch.observe(document, { childList: true, subtree: true });
    });
    await openWindow(app);
    expect(await app.evaluate(() => (window as { __firstBg?: string }).__firstBg)).toBe(background);
    expect(await token(app, '--bg')).toBe(background);
    await expect(app.locator('html')).toHaveAttribute('data-theme', scheme);
    for (const surface of ['--panel', '--page', '--raised']) expect(contrast(await token(app, '--text'), await token(app, surface)), surface).toBeGreaterThanOrEqual(4.5);
    expect((await saved(app))[scheme === 'dark' ? 'themeDark' : 'themeLight']?.id).toBe(id);
  });

test('appearance_features_the_defaults: Stone Light and Warm Charcoal show with the Nunchiro pair, no Show all, no search', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await noOnline(app);
  await openWindow(app);
  await openTheme(app, false);
  await expect(app.getByRole('searchbox', { name: 'Search themes' })).toHaveValue('');
  await expect(app.getByRole('button', { name: 'Show all', exact: true })).toHaveAttribute('aria-expanded', 'false');
  await expect.poll(() => names(app)).toEqual(['Stone Light', 'Nunchiro Light', 'Warm Charcoal', 'Nunchiro Dark']);
  for (const slot of ['When light', 'When dark']) {
    const options = app.getByRole('combobox', { name: slot }).locator('option');
    await expect(options.nth(3)).toHaveText('Nunchiro Dark');
    expect((await options.allInnerTexts()).slice(0, 4), slot).toEqual(['Stone Light', 'Warm Charcoal', 'Nunchiro Light', 'Nunchiro Dark']);
  }
  await expect(app.getByRole('combobox', { name: 'When light' })).toHaveValue('catalog:Stone Light');
  await expect(app.getByRole('combobox', { name: 'When dark' })).toHaveValue('catalog:Warm Charcoal');
});

test('nunchiro_pair_stays_one_click_away: picked Nunchiro Dark and Light survive a reload; Reset returns to the default', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.emulateMedia({ colorScheme: 'dark' });
  await noOnline(app);
  await openWindow(app);
  await openTheme(app, false);
  await card(app, 'Nunchiro Dark').locator('.tpick').click();
  await app.getByRole('combobox', { name: 'When light' }).selectOption('nunchiro:light');
  await expect.poll(async () => [(await saved(app)).themeDark?.id, (await saved(app)).themeLight?.id]).toEqual(['nunchiro:dark', 'nunchiro:light']);
  await reload(app);
  expect([(await saved(app)).themeDark?.id, (await saved(app)).themeLight?.id]).toEqual(['nunchiro:dark', 'nunchiro:light']);
  expect(await token(app, '--bg')).toBe('#16181c'); // Nunchiro Dark's panel (book-tokens.css --graphite-900)
  await app.emulateMedia({ colorScheme: 'light' });
  await expect.poll(() => token(app, '--bg')).toBe('#fafaf9'); // Nunchiro Light paints book-tokens.css (--stone-25)
  await app.emulateMedia({ colorScheme: 'dark' });
  await openTheme(app, false);
  await app.getByRole('button', { name: 'Reset When dark to default' }).click();
  await expect.poll(async () => (await saved(app)).themeDark?.id).toBe('catalog:Warm Charcoal');
  await expect.poll(() => token(app, '--bg')).toBe(CHARCOAL);
});

test('saved_third_party_theme_is_kept: a reload keeps it, and only the slot nobody saved takes the new default', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const mine = { id: 'imported:Fake Dusk', name: 'Fake Dusk', colors: colors('#2a1b3d', '#e8e3f0') };
  await app.emulateMedia({ colorScheme: 'dark' });
  await seed(app, { themeDark: mine, themesImported: [mine] });
  await openWindow(app);
  expect(await token(app, '--bg')).toBe('#2a1b3d');
  await reload(app);
  expect(await token(app, '--bg')).toBe('#2a1b3d');
  expect((await saved(app)).themeDark).toEqual(mine);
  await app.emulateMedia({ colorScheme: 'light' });
  await expect.poll(() => token(app, '--bg')).toBe(STONE);
});

test('saved_nunchiro_picks_are_not_migrated: a stored pick, in today’s shape or the old `theme` field, stays Nunchiro', () => {
  expect([DEFAULTS.themeDark.id, DEFAULTS.themeLight.id, DEFAULTS.themeFixed.id]).toEqual(['catalog:Warm Charcoal', 'catalog:Stone Light', 'catalog:Stone Light']);
  const kept = parse(JSON.stringify({ version: 4, themeDark: DARK_PICK, themeLight: LIGHT_PICK, themeFixed: DARK_PICK })).settings;
  expect([kept.themeDark.id, kept.themeLight.id, kept.themeFixed.id]).toEqual(['nunchiro:dark', 'nunchiro:light', 'nunchiro:dark']);
  // Before V1A-34 `light` and `dark` were a choice of the Nunchiro theme; `system` chose neither.
  expect(parse(JSON.stringify({ theme: 'light' })).settings.themeFixed.id).toBe('nunchiro:light');
  expect(parse(JSON.stringify({ theme: 'dark' })).settings.themeFixed.id).toBe('nunchiro:dark');
  expect(parse(JSON.stringify({ theme: 'system' })).settings.themeDark.id).toBe('catalog:Warm Charcoal');
});
