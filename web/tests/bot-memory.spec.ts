// A bot's memory on screen (approved design, mockup round 1 frames 1 and 3): the bot page's Profile | Memory tabs; the
// Memory tab shows the always-read files, the index with each line's date and source, topic files and saved copies;
// Forget asks once and deletes the line; Edit keeps a saved copy that Undo puts back; the Bots view's Memory group sets
// how long copies are kept. A real core; the memory files are written as a bot's seat would leave them.
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, openWindow, REPO, test } from './fixtures';
import { bom, dir, memoryTab } from './bot-memory-seed';
import { openSettings } from './settings-modal';

const index = (core: Core) => fs.readFileSync(path.join(dir(core), 'MEMORY.md'), 'utf8');
const features = (core: Core) => (JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features ?? {}) as Record<string, unknown>;

test('bot_memory_tab: the Memory tab lists the index with date and source, Forget asks then deletes, Edit and Undo keep a copy', async ({ app, core }) => {
  bom(core);
  await openWindow(app, {}, core);
  const mem = await memoryTab(app);
  await expect(mem.getByRole('region', { name: 'Always read' })).toContainText('the index · 7 of 200 lines');
  await expect(mem.getByRole('region', { name: 'Always read' })).toContainText('who Bom is · 2 lines');
  // Night tidy is the kit's segmented choice, as in Settings: its radios are drawn by their labels, not bare.
  await expect(app.locator('[data-memory-tidy] .sseg input').first()).toHaveCSS('opacity', '0');
  const line = mem.locator('[data-memory-line="Dana at Acme prefers meetings on Thursday."]');
  await expect(line.locator('.mem-date')).toHaveText('11-25');
  await expect(line.locator('.mem-from')).toHaveText('from: mail');
  await expect(mem.locator('[data-memory-line]')).toHaveCount(5);
  await mem.locator('[data-memory-more]').click();
  await expect(mem.locator('[data-memory-line]')).toHaveCount(7);
  // A line the core did not write (a hand edit of the file) claims no source the core believes.
  await expect(mem.locator('[data-memory-line="Sign mails as Kim."] .mem-from')).toHaveText('from: unknown');
  await expect(mem.locator('[data-memory-topic="mail-rules.md"]')).toContainText('1 line');
  // Forget asks first; Cancel keeps the line.
  await line.hover();
  await line.getByRole('button', { name: 'Forget' }).click();
  await expect(line.getByRole('group', { name: 'Forget this line?' })).toContainText('This cannot be undone.');
  await line.getByRole('button', { name: 'Cancel' }).click();
  expect(index(core)).toContain('Dana at Acme');
  await line.hover();
  await line.getByRole('button', { name: 'Forget' }).click();
  await line.locator('[data-memory-forget]').click();
  await expect(line).toHaveCount(0);
  expect(index(core)).not.toContain('Dana at Acme');
  // Edit keeps the version before it as a saved copy; Undo puts it back.
  await mem.locator('[data-memory-edit]').click();
  await mem.getByRole('textbox', { name: "Bom's memory index" }).fill('- Only this line now.\n');
  await mem.getByRole('button', { name: 'Save' }).click();
  await expect(mem.locator('[data-memory-line]')).toHaveCount(1);
  const copy = mem.locator('[data-memory-copy="edit"]');
  await expect(copy).toContainText('You edited MEMORY.md');
  await copy.getByRole('button', { name: 'Undo' }).click();
  await expect(mem.locator('[data-memory-line="Never send a mail without an Outbox card."]')).toBeVisible();
  expect(index(core)).toContain('Never send a mail without an Outbox card. (from: you)');
  await expect(mem.locator('[data-memory-copy="undo"]')).toContainText('Before an Undo');
});

test('bot_memory_settings: the Bots view has a Memory group beside Models and limits that sets how long copies are kept', async ({ app, core }) => {
  bom(core);
  await openWindow(app, {}, core);
  await openSettings(app);
  await app.locator('.settings > nav button[data-page="team"]').click();
  await app.locator('.sbody [data-open-bots]').click();
  const view = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots]');
  const group = view.locator('[data-bots-memory]');
  await expect(group.locator('summary')).toContainText('Memory');
  await group.locator('summary').click();
  const keep = group.getByRole('radiogroup', { name: 'Keep saved copies' });
  await expect(keep.getByRole('radio', { name: '30 days' })).toBeChecked();
  await keep.getByRole('radio', { name: '7 days' }).click();
  await expect(keep.getByRole('radio', { name: '7 days' })).toBeChecked();
  await expect.poll(() => features(core)['team.memory']).toMatchObject({ keep_days: 7 });
  await view.locator('[data-bot="bot-bom"]').click();
  await view.getByRole('tab', { name: 'Memory' }).click();
  await expect(view.getByRole('region', { name: 'Saved copies' })).toContainText('kept 7 days');
});

// Pictures on request: PW_OPT_IN=shots ... --project shots -g bot_memory_shots (light and dark).
test('bot_memory_shots @shots: the Memory tab with a Forget question open, and the Memory group', async ({ app, core }) => {
  const shots = path.join(REPO, '.scratch/shots');
  fs.mkdirSync(shots, { recursive: true });
  bom(core);
  await openWindow(app, {}, core);
  const mem = await memoryTab(app);
  const line = mem.locator('[data-memory-line="Weekly review is on Friday at 10:00."]');
  await line.hover();
  await line.getByRole('button', { name: 'Forget' }).click();
  for (const scheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    await app.screenshot({ path: path.join(shots, `bot-memory-tab-${scheme}.png`) });
  }
});
