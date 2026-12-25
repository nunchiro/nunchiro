// T-7 (D1): Terminal history moved into Terminal as its History section (#h-history).
// Covers: (a) stored settingsPage:'history' redirect + scroll to #h-history + local-only lede,
// (b) search for "history" and "터미널 기록" in en and ko, (c) command palette id migration,
// (d) stored binding migration on settings.history.history, (e) maskHistory hidden when history is off.
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { KEY, MOVED_BINDINGS, parse, STORE_VERSION } from '../src/settings';
import { openSettings } from './settings-modal';

test.beforeEach(({ core }) => stripOnTop(core));

test('T-7(a,d) unit: parse redirects settingsPage:history with #h-history anchor and migrates moved bindings cleanly', () => {
  const pageRes = parse(JSON.stringify({ settingsPage: 'history', version: STORE_VERSION }));
  expect(pageRes.clean).toBe(true);
  expect(pageRes.settings.settingsPage).toBe('terminal');
  expect(pageRes.movedAnchor).toEqual({ page: 'terminal', selector: '#h-history' });

  const bindRes = parse(
    JSON.stringify({
      version: STORE_VERSION,
      bindings: {
        'settings.history.history': ['Alt+Shift+KeyH'],
        'settings.history.maskHistory': ['Alt+Shift+KeyM'],
        'settings.team.place': ['Alt+Shift+KeyR'], // the rules of a project moved to its page
        'files.show': ['Alt+KeyF'],
      },
    }),
  );
  expect(bindRes.clean).toBe(true);
  expect(bindRes.settings.bindings).toEqual({
    'settings.terminal.history': ['Alt+Shift+KeyH'],
    'settings.terminal.maskHistory': ['Alt+Shift+KeyM'],
    'settings.projects.place': ['Alt+Shift+KeyR'],
    'files.show': ['Alt+KeyF'],
  });
  expect(Object.keys(MOVED_BINDINGS)).toEqual(['settings.history.history', 'settings.history.maskHistory', 'settings.team.place']);

  // An explicit binding already saved under the new id takes precedence over the legacy id.
  const bothRes = parse(
    JSON.stringify({
      version: STORE_VERSION,
      bindings: {
        'settings.history.history': ['Alt+Shift+KeyH'],
        'settings.terminal.history': ['Alt+Shift+KeyT'],
      },
    }),
  );
  expect(bothRes.clean).toBe(true);
  expect(bothRes.settings.bindings).toEqual({ 'settings.terminal.history': ['Alt+Shift+KeyT'] });

  // A broken bindings map falling back to lastGood also migrates legacy ids.
  const fallbackRes = parse(
    JSON.stringify({ version: STORE_VERSION, bindings: 'broken' }),
    JSON.stringify({ 'settings.history.history': ['Alt+Shift+KeyH'] }),
  );
  expect(fallbackRes.settings.bindings).toEqual({ 'settings.terminal.history': ['Alt+Shift+KeyH'] });
});

test('T-7(a): stored settingsPage "history" opens Terminal scrolled to #h-history with local-only lede', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1280, height: 720 });
  await app.addInitScript(
    ([key, version]) => {
      if (!sessionStorage.getItem('seeded')) {
        localStorage.setItem(key, JSON.stringify({ settingsPage: 'history', version }));
        sessionStorage.setItem('seeded', '1');
      }
    },
    [KEY, STORE_VERSION] as const,
  );
  await openWindow(app);
  await openSettings(app);

  await expect(app.locator('.settings > nav button[data-page="history"]')).toHaveCount(0);
  await expect(app.locator('.settings > nav button[data-page="terminal"]')).toHaveAttribute('aria-current', 'page');
  await expect(app.locator('.settings .phd h1')).toHaveText('Terminal');
  const heading = app.locator('.settings .sbody #h-history');
  const sec = app.getByRole('region', { name: 'History', exact: true });
  await expect(heading).toBeVisible();
  await expect(heading).toBeInViewport();
  await expect(sec.locator('.scard-help')).toHaveText('Saved on this Mac only.');
  await expect(sec.locator('[data-setting="history"]')).toBeVisible();
});

test('T-7(b): searching "history" and "터미널 기록" in en and ko lists both history controls under Terminal', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);

  const search = app.getByRole('searchbox', { name: 'Search settings' });
  const results = app.getByRole('list', { name: 'Matching settings' }).getByRole('button');

  for (const q of ['history', '터미널 기록']) {
    await search.fill(q);
    await expect(results.filter({ hasText: 'Keep terminal history for restarts · Terminal' }), `en:${q}:history`).toBeVisible();
    await expect(results.filter({ hasText: 'Hide known secrets when saving · Terminal' }), `en:${q}:mask`).toBeVisible();
  }
  await results.filter({ hasText: 'Keep terminal history for restarts · Terminal' }).click();
  await expect(app.locator('.settings .phd h1')).toHaveText('Terminal');
  await expect(app.locator('[data-setting="history"]')).toBeFocused();

  // Switch to Korean and verify both queries again.
  await app.locator('.settings > nav button[data-page="general"]').click();
  await app.locator('[data-setting="language"]').selectOption('ko');
  await expect(app.locator('.settings .phd h1')).toHaveText('일반');
  const koSearch = app.locator('.settings > nav input[type="search"]');
  const koResults = app.locator('.settings .smatches').getByRole('button');
  for (const q of ['history', '터미널 기록']) {
    await koSearch.fill(q);
    await expect(koResults.filter({ hasText: '다시 시작해도 터미널 기록 유지 · 터미널' }), `ko:${q}:history`).toBeVisible();
    await expect(koResults.filter({ hasText: '저장할 때 알려진 비밀 값 가리기 · 터미널' }), `ko:${q}:mask`).toBeVisible();
  }
  await koResults.filter({ hasText: '저장할 때 알려진 비밀 값 가리기 · 터미널' }).click();
  await expect(app.locator('.settings .phd h1')).toHaveText('터미널');
  await expect(app.locator('[data-setting="maskHistory"]')).toBeFocused();
});

test('T-7(c): command palette exposes settings.terminal.history and removes settings.history.history', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await app.keyboard.press('Meta+KeyK');
  const palette = app.getByRole('dialog', { name: 'Command palette' });
  await expect(palette.locator('[data-command="settings.history.history"]')).toHaveCount(0);
  await expect(palette.locator('[data-command="settings.history.maskHistory"]')).toHaveCount(0);
  await expect(palette.locator('[data-command="settings.terminal.history"]')).toHaveCount(1);
  await expect(palette.locator('[data-command="settings.terminal.maskHistory"]')).toHaveCount(1);
  await palette.locator('[data-command="settings.terminal.history"]').click();
  await expect(app.locator('.settings .phd h1')).toHaveText('Terminal');
  await expect(app.locator('[data-setting="history"]')).toBeFocused();
});

test('T-7(d): stored key binding on settings.history.history migrates cleanly and opens Terminal focused on history', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.addInitScript(
    ([key, version]) => {
      if (!sessionStorage.getItem('seeded')) {
        localStorage.setItem(
          key,
          JSON.stringify({
            version,
            bindings: { 'settings.history.history': ['Alt+Shift+KeyH'] },
          }),
        );
        sessionStorage.setItem('seeded', '1');
      }
    },
    [KEY, STORE_VERSION] as const,
  );
  await openWindow(app);

  // Migration stays clean (no .bak backup) and persists under the new command id.
  const store = await app.evaluate((key) => ({
    saved: JSON.parse(localStorage.getItem(key) ?? '{}'),
    bak: localStorage.getItem(`${key}.bak`),
  }), KEY);
  expect(store.bak).toBeNull();
  expect(store.saved.bindings).toMatchObject({ 'settings.terminal.history': ['Alt+Shift+KeyH'] });
  expect(store.saved.bindings['settings.history.history']).toBeUndefined();

  await app.keyboard.press('Alt+Shift+KeyH');
  await expect(app.locator('.settings .phd h1')).toHaveText('Terminal');
  await expect(app.locator('[data-setting="history"]')).toBeFocused();
});

test('T-7(e): turning off Keep terminal history hides Hide known secrets and turning it back on restores it', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await app.locator('.settings > nav button[data-page="terminal"]').click();

  const keep = app.locator('[data-setting="history"]');
  const mask = app.locator('[data-setting="maskHistory"]');
  await expect(keep).toBeChecked();
  await expect(mask).toBeVisible();

  await keep.uncheck();
  await expect(mask).toHaveCount(0);

  await keep.check();
  await expect(mask).toBeVisible();
});
