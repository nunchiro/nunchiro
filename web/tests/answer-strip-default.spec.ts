// The default chat column has no Needs you tray: the open session's ask is on its own card and Decisions lists them all.
// A layout that names the tray still draws it above the composer: a legacy `waiting` one migrates to `needs_you` without
// overwriting the file on load, and the CLI places and removes it.
import fs from 'node:fs';
import { expect, openWindow, test } from './fixtures';
import { defaultLayout } from '../src/layout/model';
import { layoutFile, readLayout, zones } from './d5b';

const OLD = `version = 1
locked = false

[root]
id = "centre"
split = "column"

[[root.children]]
id = "terminal"
widgets = ["terminal"]

[[root.children]]
id = "waiting"
widgets = ["waiting"]

[[root.children]]
id = "composer"
widgets = ["composer"]
`;

test('default_layout_has_no_needs_you_tray', async ({ app }) => {
  expect(JSON.stringify(defaultLayout().root)).toBe(JSON.stringify({ id: 'centre', split: 'column', children: [{ id: 'terminal', widgets: ['terminal'] }, { id: 'composer', widgets: ['composer'] }] }));
  await openWindow(app);
  // The default unpinned composer is hosted inside .sview (chat column), while the stored model keeps [terminal, composer].
  expect(await zones(app)).toEqual(['terminal']);
  await expect(app.locator('.sview .composer:not([data-pinned])')).toBeVisible();
  await expect(app.locator('#waiting-strip, [data-needs-you-tray]')).toHaveCount(0);
  await expect(app.getByRole('region', { name: 'Needs you' })).toHaveCount(0);
});

test('stored_layout_waiting_migrates_to_needs_you_without_dropping', async ({ app, core }) => {
  fs.writeFileSync(layoutFile(core), OLD);
  await openWindow(app);
  expect(await zones(app)).toEqual(['terminal']);
  await expect(app.locator('.sview .composer:not([data-pinned])')).toBeVisible();
  await expect(app.locator('.sview #waiting-strip[data-needs-you-tray]')).toHaveCount(1);
  // Legacy layout.toml is migrated in memory without rewriting the user's file on load.
  expect(readLayout(core)).toContain('widgets = ["waiting"]');
  // Explicit CLI placement persists canonical `needs_you` and survives reload.
  core.cli('layout', 'remove', 'needs_you');
  await expect(app.locator('#waiting-strip')).toHaveCount(0);
  core.cli('layout', 'add', 'needs_you');
  await expect(app.locator('.sview #waiting-strip')).toHaveCount(1);
  await expect.poll(() => readLayout(core)).toContain('widgets = ["needs_you"]');
  await app.reload();
  await expect(app.locator('.sview .composer:not([data-pinned])')).toBeVisible();
  await expect(app.locator('.sview #waiting-strip')).toHaveCount(1);
  expect(readLayout(core)).toContain('widgets = ["needs_you"]');
});

test('needs_you_tray_reachable_when_placed_explicitly', async ({ app, core }) => {
  core.agent(core.project('a'), 'x', 'alpha');
  await openWindow(app);
  await expect(app.locator('#waiting-strip')).toHaveCount(0);
  core.cli('layout', 'add', 'needs_you');
  await expect(app.locator('#waiting-strip')).toHaveCount(1);
  await expect(app.getByRole('region', { name: 'Needs you' })).toHaveCount(1);
});
