// Settings shell invariants (T-1, T-2, T-3, T-15):
// - T-1: grouped 1-click rail fits 1440x900 with zero overflow and zero label clipping in en and ko.
// - T-2: every page is one click in the rail, with zero fold elements (.pfold, .sfoldhd, kbd.skey).
// - T-3: no left-axis jump between standard (760px) and wide (920px) pages (left=464, right=1224 / 1384).
// - T-15: no .ovl-head on Settings, Close Settings button & Esc, breadcrumb, key chip inside search box,
//         Board/Bots overlays keep .ovl-head, and ActionsSlot / SummarySlot survive and clear across pages (S-19).
import type { Page } from '@playwright/test';
import { NAV, RAIL_MAX } from '../src/features/builtin';
import { navGroups } from '../src/features/registry';
import { KEY, STORE_VERSION } from '../src/settings';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { openSettings } from './settings-modal';
import { SETTING_EVENT } from '../src/settings/agents/open';
import { allPageIds, goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

test('T-1 unit: NAV has zero history, unique pages <= RAIL_MAX, and navGroups stays within RAIL_MAX', () => {
  const flat = Object.values(NAV).flat();
  expect(flat).not.toContain('history');
  const unique = [...new Set(flat)];
  expect(unique.length).toBeLessThanOrEqual(RAIL_MAX);
  expect(unique.length).toBe(21);

  const incomplete = navGroups(unique, false);
  const complete = navGroups(unique, true);
  expect(incomplete.flatMap((g) => g.pages).length).toBeLessThanOrEqual(RAIL_MAX);
  expect(complete.flatMap((g) => g.pages).length).toBeLessThanOrEqual(RAIL_MAX);
  expect(incomplete.find((g) => g.group === 'general')?.pages).toContain('onboarding');
  expect(incomplete.find((g) => g.group === 'system')?.pages).not.toContain('onboarding');
  expect(complete.find((g) => g.group === 'general')?.pages).not.toContain('onboarding');
  expect(complete.find((g) => g.group === 'system')?.pages).toContain('onboarding');
});

async function fakeTauri(app: Page) {
  await app.addInitScript(() => {
    const w = window as unknown as { __TAURI_INTERNALS__: unknown };
    w.__TAURI_INTERNALS__ = {
      invoke: (cmd: string) =>
        cmd === 'permission_status' ? Promise.resolve({ full_disk: true, volumes: 'granted' }) : Promise.resolve(null),
      transformCallback: () => 0,
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
    };
  });
}

async function seedOnboardingComplete(app: Page) {
  await app.addInitScript(
    ([key, version]) => {
      if (!sessionStorage.getItem('seeded')) {
        localStorage.setItem(
          key,
          JSON.stringify({
            version,
            features: {
              'onboarding.marks': ['appearance', 'permissions', 'keys', 'skills', 'project_skipped', 'assistant_skipped', 'session'],
              'onboarding.complete': true,
            },
          }),
        );
        sessionStorage.setItem('seeded', '1');
      }
    },
    [KEY, STORE_VERSION] as const,
  );
}

const SETUPS = [
  { name: 'onboarding incomplete, browser (20 rows)', complete: false, tauri: false, expectedRows: 20 },
  { name: 'onboarding complete, browser (20 rows)', complete: true, tauri: false, expectedRows: 20 },
  { name: 'onboarding incomplete, macOS app (21 rows)', complete: false, tauri: true, expectedRows: 21 },
  { name: 'onboarding complete, macOS app (21 rows)', complete: true, tauri: true, expectedRows: 21 },
] as const;

for (const setup of SETUPS) {
  test(`T-1 rail fits with zero overflow and zero clipped labels (${setup.name}, en & ko)`, async ({ app, core }) => {
    if (setup.complete) {
      core.shell(core.project('demo'), 'alpha');
      await seedOnboardingComplete(app);
    }
    if (setup.tauri) await fakeTauri(app);
    await app.setViewportSize({ width: 1440, height: 900 });
    await openWindow(app);
    await openSettings(app);

    const measureRail = () =>
      app.evaluate(() => {
        const g = document.querySelector<HTMLElement>(".settings[role='region'] nav .sgroups")!;
        const rows = [...g.querySelectorAll<HTMLElement>('button[data-page]')];
        const box = g.getBoundingClientRect();
        return {
          scroll: g.scrollHeight,
          client: g.clientHeight,
          lastBottom: rows.at(-1)!.getBoundingClientRect().bottom,
          boxBottom: box.bottom,
          heights: rows.map((r) => Math.round(r.getBoundingClientRect().height)),
          n: rows.length,
          hasHistory: rows.some((r) => r.dataset.page === 'history'),
          hasPermissions: rows.some((r) => r.dataset.page === 'permissions'),
          clipped: rows
            .filter((r) => {
              const l = r.querySelector<HTMLElement>('.lab')!;
              return l.scrollWidth > l.clientWidth;
            })
            .map((r) => r.dataset.page),
        };
      });

    for (const lang of ['en', 'ko'] as const) {
      if (lang === 'ko') {
        await app.locator('[data-setting="language"]').selectOption('ko');
        await expect(app.locator('.settings .phd h1')).toHaveText('일반');
      }
      const m = await measureRail();
      expect(m.hasHistory, `no history row in ${lang}`).toBe(false);
      expect(m.hasPermissions, `permissions row in ${lang}`).toBe(setup.tauri);
      expect(m.n, `row count in ${lang}`).toBe(setup.expectedRows);
      expect(m.n, `rail max in ${lang}`).toBeLessThanOrEqual(RAIL_MAX);
      expect(m.scroll, `rail overflow in ${lang}`).toBeLessThanOrEqual(m.client);
      expect(m.lastBottom, `last row fits in ${lang}`).toBeLessThanOrEqual(m.boxBottom + 0.5);
      expect(new Set(m.heights)).toEqual(new Set([28]));
      expect(m.clipped, `clipped rail labels in ${lang}`).toEqual([]);
    }
  });
}

// Phone & web access has no Desktop page: an old saved page or link must land on Machines, and `inapp-browser` stays.
test('phone_and_web_access_is_gone: 21 rows, Browser still opens, a stale `browser` target lands on Machines', async ({ app }) => {
  const errors: string[] = [];
  app.on('pageerror', (e) => errors.push(e.message));
  await fakeTauri(app); // the macOS app has the most rows
  await app.addInitScript(([key, version]) => {
    if (sessionStorage.getItem('seeded')) return;
    localStorage.setItem(key, JSON.stringify({ version, settingsPage: 'browser' }));
    sessionStorage.setItem('seeded', '1');
  }, [KEY, STORE_VERSION] as const);
  await app.setViewportSize({ width: 1440, height: 900 });
  await openWindow(app);
  await openSettings(app);
  const settings = app.locator('.settings');
  const nav = (id: string) => settings.locator(`> nav button[data-page="${id}"]`);
  await expect(nav('machines')).toHaveAttribute('aria-current', 'page');
  await expect(settings.locator('.phd h1')).toHaveText('Machines');

  const ids = await allPageIds(app);
  expect(ids).not.toContain('browser');
  expect(ids).toHaveLength(21);
  expect(ids.length).toBeLessThanOrEqual(RAIL_MAX);
  await expect(app.getByRole('group', { name: 'Connections' }).locator('button[data-page]')).toHaveCount(1);

  await nav('inapp-browser').click();
  await expect(settings.locator('.phd h1')).toHaveText('Browser');
  await expect(app.getByRole('region', { name: 'Browser defaults' })).toBeVisible();

  // A deep link sent while Settings is open.
  await app.evaluate((name) => window.dispatchEvent(new CustomEvent(name, { detail: { page: 'browser', key: 'browserAccess' } })), SETTING_EVENT);
  await expect(nav('machines')).toHaveAttribute('aria-current', 'page');
  await expect(settings.locator('.phd h1')).toHaveText('Machines');

  // Search offers nothing for the removed page. (`phone` alone still finds "microphone".)
  for (const q of ['web access', 'pairing']) {
    await app.getByRole('searchbox', { name: 'Search settings' }).fill(q);
    await expect(app.getByRole('list', { name: 'Matching settings' }), q).toHaveCount(0);
  }
  expect(errors).toEqual([]);
});

test('T-2 one click per page and zero fold elements', async ({ app }) => {
  await app.setViewportSize({ width: 1440, height: 900 });
  await openWindow(app);
  await openSettings(app);
  const pages = await allPageIds(app);
  expect(pages.length).toBeGreaterThanOrEqual(20);
  await expect(app.locator('.pfold, .sfoldhd, kbd.skey')).toHaveCount(0);
  for (const id of pages) {
    const btn = app.locator(`.settings > nav button[data-page="${id}"]`);
    const label = (await btn.locator('.lab').innerText()).trim();
    await btn.click();
    await expect(btn).toHaveAttribute('aria-current', 'page');
    await expect(app.locator('.settings .phd h1')).toHaveText(label);
    await expect(app.locator('.pfold, .sfoldhd, kbd.skey')).toHaveCount(0);
  }
});

test('T-3 no left-axis jump across standard and wide pages at 1440x900', async ({ app }) => {
  await app.setViewportSize({ width: 1440, height: 900 });
  await openWindow(app);
  await openSettings(app);
  const measure = async (id: string) => {
    await goPage(app, id);
    return app.evaluate(() => {
      const h1 = document.querySelector<HTMLElement>('.settings .phd h1')!;
      const phd = document.querySelector<HTMLElement>('.settings .phd')!;
      return { left: h1.getBoundingClientRect().left, right: phd.getBoundingClientRect().right };
    });
  };
  for (const id of ['general', 'keys'] as const) {
    const box = await measure(id);
    expect(Math.abs(box.left - 464), `${id} left=${box.left}`).toBeLessThanOrEqual(0.5);
    expect(Math.abs(box.right - 1224), `${id} right=${box.right}`).toBeLessThanOrEqual(0.5);
  }
  for (const id of ['usage', 'providers'] as const) {
    const box = await measure(id);
    expect(Math.abs(box.left - 464), `${id} left=${box.left}`).toBeLessThanOrEqual(0.5);
    expect(Math.abs(box.right - 1384), `${id} right=${box.right}`).toBeLessThanOrEqual(0.5);
  }
});

test('T-15 shell details and S-19 top-bar actions and summary slot survival', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await openWindow(app);
  await openSettings(app);

  // Settings dialog omits .ovl-head and provides a 48px top bar with Close Settings button.
  await expect(app.locator('.ovl-head')).toHaveCount(0);
  const close = app.getByRole('button', { name: 'Close Settings', exact: true });
  await expect(close).toBeVisible();
  const topbarHeight = await app.locator('.settings .stopbar').evaluate((e) => e.getBoundingClientRect().height);
  expect(topbarHeight).toBe(48);

  // Key chip sits inside the search field's bounding box.
  const searchFit = await app.evaluate(() => {
    const inp = document.querySelector<HTMLElement>('.settings > nav .snavsearch input.search')!.getBoundingClientRect();
    const kbd = document.querySelector<HTMLElement>('.settings > nav .snavsearch .kbd')!.getBoundingClientRect();
    return {
      leftOk: kbd.left >= inp.left,
      rightOk: kbd.right <= inp.right,
      topOk: kbd.top >= inp.top,
      bottomOk: kbd.bottom <= inp.bottom,
    };
  });
  expect(searchFit).toEqual({ leftOk: true, rightOk: true, topOk: true, bottomOk: true });

  // Breadcrumb reads "Agents / Providers"; per §4.10 Providers keeps .stopbar .acts empty (Check again sits in #h-agents), while Machines and Keyboard keep top-bar actions (S-19).
  await goPage(app, 'providers');
  await expect(app.locator('.settings .sbread')).toHaveText('Agents/Providers');
  await expect(app.locator('.settings .stopbar .acts > *')).toHaveCount(0);
  await expect(app.locator('#h-agents').getByRole('button', { name: 'Check again' })).toBeVisible();
  await expect(app.locator('.settings .phd .ssum')).not.toHaveText('');

  await goPage(app, 'machines');
  await expect(app.locator('.settings .sbread')).toHaveText('Connections/Machines');
  await expect(app.locator('.settings .stopbar .acts')).toContainText(/Add|Pair|Share this Mac/i);
  await expect(app.locator('.settings .phd .ssum')).toContainText(/Machines/i);

  await goPage(app, 'keys');
  await expect(app.locator('.settings .sbread')).toHaveText('Interface/Keyboard');
  await expect(app.locator('.settings .stopbar .acts button').first()).toBeVisible();
  await expect(app.locator('.settings .phd .ssum')).toContainText(/Shortcuts/i);

  // Switching to Usage clears .stopbar .acts (Usage has no PageActions) and updates .phd .ssum cleanly.
  await goPage(app, 'usage');
  await expect(app.locator('.settings .sbread')).toHaveText('Agents/Usage');
  await expect(app.locator('.settings .stopbar .acts > *')).toHaveCount(0);
  await expect(app.locator('.settings .phd .ssum')).toContainText(/Range/i);

  // Switching to General also keeps .stopbar .acts empty.
  await goPage(app, 'general');
  await expect(app.locator('.settings .stopbar .acts > *')).toHaveCount(0);

  // Esc closes Settings; Board overlay still has .ovl-head.
  await app.keyboard.press('Escape');
  await expect(app.locator('.settings')).toHaveCount(0);
  await app.locator('#icon-board').click();
  await expect(app.locator('.ovl-head')).toBeVisible();
});
