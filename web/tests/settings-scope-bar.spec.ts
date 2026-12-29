// Settings PR 1A-3 (L11-3): Scope bar (T-11), D2 side-effect-free onboarding rail, and D3 Reporting on Team.
import type { Page } from '@playwright/test';
import { KEY, STORE_VERSION } from '../src/settings';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { closeSettings, openSettings } from './settings-modal';
import { goPage } from './settings-nav';
import { seed } from './tree-seed';

test.beforeEach(({ core }) => stripOnTop(core));

const scopeBar = (app: Page) => app.locator('.settings .sbar[role="group"][aria-label="Scope"]');
const scopeTrigger = (app: Page) => scopeBar(app).locator('[data-scope-trigger]');

async function pickScope(app: Page, name: string) {
  await scopeTrigger(app).click();
  const list = scopeBar(app).getByRole('listbox', { name: 'Project' });
  await expect(list).toBeVisible();
  await list.getByRole('option', { name: new RegExp(`^${name}`) }).click();
  await expect(list).toHaveCount(0);
}

test('T-11 scope_bar_visibility_persistence_and_plain_mac_text: shown on Providers/Team/Projects, hidden elsewhere, persists across scoped pages', async ({ app, core }) => {
  const alpha = core.project('alpha');
  const beta = core.project('beta');
  core.shell(alpha, 'a1');
  core.shell(beta, 'b1');
  await openWindow(app);
  await openSettings(app);

  // Unscoped pages do not render the Scope bar.
  await goPage(app, 'general');
  await expect(scopeBar(app)).toHaveCount(0);

  // Providers shows the Scope bar with plain-text "on this Mac" (no Host dropdown in PR 1).
  await goPage(app, 'providers');
  await expect(scopeBar(app)).toBeVisible();
  await expect(scopeBar(app).locator('.sbar-mac')).toHaveText('on this Mac');
  await expect(scopeBar(app).locator('button[aria-haspopup="listbox"]')).toHaveCount(1);
  await expect(scopeTrigger(app)).toContainText('All projects');

  // Picking a project updates aria-live status, persists across Team and Projects, and survives reload.
  await pickScope(app, 'alpha');
  await expect(scopeTrigger(app)).toContainText('alpha');
  await expect(scopeBar(app).getByRole('status')).toContainText('Showing settings for alpha on this Mac.');

  await goPage(app, 'team');
  await expect(scopeBar(app)).toBeVisible();
  await expect(scopeTrigger(app)).toContainText('alpha');
  await app.locator('.settings #h-place').locator('xpath=..').getByRole('button', { name: 'Open Projects' }).click();
  await expect(app.locator('.settings .pj-one').getByRole('tab', { name: 'Lead and rules' })).toHaveAttribute('aria-selected', 'true');

  await goPage(app, 'projects');
  await expect(scopeBar(app)).toBeVisible();
  await expect(scopeTrigger(app)).toContainText('alpha');
  await expect(app.locator('.settings .pj-one[data-project]')).toHaveAttribute('data-project', alpha);

  // Switching back to "All projects" shows the Projects list.
  await pickScope(app, 'All projects');
  await expect(app.locator('.settings .pj-list')).toBeVisible();

  await goPage(app, 'team');
  await expect(scopeTrigger(app)).toContainText('All projects');

  // Unscoped page hides Scope bar; returning to a scoped page restores stored scope.
  await pickScope(app, 'beta');
  await goPage(app, 'appearance');
  await expect(scopeBar(app)).toHaveCount(0);
  await goPage(app, 'providers');
  await expect(scopeTrigger(app)).toContainText('beta');
});

test('scope_bar_shows_the_name_of_a_renamed_project: in the bar, its list and its announcements, with the folder below', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  seed(core, { op: 'project_name', project: alpha, name: 'Docs site' });
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'providers');
  await scopeTrigger(app).click();
  const option = scopeBar(app).getByRole('listbox', { name: 'Project' }).getByRole('option').nth(1);
  await expect(option.locator('.sbar-opt-nm')).toHaveText('Docs site');
  await expect(option.locator('.sbar-opt-p')).toContainText('alpha');
  await option.click();
  await expect(scopeTrigger(app)).toHaveText('Docs site');
  await expect(scopeTrigger(app)).toHaveAccessibleName('Project: Docs site');
  await expect(scopeBar(app).getByRole('status')).toContainText('Showing settings for Docs site on this Mac.');
});

test('T-11 scope_bar_providers_overrides_reset_and_all_projects_jump: Set-for-project badge, override count, Reset all, and polite announcement', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'providers');

  // Choose Claude as Default agent so Model and Effort rows render.
  await app.locator('[data-row="newDefaultAgent"] select').selectOption('claude');
  await pickScope(app, 'alpha');

  // No overrides yet: no Reset all in Scope bar.
  await expect(scopeBar(app).locator('.sbar-reset')).toHaveCount(0);

  // Override Model for alpha -> badge "Set for alpha" + "1 override · Reset all".
  const modelRow = app.locator('[data-row="newDefaultModel"]');
  await modelRow.locator('select').selectOption('sonnet');
  await expect(modelRow.locator('[data-source="set"]')).toHaveText('Set for alpha');
  await expect(scopeBar(app).locator('.sbar-ov')).toHaveText('1 override');
  await expect(scopeBar(app).locator('.sbar-reset')).toHaveText('Reset all');

  // Switch to All projects: row shows muted "1 project uses its own value" link that jumps back to alpha.
  await pickScope(app, 'All projects');
  await expect(modelRow.locator('.ns-own')).toContainText('1 project uses its own value');
  await modelRow.locator('.ns-own-go').click();
  await expect(scopeTrigger(app)).toContainText('alpha');

  // Clicking Reset all clears project overrides and announces reset politely.
  await scopeBar(app).locator('.sbar-reset').click();
  await expect(scopeBar(app).locator('.sbar-reset')).toHaveCount(0);
  await expect(modelRow.locator('[data-source="set"]')).toHaveCount(0);
  await expect(scopeBar(app).getByRole('status')).toContainText('alpha reset to All projects');
});

test('T-11 scope_bar_removed_project_fallback: stored scope for a removed project falls back cleanly to All projects', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  await app.addInitScript(
    ([key, version]) => {
      if (!sessionStorage.getItem('seeded')) {
        localStorage.setItem(
          key,
          JSON.stringify({ version, features: { 'settings.scope.project': '/nonexistent/deleted-project' } }),
        );
        sessionStorage.setItem('seeded', '1');
      }
    },
    [KEY, STORE_VERSION] as const,
  );
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'providers');
  await expect(scopeTrigger(app)).toContainText('All projects');
});

test('D2 onboarding_rail_side_effect_free: opening Settings on General sends no CLI probes or mark writes, and complete latch moves it under System', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  const sentOps: string[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (typeof msg?.request?.op === 'string') sentOps.push(msg.request.op);
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });

  await openWindow(app, {}, core);
  // Wait for main-window startup requests (e.g., UsageBlock/AccountSwitch) to settle, then record only what opening Settings sends.
  await app.waitForTimeout(150);
  sentOps.length = 0;
  await openSettings(app);

  // Incomplete onboarding sits in General group with numeric pill and full accessible name.
  const generalBtn = app.locator('.settings nav .sgrp').first().locator('button[data-page="onboarding"]');
  await expect(generalBtn).toBeVisible();
  await expect(generalBtn.locator('.spill')).toHaveText(/^\d+\/\d+$/);
  await expect(generalBtn).toHaveAttribute('aria-label', /Onboarding, \d+ of \d+ steps done/);

  // Focus events while Settings is open on General must also issue zero CLI-probing requests.
  await app.evaluate(() => window.dispatchEvent(new Event('focus')));
  await app.waitForTimeout(150);
  const probes = sentOps.filter((op) => ['first_run', 'account_list', 'account_check', 'acp_agents'].includes(op));
  expect(probes).toEqual([]);

  // Opening General/Keys/Extensions must NOT have written onboarding.marks as a side effect of computing rail progress.
  const marks = await app.evaluate((key) => {
    const raw = JSON.parse(localStorage.getItem(key) ?? '{}');
    return raw.features?.['onboarding.marks'] ?? [];
  }, KEY);
  expect(marks).toEqual([]);

  // Seed persistent completion latch -> Onboarding moves to System group above About, with no pill.
  await app.evaluate((key) => {
    const raw = JSON.parse(localStorage.getItem(key) ?? '{}');
    localStorage.setItem(key, JSON.stringify({ ...raw, features: { ...raw.features, 'onboarding.complete': true } }));
  }, KEY);
  await app.reload();
  await openWindow(app, {}, core);
  await openSettings(app);
  const sysGroup = app.locator('.settings nav .sgrp', { has: app.locator('h3', { hasText: 'System' }) });
  const sysBtn = sysGroup.locator('button[data-page="onboarding"]');
  await expect(sysBtn).toBeVisible();
  await expect(sysBtn.locator('.spill')).toHaveCount(0);
  await expect(app.locator('.settings nav .sgrp').first().locator('button[data-page="onboarding"]')).toHaveCount(0);
});

test('T-8 onboarding_latch_mid_session_and_offline_provider: completing the last step while open leaves the row in General until reopen, and an offline provider never un-latches completion', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  await app.addInitScript(
    ([key, version]) => {
      Object.defineProperty(window, 'Notification', {
        configurable: true,
        value: { permission: 'granted', requestPermission: async () => 'granted' },
      });
      if (!sessionStorage.getItem('seeded_t8')) {
        localStorage.setItem(
          key,
          JSON.stringify({
            version,
            features: {
              'onboarding.marks': ['keys', 'skills', 'permissions', 'assistant_skipped', 'session'],
              'onboarding.provider_ready': true,
            },
          }),
        );
        sessionStorage.setItem('seeded_t8', '1');
      }
    },
    [KEY, STORE_VERSION] as const,
  );

  await openWindow(app);
  await openSettings(app);

  // One step ('look') left: Onboarding starts in General with pill 7/8.
  const generalGroup = app.locator('.settings nav .sgrp').first();
  const sysGroup = app.locator('.settings nav .sgrp', { has: app.locator('h3', { hasText: 'System' }) });
  const generalBtn = generalGroup.locator('button[data-page="onboarding"]');
  await expect(generalBtn).toBeVisible();
  await expect(generalBtn.locator('.spill')).toHaveText('7/8');

  // Complete the final step ('look') while Settings remains open by picking a fixed theme mode on Appearance.
  await goPage(app, 'appearance');
  await app.locator('.settings input[name="theme-mode"][value="fixed"]').check({ force: true });

  // Mid-session latch: Onboarding stays in General (never jumps while open) and records completion.
  await expect(generalBtn).toBeVisible();
  await expect(generalBtn.locator('.spill')).toHaveText('8/8');
  await expect(sysGroup.locator('button[data-page="onboarding"]')).toHaveCount(0);
  await expect
    .poll(() =>
      app.evaluate((key) => {
        const raw = JSON.parse(localStorage.getItem(key) ?? '{}');
        return raw.features?.['onboarding.complete'] === true;
      }, KEY),
    )
    .toBe(true);

  // Closing and reopening Settings moves Onboarding under System with no pill.
  await closeSettings(app);
  await openSettings(app);
  await expect(sysGroup.locator('button[data-page="onboarding"]')).toBeVisible();
  await expect(sysGroup.locator('button[data-page="onboarding"] .spill')).toHaveCount(0);
  await expect(generalGroup.locator('button[data-page="onboarding"]')).toHaveCount(0);

  // Provider later offline / unready must NOT un-latch completed onboarding on next open.
  await closeSettings(app);
  await app.evaluate((key) => {
    const raw = JSON.parse(localStorage.getItem(key) ?? '{}');
    localStorage.setItem(key, JSON.stringify({ ...raw, features: { ...raw.features, 'onboarding.provider_ready': false } }));
  }, KEY);
  await openSettings(app);
  await expect(sysGroup.locator('button[data-page="onboarding"]')).toBeVisible();
  await expect(sysGroup.locator('button[data-page="onboarding"] .spill')).toHaveCount(0);
  await expect(generalGroup.locator('button[data-page="onboarding"]')).toHaveCount(0);
});

test('D3 reporting_on_notifications_disclosures_and_read_error (SET-IA-01): Reporting card lives on Notifications with collapsed disclosures and offers Retry on read error', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');

  let failDaily = true;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (failDaily && msg?.request?.op === 'task' && msg.request.operation === 'daily') {
        ws.send(JSON.stringify({ id: msg.id, response: { Err: 'simulated daily read failure' } }));
        return;
      }
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });

  await openWindow(app, {}, core);
  await openSettings(app);

  // General no longer has the DigestSettings card.
  await goPage(app, 'general');
  await expect(app.locator('.settings #h-digest')).toHaveCount(0);

  // Notifications has Reporting (Card vs Digest) with read-error Retry and disabled radios while read failed.
  await goPage(app, 'alerts');
  const card = app.locator('.settings section.dg-set');
  await expect(card.locator('#h-digest')).toHaveText('Reporting (Card vs Digest)');
  await expect(card.locator('.dg-err[role="alert"]')).toContainText('Could not load reporting settings.');
  await expect(card.locator('input[data-setting="digest.reviews"]').first()).toBeDisabled();

  // Retry succeeds -> controls become enabled and both disclosures start collapsed.
  failDaily = false;
  await card.locator('.dg-err').getByRole('button', { name: 'Retry' }).click();
  await expect(card.locator('.dg-err')).toHaveCount(0);
  await expect(card.locator('input[data-setting="digest.reviews"]').first()).toBeEnabled();
  await expect(card.locator('details[data-digest-disclosure="always"]')).not.toHaveAttribute('open', '');
  await expect(card.locator('details[data-digest-disclosure="by-rules"]')).not.toHaveAttribute('open', '');

  // Team no longer carries the card, and keeps its single "Open Bots" button in PageActions.
  await goPage(app, 'team');
  await expect(app.locator('.settings section.dg-set')).toHaveCount(0);
  await expect(app.locator('.settings [data-open-bots]')).toHaveCount(1);
  await expect(app.locator('.settings .stopbar .acts [data-open-bots]')).toHaveCount(1);
});

test('scope_bar_spans_the_settings_column_in_a_row', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  await app.setViewportSize({ width: 1440, height: 900 });
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'providers');
  const bar = scopeBar(app);
  await expect(bar).toBeVisible();
  // The sidebar's own `.sbar` rule (a 250px column) must not reach this strip: label and picker sit on one line across the page.
  const shape = await bar.evaluate((el) => ({ dir: getComputedStyle(el).flexDirection, width: el.getBoundingClientRect().width, parent: el.parentElement!.getBoundingClientRect().width }));
  expect(shape.dir).toBe('row');
  expect(shape.width).toBeGreaterThanOrEqual(shape.parent - 1);
});
