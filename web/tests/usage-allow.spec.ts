// Symlinked default transcript root outside HOME: a verified user-owned target is automatically followed and labeled
// via link, while an unsafe world-writable target is refused without counting or offering an override.
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const iso = (hoursAgo: number) => new Date(Date.now() - hoursAgo * 3_600_000).toISOString();

function seedLinkedCodex(core: Core, mode = 0o755) {
  const target = path.join(core.home, 'volume/Local-Migrations/codex/sessions'); // outside HOME (sentinel-home): another volume
  fs.mkdirSync(path.join(target, '2026/10/24'), { recursive: true });
  fs.writeFileSync(
    path.join(target, '2026/10/24/r.jsonl'),
    JSON.stringify({ timestamp: iso(1), type: 'event_msg', payload: { type: 'token_count', info: { total_token_usage: { total_tokens: 1500 }, last_token_usage: { input_tokens: 1500, output_tokens: 0 } } } }) + '\n',
  );
  fs.chmodSync(target, mode);
  fs.mkdirSync(path.join(core.home, 'codex-home'), { recursive: true });
  fs.symlinkSync(target, path.join(core.home, 'codex-home/sessions'));
  for (const name of ['claude', 'codex']) fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
  core.shell(core.project('demo'), 'alpha');
  return target;
}

test('usage_user_owned_symlinked_root_outside_home_counts_and_labels_via_link', async ({ app, core }) => {
  const target = seedLinkedCodex(core, 0o755);

  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'Usage');
  const usage = app.locator('#s-usage');
  await usage.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await expect(usage.locator('[data-spot="codex"]')).toContainText('1.5k');

  await usage.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();
  const row = app.locator('#s-usage [data-limit="codex:own"]');
  const real = fs.realpathSync(target);
  await expect(row).toContainText(`via link: ${real}`);
  await expect(row.locator(`[data-menu="path"][title="${real}"]`)).toHaveCount(1);

  // The target path stays a path reference: right-click offers Copy path.
  await row.locator('[data-menu="path"]').click({ button: 'right' });
  await expect(app.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Copy path' })).toBeVisible();
  await app.keyboard.press('Escape');

  // Reloading keeps counting cleanly.
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openSettings(app);
  await goPage(app, 'Usage');
  await app.locator('#s-usage [data-usage-modes] [role="tab"][data-mode="limits"]').click();
  await expect(app.locator('#s-usage [data-limit="codex:own"]')).toContainText(`via link: ${real}`);
});

test('usage_unsafe_world_writable_symlink_root_is_refused', async ({ app, core }) => {
  seedLinkedCodex(core, 0o777);

  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'Usage');
  const usage = app.locator('#s-usage');
  await usage.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await expect(usage.locator('[data-spot="codex"]')).toContainText('No records');

  await usage.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();
  const row = app.locator('#s-usage [data-limit="codex:own"]');
  await expect(row).toContainText('Not counted: this account’s folder is a link to a folder that is not yours, or that other users can change.');
  await expect(row.getByRole('button', { name: /Allow this folder/ })).toHaveCount(0);
});
