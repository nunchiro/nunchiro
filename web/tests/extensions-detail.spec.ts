// Settings > Extensions shows what a hook runs and when (Nunchiro's own hooks and a custom hook item), and
// the three defaults say when they are off their recommended value, with the kit's reset. Real core, the test's own home.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { extTab, goPage } from './settings-nav';

async function open(app: Page, core: Core) {
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'Extensions');
  await expect(app.locator('.settings .phd h1').filter({ hasText: 'Skill Library' })).toBeVisible();
}
const row = (app: Page, id: string) => app.locator(`[data-row="ext:${id}"]`);

test('hooks_view: the hooks Nunchiro adds are shown, read only: each event, when it fires and the command', async ({ app, core }) => {
  await open(app, core);
  await extTab(app, 'Hooks');
  await row(app, 'nunchiro-hooks').getByRole('button', { name: 'View the hooks Nunchiro adds' }).click();
  const view = app.getByRole('group', { name: 'The hooks Nunchiro adds' });
  // One line per event a launch passes (sessions/spawn.rs HOOK_EVENTS), with the command Nunchiro runs on it.
  await expect(view.locator('li')).toHaveCount(11);
  const stop = view.locator('.tn-g').filter({ has: app.locator('.tn-e', { hasText: /^Stop$/ }) });
  await expect(stop.locator('h3 > *')).toHaveText(['When the agent finishes its turn', 'Stop']);
  await expect(stop.locator('li')).toHaveText(/ hook Stop$/);
  // Each event has words, and the last two are the ones around a compaction.
  await expect(view.locator('h3 > b.mono')).toHaveCount(0);
  await expect(view.locator('h3').nth(-2)).toHaveText(/^Before the conversation is compacted\s*PreCompact$/);
  await expect(view.locator('h3').last()).toHaveText(/^After the conversation is compacted\s*PostCompact$/);
  await expect(view).toContainText('Read only.');
  await expect(view.getByRole('textbox')).toHaveCount(0);
  await row(app, 'nunchiro-hooks').getByRole('button', { name: 'View the hooks Nunchiro adds' }).click();
  await expect(view).toHaveCount(0);
});

test('hook_row_opens_its_commands: a custom hook item says when it runs which command, above its files', async ({ app, core }) => {
  const dir = path.join(core.home, 'extensions/my-hooks/hooks');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'hooks.json'), JSON.stringify({ hooks: { PreToolUse: [{ matcher: 'Bash', hooks: [{ type: 'command', command: './check-command.sh' }] }] } }));
  await open(app, core);
  await extTab(app, 'Hooks');
  await row(app, 'custom:my-hooks').getByRole('button', { name: 'Edit the files of my-hooks' }).click();
  const lines = app.getByRole('group', { name: 'What my-hooks runs' });
  await expect(lines.locator('.tn-g')).toHaveCount(1);
  await expect(lines.locator('h3 > *')).toHaveText(['Before the agent uses a tool', 'Bash', 'PreToolUse']);
  // The program's name shows, the whole command is in its tooltip (ba25ef2f3).
  await expect(lines.locator('li')).toHaveText(['check-command.sh']);
  await expect(lines.locator('li')).toHaveAttribute('title', './check-command.sh');
  await expect(lines).toContainText('Read them before turning it on.');
});

test('opened_rows_stay_in_the_card: an open hook and open files let the edge of their card show', async ({ app, core }) => {
  const dir = path.join(core.home, 'extensions/my-hooks/hooks');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'hooks.json'), JSON.stringify({ hooks: { Stop: [{ hooks: [{ type: 'command', command: './done.sh' }] }] } }));
  await open(app, core);
  await extTab(app, 'Hooks');
  // The edge of a card is drawn inside it: a solid colour on a part of the card hides it.
  const solid = (l: Locator) => l.evaluate((e) => !/^rgba\(.*, 0?\.\d+\)$|\/ 0?\.\d+\)$/.test(getComputedStyle(e).backgroundColor));
  await row(app, 'nunchiro-hooks').getByRole('button', { name: 'View the hooks Nunchiro adds' }).click();
  expect(await solid(app.locator('.ext-base .exth'))).toBe(false);
  await row(app, 'custom:my-hooks').getByRole('button', { name: 'Edit the files of my-hooks' }).click();
  expect(await solid(app.locator('.ext-base .extv'))).toBe(false);
});

test('recommended: a default that is off says the recommended value, a row reset and the card reset put it back', async ({ app, core }) => {
  await open(app, core);
  const base = app.getByRole('region', { name: 'In Nunchiro' });
  const skill = row(app, 'nunchiro');
  // All on: nothing to reset.
  await expect(base.getByText('Recommended: on')).toHaveCount(0);
  await expect(base.getByRole('button', { name: /^Reset / })).toHaveCount(0);
  // One off: the row says so and has its reset; the card has its reset too.
  await skill.getByRole('switch').click();
  await expect(skill.getByText('Recommended: on')).toBeVisible();
  await expect(base.getByRole('button', { name: 'Reset Nunchiro defaults to defaults' })).toBeVisible();
  await skill.getByRole('button', { name: 'Reset Nunchiro skill to default' }).click();
  await expect(skill.getByRole('switch')).toBeChecked();
  await expect(base.getByText('Recommended: on')).toHaveCount(0);
  // The card's reset puts back the shown tab's switches only: here two skills off, and the hook off on its own tab.
  await extTab(app, 'Hooks');
  await row(app, 'nunchiro-hooks').getByRole('switch').click();
  await extTab(app, 'Skills');
  await skill.getByRole('switch').click();
  const orch = base.getByRole('switch', { name: 'Orchestration skill for new sessions' });
  await orch.click();
  await expect(base.getByText('Recommended: on')).toHaveCount(3);
  await base.getByRole('button', { name: 'Reset Nunchiro defaults to defaults' }).click();
  await expect(skill.getByRole('switch')).toBeChecked();
  await expect(orch).toBeChecked();
  await expect(base.getByText('Recommended: on')).toHaveCount(1);
  await extTab(app, 'Hooks');
  await expect(row(app, 'nunchiro-hooks').getByRole('switch')).not.toBeChecked();
  await base.getByRole('button', { name: 'Reset Nunchiro defaults to defaults' }).click();
  await expect(row(app, 'nunchiro-hooks').getByRole('switch')).toBeChecked();
  await expect(base.getByText('Recommended: on')).toHaveCount(0);
});
