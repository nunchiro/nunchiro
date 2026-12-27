// Settings and the Board are one large modal (v25f F4). A reload keeps it open, so a spec cannot toggle it with Meta+Comma,
// and nothing behind it takes a click until it is closed.
import type { Page } from '@playwright/test';
import { expect } from './fixtures';
import { goPage } from './settings-nav';

const dialog = (app: Page) => app.getByRole('dialog', { name: 'Settings' });

/** Opens Settings and never closes it: open already (a reload keeps it) is left as it is. */
export async function openSettings(app: Page) {
  // The visible control, not the chord: a chord pressed right after a reload can be dropped (ticket 106).
  const gear = app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' });
  if (!(await dialog(app).isVisible())) {
    // A window at the minimum width has no Left bar: the chord opens it there (it only toggles, so only when closed).
    if (await gear.count()) await gear.click();
    else await app.keyboard.press('Meta+Comma');
  }
  await expect(dialog(app)).toBeVisible();
  // PR #426 lazy-loads SettingsView inside Overlay: wait for the settings region itself before callers read its DOM or styles.
  await expect(dialog(app).locator('.settings[role="region"]')).toBeVisible();
}

/** Closes Settings when it is open, before a click on what sits behind it. */
export async function closeSettings(app: Page) {
  if (await dialog(app).isVisible()) {
    await expect(dialog(app).locator('.settings[role="region"]')).toBeVisible();
    await app.getByRole('button', { name: 'Close Settings' }).click();
  }
  await expect(dialog(app)).toBeHidden();
}

/** Closes whichever modal is open (Settings or the Board), before a click on what sits behind it. */
export async function closeModal(app: Page) {
  const ovl = app.locator('.ovl');
  if (await ovl.count()) {
    // PR #445 moved Settings' close button (.sclose) inside lazy-loaded SettingsView; wait for it to mount.
    const x = app.locator('.ovl .ovl-x, .ovl .sclose');
    await expect(x.first()).toBeVisible();
    await x.first().click();
  }
  await expect(ovl).toHaveCount(0);
}

/** Settings > Model routing with its Advanced fold open. Returns the fold. */
export async function openRouting(app: Page) {
  if (await app.getByRole('dialog', { name: 'Bots' }).isVisible()) await closeModal(app);
  await openSettings(app);
  await goPage(app, 'team');
  const fold = app.locator('.sbody [data-routing-advanced]');
  await expect(fold).not.toHaveAttribute('open', '');
  await fold.locator('summary').click();
  await expect(fold).toHaveAttribute('open', '');
  return fold;
}

/** The level table: Settings > Model routing's Levels line opens the Bots view with Models and limits open.
 *  Returns that fold. */
export async function openLevels(app: Page) {
  // A reload keeps the Bots view open (as it keeps Settings), and nothing behind it takes a click.
  if (await app.getByRole('dialog', { name: 'Bots' }).isVisible()) await closeModal(app);
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.sbody [data-open-levels]').click();
  const fold = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots-levels]');
  await expect(fold).toHaveAttribute('open', '');
  return fold;
}
