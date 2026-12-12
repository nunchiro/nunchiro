// T-9 & T-12 Web (FINAL-SPEC §7.5): No setting lost, and Q6 budget removal complete.
// Asserts the sorted list of all Settings FIELDS (built-in + registered) matches the stored baseline
// (including the 7 D3 digest.* keys), that every key's `at` selector resolves on its page, and that
// PR 1B removed run-budget/day-budget controls while preserving turn-budget, context-handover, and codex_reset_week_max.
import type { Page } from '@playwright/test';
import type { Field } from '../src/features/registry';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

/** Authoritative sorted list of every built-in and registered field key in FIELDS (PR 1A-3 baseline). */
const EXPECTED_FIELD_KEYS = [
  'alertMachines',
  'allowFullAccess',
  'artifactLibs',
  'autoCleanWorktrees',
  'autoEnqueueGuard',
  'autoPull',
  'barsAutohide',
  'bindings',
  'branchPrefix',
  'browserAccess',
  'browserAgentDefault',
  'browserAppearance',
  'browserBotProfiles',
  'browserEngine',
  'browserHome',
  'browserProfiles',
  'browserShowPane',
  'browserSites',
  'browserUserAgent',
  'browserViewport',
  'browserZoom',
  'buildInfo',
  'cacheTimer',
  'cacheTtl',
  'chatContrast',
  'chatFont',
  'chatLine',
  'chatMath',
  'chatSize',
  'chatWidth',
  'cleanupScript',
  'codeFont',
  'codeSize',
  'composerFont',
  'composerSize',
  'confirmCloseRunning',
  'copyOnSelect',
  'density',
  'diffCollapse',
  'diffColours',
  'diffHideList',
  'diffHideWhitespace',
  'diffWrap',
  'digest.merged',
  'digest.notes',
  'digest.reviews',
  'digest.schedules',
  'digest.shows',
  'digest.stalls',
  'digest.suggestions',
  'editorApp',
  'envInheritShell',
  'envStripSecrets',
  'extMcp',
  'extSkills',
  'extWidgets',
  'followupDefault',
  'hintKeys',
  'hintKinds',
  'history',
  'homeChief',
  'homeConnectors',
  'hooks',
  'keepAwake',
  'language',
  'levels',
  'lifetime',
  'linksBackground',
  'linksOpenIn',
  'linksShift',
  'livePrStatus',
  'machines',
  'maskHistory',
  'newDefaultAgent',
  'newDefaultModel',
  'newDefaultPermissions',
  'newSplit',
  'notes',
  'notifyDefault',
  'notifyFocused',
  'onboarding',
  'orchEnabled',
  'osc52',
  'pauseEverything',
  'place',
  'plugins',
  'prefix',
  'prefixHelpDelay',
  'scriptWidgets',
  'scrollback',
  'setupPolicy',
  'setupScript',
  'setupWait',
  'sharedFiles',
  'soundDone',
  'soundVolume',
  'soundWaiting',
  'sparsePreset',
  'staleRetention',
  'startAtLogin',
  'strip',
  'stripAgentCredits',
  'tabCycleOrder',
  'tabFont',
  'team',
  'termBoldWeight',
  'termCursor',
  'termCursorBlink',
  'termCursorOpacity',
  'termFastScroll',
  'termFocusFollowsMouse',
  'termFont',
  'termFontSize',
  'termFontWeight',
  'termGpu',
  'termHidePointer',
  'termLigatures',
  'termOptionMeta',
  'termPadLeft',
  'termPadTop',
  'termRightClickPaste',
  'termScroll',
  'termTuiScroll',
  'termWordSeparators',
  'themeBrowse',
  'themeImport',
  'themeMode',
  'themes',
  'titleBar',
  'uiFont',
  'usage.codex_reset_agent',
  'usage.codex_resets',
  'worktreeRoot',
];

async function pickScope(app: Page, name: string) {
  const bar = app.locator('.settings .sbar[role="group"][aria-label="Scope"]');
  await bar.locator('[data-scope-trigger]').click();
  const list = bar.getByRole('listbox', { name: 'Project' });
  await expect(list).toBeVisible();
  await list.getByRole('option', { name: new RegExp(`^${name}`) }).click();
  await expect(list).toHaveCount(0);
}

test('T-9 settings_field_set_complete_and_selectors_resolve: sorted FIELDS baseline matches and every field selector resolves on its page', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');

  // Enable the test-only fields probe (web/tests/feature-fixtures/fields-probe.tsx) before SettingsView loads.
  await app.addInitScript(() => {
    (window as { __NUNCHIRO_FIELDS_PROBE__?: boolean }).__NUNCHIRO_FIELDS_PROBE__ = true;
  });

  await openWindow(app);
  await openSettings(app);

  // Wait for the lazy feature fixture module to expose live FIELDS (built-in + every registered feature).
  await app.waitForFunction(() => typeof (window as { __NUNCHIRO_FIELDS__?: unknown }).__NUNCHIRO_FIELDS__ === 'function');
  const fields: Field[] = await app.evaluate(() => (window as { __NUNCHIRO_FIELDS__?: () => Field[] }).__NUNCHIRO_FIELDS__!());

  const keys = fields.map((f) => f.key).sort();
  expect(keys).toEqual(EXPECTED_FIELD_KEYS);
  expect(new Set(keys).size).toBe(keys.length);

  // Group fields by page and verify every key's `at` selector resolves on its page.
  const byPage = new Map<string, Field[]>();
  for (const field of fields) {
    const list = byPage.get(field.page) ?? [];
    list.push(field);
    byPage.set(field.page, list);
  }

  // Visit scoped pages with project `alpha` selected, and satisfy conditional UI controls
  // (specific default agent for model/permissions, Codex selected for codex_resets, history on for maskHistory,
  // and open disclosures/lead rules on Team).
  let scoped = false;
  for (const [page, pageFields] of byPage) {
    await goPage(app, page);

    if ((page === 'team' || page === 'projects') && !scoped) {
      await pickScope(app, 'alpha');
      scoped = true;
    }

    if (page === 'providers') {
      // Select Codex in the provider split so usage.codex_resets / usage.codex_reset_agent mount.
      const codexRow = app.locator('.settings .psplit-opt[role="option"]').filter({ hasText: 'Codex' }).first();
      await expect(codexRow).toBeVisible();
      await codexRow.click();
      // T-12 Web: verify usage.codex_reset_week_max remains intact under Codex limit resets.
      await app.locator('.settings input[name="cxr-agent"][value="allow"]').click();
      await expect(app.locator('.settings .cxr-cap input[type="number"]')).toBeVisible();
      // Pick a specific default agent so Model and Permissions rows appear.
      const agentSelect = app.locator('.settings [data-row="newDefaultAgent"] select');
      await expect(agentSelect).toBeVisible();
      await agentSelect.selectOption('claude');
    }

    if (page === 'team') {
      // Wait for Lead rules to load for the scoped project; verify T-12 (Q6):
      // run-budget and day-budget are gone, while turn-budget and context-handover remain.
      await expect(app.locator('.settings [data-setting="place"]').first()).toBeVisible();
      await expect(app.locator('.settings input[name="place-run-budget"]')).toHaveCount(0);
      await expect(app.locator('.settings input[name="place-day-budget"]')).toHaveCount(0);
      await expect(app.locator('.settings [data-setting="run-budget"], .settings [data-row="run-budget"]')).toHaveCount(0);
      await expect(app.locator('.settings [data-setting="day-budget"], .settings [data-row="day-budget"]')).toHaveCount(0);
      await expect(app.locator('.settings [data-row="turn-budget"] input[name="place-turns"]').first()).toBeAttached();
      await expect(app.locator('.settings [data-row="context-handover"] input[name="place-context"]').first()).toBeAttached();
      // If Reporting (Card vs Digest) is collapsed because the lead is off, expand its disclosure so digest.* rows mount.
      const digestToggle = app.locator('.settings #h-digest summary');
      if (await digestToggle.count()) await digestToggle.click();
    }

    if (page === 'projects') {
      await expect(app.locator('.settings .pj-one[data-project]')).toBeVisible();
    }

    if (page === 'terminal') {
      // Ensure terminal history switch is on so maskHistory renders.
      const historySwitch = app.locator('.settings [data-setting="history"]');
      await expect(historySwitch).toBeVisible();
      if ((await historySwitch.getAttribute('aria-checked')) === 'false') {
        await historySwitch.click();
      }
    }

    // Open any collapsed `<details>` folds on the page (mirrors SettingsView search auto-opening folds).
    await app.evaluate(() => {
      document.querySelectorAll('.settings details:not([open])').forEach((d) => {
        (d as HTMLDetailsElement).open = true;
      });
    });

    for (const field of pageFields) {
      await expect(
        app.locator(`.settings ${field.at}`).first(),
        `field "${field.key}" on page "${page}" should resolve selector "${field.at}"`,
      ).toBeAttached();
    }
  }
});
