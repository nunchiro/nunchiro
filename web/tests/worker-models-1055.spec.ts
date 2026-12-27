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

/** Opens Advanced and waits until its settings are read: an earlier edit is refused (settings-stale-save.spec.ts). The
 *  weekly switch asks last, and is disabled until its answer. */
async function openRead(app: Page) {
  const advanced = await openRouting(app);
  await expect(advanced.getByRole('switch', { name: 'Learn my weekly use' })).toBeEnabled();
  return advanced;
}

test('workers1055_rows: the two rows offer sizes and no model names, default to Lead picks and No limit, and keep a choice after a reload', async ({ app, core }) => {
  setLevels(core, { claude: { standard: { model: 'opus' } } });
  await openWindow(app, {}, core);
  const { on, max } = rows(app);
  let advanced = await openRead(app);
  await expect(on.locator('option:checked')).toHaveText('Lead picks');
  await expect(max.locator('option:checked')).toHaveText('No limit');
  await expect(on.locator('option')).toHaveText(['Lead picks', 'Light', 'Standard', 'Deep']);
  await expect(max.locator('option')).toHaveText(['No limit', 'Light', 'Standard', 'Deep']);
  await expect(advanced).not.toContainText(/Haiku|Sonnet|Opus|GPT/);
  await on.selectOption('deep');
  await expect.poll(() => features(core)['team.workers']).toEqual({ level: 'deep' });
  await max.selectOption('standard');
  await expect.poll(() => features(core)['team.workers']).toEqual({ level: 'deep', level_max: 'standard' });

  await openWindow(app, {}, core);
  advanced = await openRead(app);
  await expect(on).toHaveValue('deep');
  await expect(max).toHaveValue('standard');
  // Back to the defaults: nothing is stored.
  await on.selectOption('');
  await max.selectOption('');
  await expect.poll(() => features(core)['team.workers']).toBeUndefined();
});

test('workers_refresh_preview: the preview under the style is read again after each saved change and each reset of the two rows', async ({ app, core }) => {
  // The test agents have no plan, so the socket answers the preview from the rule that is stored at that moment.
  const model = () => {
    const rule = (features(core)['team.workers'] ?? {}) as { level?: string; level_max?: string };
    return rule.level === 'deep' ? 'Opus' : rule.level_max === 'light' ? 'Haiku' : 'Sonnet';
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op !== 'library' || f.request.action?.do !== 'simulate') return server.send(m);
      ws.send(JSON.stringify({ id: f.id, response: { Ok: { type: 'text', text: JSON.stringify({ winner: { pool: 'claude:own', model: model() }, pools: [] }) } } }));
    });
  });
  await openWindow(app, {}, core);
  const advanced = await openRead(app);
  const { on, max } = rows(app);
  const preview = app.getByRole('region', { name: 'Auto style' }).getByRole('status');
  const reset = (label: string) => advanced.getByRole('button', { name: `Reset ${label} to default` });
  // The timer of the preview is 30 s, so a new model within 5 s comes from the change.
  await expect(preview).toContainText('Sonnet');
  await on.selectOption('deep');
  await expect(preview).toContainText('Opus', { timeout: 5000 });
  await reset('Task size for workers').click();
  await expect(preview).toContainText('Sonnet', { timeout: 5000 });
  await max.selectOption('light');
  await expect(preview).toContainText('Haiku', { timeout: 5000 });
  await reset('Never harder than').click();
  await expect(preview).toContainText('Sonnet', { timeout: 5000 });
});

test('workers_limit_note: while a fixed size is chosen, the limit says when it counts', async ({ app, core }) => {
  await openWindow(app, {}, core);
  const advanced = await openRead(app);
  const { on } = rows(app);
  const limit = advanced.locator('[data-row="workers-max"]');
  const note = 'Counts when the Lead picks the size.';
  await expect(limit).toBeVisible();
  await expect(limit).not.toContainText(note);
  await on.selectOption('deep');
  await expect(limit).toContainText(note);
  await on.selectOption('');
  await expect(limit).not.toContainText(note);
});

test('workers_moved_writes_nothing: a rule stored before the move is shown in Advanced as it is, the page saves nothing by itself, and Bots has no second copy', async ({ app, core }) => {
  ownerOk(core, { op: 'quit_settings', patch: { features: { 'team.workers': { level_max: 'standard' }, 'team.style': 'save', 'team.pace_learn': false } } });
  const before = stored(core);
  await openWindow(app, {}, core);
  const advanced = await openRead(app);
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
