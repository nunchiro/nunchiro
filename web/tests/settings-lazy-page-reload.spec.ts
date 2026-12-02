// Regression: lazy-loading SettingsView defers features/index.ts registration, so startup load() must still accept
// saved feature settingsPage IDs without resetting to "general" or creating/overwriting nunchiro.settings.v1.bak.
import { expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { BUILTIN_PAGES, FEATURE_PAGES } from '../src/features/builtin';
import { KEY, STORE_VERSION } from '../src/settings';
import { SECTIONS, sectionOf } from '../src/settings/shell/sections';

for (const savedPage of ['projects', 'extensions'] as const) {
  test(`saved_feature_page_survives_reload: ${savedPage} stays intact without touching .bak and opens on that page`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'alpha');
    await app.addInitScript(
      ([key, version, page]) => {
        if (!sessionStorage.getItem('seeded-lazy-page')) {
          localStorage.setItem(key, JSON.stringify({ version, settingsPage: page }));
          localStorage.removeItem(`${key}.bak`);
          sessionStorage.setItem('seeded-lazy-page', '1');
        }
      },
      [KEY, STORE_VERSION, savedPage] as const,
    );

    await openWindow(app);
    await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();

    const afterBoot = await app.evaluate((key) => ({
      stored: JSON.parse(localStorage.getItem(key) ?? '{}') as { settingsPage?: string },
      bak: localStorage.getItem(`${key}.bak`),
    }), KEY);
    expect(afterBoot.stored.settingsPage).toBe(savedPage);
    expect(afterBoot.bak).toBeNull();

    // Pre-seed a sentinel .bak and reload: a clean load of the saved feature page must never overwrite .bak.
    const sentinel = JSON.stringify({ sentinel: true });
    await app.evaluate(([key, val]) => localStorage.setItem(`${key}.bak`, val), [KEY, sentinel] as const);
    await app.reload();
    await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();

    const afterReload = await app.evaluate((key) => ({
      stored: JSON.parse(localStorage.getItem(key) ?? '{}') as { settingsPage?: string },
      bak: localStorage.getItem(`${key}.bak`),
    }), KEY);
    expect(afterReload.stored.settingsPage).toBe(savedPage);
    expect(afterReload.bak).toBe(sentinel);

    await openSettings(app);
    const rail = app.getByRole('navigation', { name: 'Settings pages' });
    await expect(rail.locator(`button[data-section="${sectionOf(savedPage)}"]`)).toHaveAttribute('aria-current', 'page');
    const fold = app.locator(`.settings button.sfoldhd[data-page="${savedPage}"]`);
    await expect(fold).toHaveAttribute('aria-current', 'page');
    await expect(fold).toHaveAttribute('aria-expanded', 'true');
    await expect(app.locator(`#spage-${savedPage} .sbody > *`).first()).toBeAttached();
  });
}

test('feature_pages_live_parity: every browser-registered feature page in Settings is listed in FEATURE_PAGES', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);

  const rail = app.getByRole('navigation', { name: 'Settings pages' });
  const seen = new Set<string>();
  for (const s of SECTIONS) {
    await rail.locator(`button[data-section="${s.id}"]`).click();
    const ids = await app.locator('.settings .sfoldhd').evaluateAll((els) => els.map((e) => e.getAttribute('data-page') ?? ''));
    for (const id of ids) if (id) seen.add(id);
  }
  const liveFeatures = [...seen].filter((id) => !BUILTIN_PAGES.includes(id)).sort();
  // `permissions` registers only inside the Tauri shell (`'__TAURI_INTERNALS__' in globalThis`).
  const expectedBrowserFeatures = FEATURE_PAGES.filter((id) => id !== 'permissions').sort();
  expect(liveFeatures).toEqual(expectedBrowserFeatures);
});
