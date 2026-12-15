// Permissions & Approvals after retiring legacy `life.reach` and `home.connectors_off` keys:
// Reach enforcement is always on, no retired warning rows appear, and legacy settings.json files load cleanly.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

async function openApprovals(app: Page) {
  await openSettings(app);
  await goPage(app, 'approvals');
  await expect(app.locator('.settings .phd h1')).toHaveText('Permissions & Approvals');
}

test('retired_reach_and_connectors_off_keys_load_cleanly_without_legacy_warning_rows', async ({ app, core }) => {
  const settingsPath = path.join(core.home, 'settings.json');
  fs.writeFileSync(
    settingsPath,
    JSON.stringify({ features: { 'life.reach': 'off', 'home.connectors_off': true } }, null, 2),
  );
  await openWindow(app, {}, core);
  await openApprovals(app);
  await expect(app.locator('.settings [data-row="reachOff"]')).toHaveCount(0);
  await expect(app.locator('.settings [data-row="legacyHomeConnectors"]')).toHaveCount(0);
  await expect(app.locator('.settings input[data-setting="allowFullAccess"]')).toBeChecked();
});
