import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, test } from './fixtures';
import { mates, openSeat, repo, tokenClaude } from './leader-990';

test('a ledger.json that cannot be read is named in the window until the next good read', async ({ app, core }) => {
  const project = core.project('unread');
  expect(core.windowAsk({ op: 'task', operation: 'new', project, text: 'Kept' }).Err).toBeUndefined();
  core.agent(project, 'Worker', 'test');
  await openWindow(app);
  const band = app.getByRole('alert').filter({ hasText: 'cannot read ledger.json' });
  await expect(band).toHaveCount(0);
  const file = path.join(core.home, 'ledger.json');
  const good = fs.readFileSync(file);
  fs.writeFileSync(file, '{ not json');
  await expect(band).toBeVisible();
  await expect(band).toContainText('Check its access rights, or bring it back from a backup.');
  const refused = core.windowAsk({ op: 'task', operation: 'new', project, text: 'Lost' });
  expect(JSON.stringify(refused.Err)).toContain('ledger.json');
  expect(fs.readFileSync(file, 'utf8')).toBe('{ not json');
  fs.writeFileSync(file, good);
  await expect(band).toHaveCount(0);
});

test('a window that opens while ledger.json cannot be read says so, and not "0 tasks"', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  tokenClaude(core);
  const project = repo(core, 'unread-cold');
  mates(core, [{ id: 'lead-main', name: 'Main', project, lead: true }]);
  expect(core.windowAsk({ op: 'task', operation: 'new', project, text: 'Kept' }).Err).toBeUndefined();
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Main');
  const chip = app.locator('.shead [data-team-chip]');
  await expect(chip).toHaveAccessibleName(/^1 task/);
  const file = path.join(core.home, 'ledger.json');
  const good = fs.readFileSync(file);
  fs.writeFileSync(file, '{ not json');
  await app.reload();
  await expect(app.getByRole('alert').filter({ hasText: 'cannot read ledger.json (this Mac)' })).toBeVisible();
  await expect(chip).toHaveAccessibleName('Tasks cannot be read');
  fs.writeFileSync(file, good);
  await app.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect(chip).toHaveAccessibleName(/^1 task/);
});
