// Settings > Model routing > Advanced: the task size of every Builder and Reviewer ("Task size for workers", default Lead
// picks) and its limit ("Never harder than", default No limit). The options are sizes, not models. The two rows were in
// the Bots view; the stored feature team.workers is the same, and no second copy stays there.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { ownerOk } from './acp-fakes';
import { type Core, expect, openWindow, test } from './fixtures';
import { setLevels } from './levels-seed';
import { closeModal, openLevels, openRouting } from './settings-modal';

const stored = (core: Core) => fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8');
const features = (core: Core) => (JSON.parse(stored(core)).features ?? {}) as Record<string, unknown>;
const rows = (page: Page) => ({
  on: page.getByRole('combobox', { name: 'Task size for workers' }),
  max: page.getByRole('combobox', { name: 'Never harder than' }),
});

test('workers1055_rows: the two rows offer sizes and no model names, default to Lead picks and No limit, and keep a choice after a reload', async ({ app, core }) => {
  setLevels(core, { claude: { standard: { model: 'opus' } } });
  await openWindow(app, {}, core);
  const { on, max } = rows(app);
  let advanced = await openRouting(app);
  await expect(on).toHaveValue('');
  await expect(on.locator('option')).toHaveText(['Lead picks', 'Light', 'Standard', 'Deep']);
  await expect(max.locator('option')).toHaveText(['No limit', 'Light', 'Standard', 'Deep']);
  await expect(advanced).not.toContainText(/Haiku|Sonnet|Opus|GPT/);
  await on.selectOption('deep');
  await expect.poll(() => features(core)['team.workers']).toEqual({ level: 'deep' });
  await max.selectOption('standard');
  await expect.poll(() => features(core)['team.workers']).toEqual({ level: 'deep', level_max: 'standard' });

  await openWindow(app, {}, core);
  advanced = await openRouting(app);
  await expect(on).toHaveValue('deep');
  await expect(max).toHaveValue('standard');
  // Back to the defaults: nothing is stored.
  await on.selectOption('');
  await max.selectOption('');
  await expect.poll(() => features(core)['team.workers']).toBeUndefined();
});

test('workers_moved_writes_nothing: a rule stored before the move is shown in Advanced as it is, the page saves nothing by itself, and Bots has no second copy', async ({ app, core }) => {
  ownerOk(core, { op: 'quit_settings', patch: { features: { 'team.workers': { level_max: 'standard' }, 'team.style': 'save', 'team.pace_learn': false } } });
  const before = stored(core);
  await openWindow(app, {}, core);
  const advanced = await openRouting(app);
  const { on, max } = rows(app);
  await expect(max).toHaveValue('standard');
  await expect(on).toHaveValue('');
  await expect(advanced.getByRole('switch', { name: 'Learn my weekly use' })).not.toBeChecked();
  await expect(app.getByRole('radiogroup', { name: 'Auto style' }).getByRole('radio', { name: 'Save' })).toBeChecked();
  const fold = await openLevels(app);
  await expect(fold.getByRole('region', { name: 'Levels', exact: true })).toBeVisible();
  await expect(fold.getByRole('combobox', { name: /Task size for workers|Never harder than/ })).toHaveCount(0);
  await expect(fold.locator('[data-row^="workers-"]')).toHaveCount(0);
  await closeModal(app);
  expect(stored(core)).toBe(before);
});
