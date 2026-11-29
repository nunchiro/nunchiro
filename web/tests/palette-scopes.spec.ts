// With many sessions the palette's first view keeps room for commands: three recent sessions and one "Go to session… · N"
// row that opens the session scope. `>`, `@` and `#` scope the search to commands, sessions or settings; chips under the
// input insert them, and Backspace on an empty scoped query leaves the scope.
import fs from 'node:fs';
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';

/** A folder for pictures of the two views, for a look; no pictures without it. */
const SHOTS = process.env.PALETTE_SHOTS;
const shot = async (app: Page, name: string) => SHOTS && (fs.mkdirSync(SHOTS, { recursive: true }), await app.locator('.palette').screenshot({ path: `${SHOTS}/${name}.png` }));
const NAMES = ['alpha', 'bravo', 'charlie', 'delta', 'echo', 'foxtrot'];
const ids = (app: Page) => app.locator('#palette-list [data-command]').evaluateAll((els) => els.map((e) => e.getAttribute('data-command')!));
const sessionRows = (app: Page) => app.locator('#palette-list [data-command^="session.open."]');
const openPalette = async (app: Page) => {
  await app.getByRole('button', { name: 'Open command palette' }).click();
  const search = app.getByRole('combobox', { name: 'Command palette search' });
  await expect(app.locator('#palette-list [data-command]').first()).toBeVisible();
  return search;
};
const kinds = async (app: Page) => new Set((await ids(app)).map((id) => (id.startsWith('session.open.') ? 'sessions' : id.startsWith('settings.') ? 'settings' : 'commands')));

test('palette_empty_query_shows_three_sessions_and_more_row', async ({ app, core }) => {
  const p = core.project('demo');
  for (const n of NAMES) core.shell(p, n);
  await openWindow(app);
  const search = await openPalette(app);
  await expect(sessionRows(app)).toHaveCount(3);
  const more = app.locator('#palette-list [data-command="palette.sessions.more"]');
  await expect(more).toHaveText(/Go to session… · 6/);
  // Commands follow in the first view.
  await expect(app.locator('#palette-list [data-group="commands"]')).toBeInViewport();
  await shot(app, 'palette-empty');
  // The row opens the session scope with all six.
  await more.click();
  await expect(search).toHaveValue('@');
  await expect(search).toBeFocused();
  await expect(sessionRows(app)).toHaveCount(6);
  expect(await kinds(app)).toEqual(new Set(['sessions']));
  await shot(app, 'palette-session-scope');
});

test('palette_prefixes_scope_results_and_backspace_leaves', async ({ app, core }) => {
  const p = core.project('demo');
  for (const n of NAMES) core.shell(p, n);
  await openWindow(app);
  const search = await openPalette(app);
  await search.fill('>');
  await expect(sessionRows(app)).toHaveCount(0);
  expect(await kinds(app)).toEqual(new Set(['commands']));
  await search.fill('#');
  await expect(app.locator('#palette-list [data-command]').first()).toHaveAttribute('data-command', /^settings\./);
  expect(await kinds(app)).toEqual(new Set(['settings']));
  await search.fill('@ech');
  await expect(app.locator('#palette-list [data-command]')).toHaveCount(1);
  await expect(sessionRows(app)).toHaveCount(1);
  // Backspace on an empty scoped query leaves the scope: the full first view is back.
  await search.fill('@');
  await search.press('Backspace');
  await expect(search).toHaveValue('');
  await expect(app.locator('#palette-list [data-command="palette.sessions.more"]')).toBeVisible();
});

test('palette_chip_inserts_prefix_and_focuses_input', async ({ app, core }) => {
  const p = core.project('demo');
  for (const n of NAMES) core.shell(p, n);
  await openWindow(app);
  const search = await openPalette(app);
  for (const [chip, prefix, kind] of [['> commands', '>', 'commands'], ['@ sessions', '@', 'sessions'], ['# settings', '#', 'settings']] as const) {
    await app.locator('.palette').getByRole('button', { name: chip }).click();
    await expect(search).toHaveValue(prefix);
    await expect(search).toBeFocused();
    expect(await kinds(app)).toEqual(new Set([kind]));
  }
});

test('palette_plain_query_still_finds_a_session', async ({ app, core }) => {
  const p = core.project('demo');
  const s = NAMES.map((n) => core.shell(p, n).id);
  await openWindow(app);
  const search = await openPalette(app);
  await search.fill('foxtrot');
  await expect(app.locator(`#palette-list [data-command="session.open.${s[5]}"]`)).toBeVisible();
  await expect(app.locator('#palette-list [data-command="palette.sessions.more"]')).toHaveCount(0);
});
