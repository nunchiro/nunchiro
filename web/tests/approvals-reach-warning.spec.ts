// Red warning row at the top of Settings > Permissions & Approvals whenever `life.reach` is off.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const features = (core: Core) =>
  (JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features ?? {}) as Record<string, unknown>;

async function openApprovals(app: Page) {
  await openSettings(app);
  await goPage(app, 'approvals');
  await expect(app.locator('.settings .phd h1')).toHaveText('Permissions & Approvals');
}

test('reach_off_warning_row_at_top_and_turns_on: red warning row shows at top when life.reach is off and clears once turned on', async ({ app, core }) => {
  await openWindow(app, {}, core);
  await openApprovals(app);
  const firstSec = app.locator('.settings section.ssec').first();
  await expect(firstSec).toHaveClass(/reach-off-sec/);
  const row = firstSec.locator('[data-row="reachOff"]');
  await expect(row).toBeVisible();
  await expect(row.locator('[role="alert"]')).toContainText('life.reach');
  // Styled using the error token (red text on label and chip).
  const colours = await row.evaluate((el) => {
    const label = el.querySelector('.snm > span:first-child') as HTMLElement;
    const chip = el.querySelector('.chip.err') as HTMLElement;
    const rootError = getComputedStyle(document.documentElement).getPropertyValue('--error').trim();
    const probe = document.createElement('span');
    probe.style.color = 'var(--error)';
    document.body.appendChild(probe);
    const expected = getComputedStyle(probe).color;
    probe.remove();
    return {
      rootError,
      expected,
      labelColor: getComputedStyle(label).color,
      chipColor: getComputedStyle(chip).color,
    };
  });
  expect(colours.labelColor).toBe(colours.expected);
  expect(colours.chipColor).toBe(colours.expected);

  // Dark theme also resolves the warning row to the dark-theme --error token.
  const darkColours = await row.evaluate((el) => {
    const prev = document.documentElement.getAttribute('data-theme');
    document.documentElement.setAttribute('data-theme', 'dark');
    const label = el.querySelector('.snm > span:first-child') as HTMLElement;
    const chip = el.querySelector('.chip.err') as HTMLElement;
    const probe = document.createElement('span');
    probe.style.color = 'var(--error)';
    document.body.appendChild(probe);
    const expected = getComputedStyle(probe).color;
    const labelColor = getComputedStyle(label).color;
    const chipColor = getComputedStyle(chip).color;
    probe.remove();
    if (prev === null) document.documentElement.removeAttribute('data-theme');
    else document.documentElement.setAttribute('data-theme', prev);
    return { expected, labelColor, chipColor };
  });
  expect(darkColours.labelColor).toBe(darkColours.expected);
  expect(darkColours.chipColor).toBe(darkColours.expected);

  // Clicking the native button turns life.reach on and hides the warning row.
  await row.locator('button[data-setting="reachOffTurnOn"]').click();
  await expect.poll(() => features(core)['life.reach']).toBe('on');
  await expect(app.locator('.settings [data-row="reachOff"]')).toHaveCount(0);

  // Reach row remains visible while on and can be toggled back to off.
  const onRow = app.locator('.settings [data-row="reachOn"]');
  await expect(onRow).toBeVisible();
  await onRow.locator('button[data-setting="reachOnTurnOff"]').click();
  await expect.poll(() => features(core)['life.reach']).toBe('off');
  await expect(app.locator('.settings [data-row="reachOff"]')).toBeVisible();
});
