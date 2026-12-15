// T-10 (FINAL-SPEC §4.10, §7.5): Providers fixed-height split card, New sessions card,
// Environment and cache block, keyboard listbox navigation, narrow-width back bar, and bounded height.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

async function openProviders(app: Page) {
  await openSettings(app);
  await goPage(app, 'providers');
  await expect(app.locator('#s-accounts')).toBeVisible();
}

function setupFourAgents(core: Core) {
  // Fake claude and codex CLIs (non-zero exit simulates a failed check when probed).
  for (const name of ['claude', 'codex']) {
    fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nif [ "$1" = "--version" ]; then echo "' + name + ' 2.1.4"; exit 0; fi\nexit 1\n', { mode: 0o700 });
  }
  // One approved ACP agent (+ pinned Antigravity = 4 agents total in the listbox: Claude, Codex, Antigravity, acme).
  fs.writeFileSync(agentsToml(core), tomlEntry('acme', fakeAcp(core, 'acme', 'acme 0.9.1')));
  ownerOk(core, { op: 'acp_agent_grant', name: 'acme', hash: ownerOk(core, { op: 'acp_agent_status', name: 'acme' }).view.hash });
}

test('providers_split_core_invariants: T-10 assertions at 1440x900 with 4 agents', async ({ app, core }) => {
  setupFourAgents(core);
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await openWindow(app);
  await openProviders(app);

  // Wait for agent list to finish loading (4 agents + Add agent = 5 options).
  const listbox = app.locator('#s-accounts [role="listbox"]');
  await expect(listbox).toBeVisible();
  const options = listbox.locator('[role="option"]');
  await expect(options).toHaveCount(5, { timeout: 15_000 });

  // 1. A list row has zero interactive descendants.
  const interactiveCounts = await options.evaluateAll((els) =>
    els.map((el) => ({
      id: (el as HTMLElement).dataset.agent,
      interactive: el.querySelectorAll('button, a, input, select, textarea, details, summary, [tabindex]').length,
    })),
  );
  for (const row of interactiveCounts) {
    expect(row.interactive, `listbox option ${row.id} must have zero interactive descendants`).toBe(0);
  }

  // 2. Exactly one element is named "Add agent".
  await expect(app.locator('.settings[role="region"]').getByRole('option', { name: 'Add agent', exact: true })).toHaveCount(1);
  await expect(app.locator('.settings[role="region"]').getByRole('button', { name: /^Add an? agent$/i })).toHaveCount(0);

  // 3. No .pk3 element exists.
  await expect(app.locator('.pk3, [data-pk3]')).toHaveCount(0);

  // 4. Selecting Codex shows "Accounts", "Models", "Permission", "Version" and "Command".
  await listbox.locator('[role="option"][data-agent="codex"]').click();
  const detail = app.locator('#s-accounts .psplit-detail');
  await expect(detail.locator('[data-agent-detail="codex"]')).toBeVisible();
  const headings = detail.locator('.psplit-sec-hd h3');
  await expect(headings).toHaveText(['Accounts', 'Models', 'Permission', 'Version', 'Command']);

  // 5. Choosing a specific default agent reveals Model, Effort, and single-agent Permission; choosing "Last used" hides Model/Effort and shows non-destructive per-agent permission summary.
  const defaultAgentSelect = app.locator('[data-row="newDefaultAgent"] select');
  await expect(app.locator('[data-row="newDefaultModel"]')).toHaveCount(0);
  await expect(app.locator('[data-row="newDefaultEffort"]')).toHaveCount(0);
  await expect(app.locator('[data-row="newDefaultAgent"] .sds')).toHaveText('A new session starts with the agent you used last.');
  await expect(app.locator('[data-row="newDefaultPermissions"] select')).toHaveCount(0);
  await expect(app.locator('[data-row="newDefaultPermissions"] .psplit-perm-summary')).toContainText(/Claude:.*Codex:/);

  // Per-agent permission: change Codex in its detail pane, then change Claude via New sessions; neither overwrites the other.
  const codexPerm = detail.getByRole('combobox', { name: 'Permission · Codex' });
  await expect(codexPerm).toBeVisible();
  await codexPerm.selectOption('ask');
  await expect(codexPerm).toHaveValue('ask');
  await expect(app.locator('[data-row="newDefaultPermissions"] .psplit-perm-summary')).toContainText(/Codex:\s*Manual/);

  await defaultAgentSelect.selectOption('claude');
  await expect(app.locator('[data-row="newDefaultModel"]')).toBeVisible();
  await expect(app.locator('[data-row="newDefaultEffort"]')).toBeVisible();
  await expect(app.locator('[data-row="newDefaultAgent"] .sds')).toContainText('A new session starts with Claude');
  const newSessionPerm = app.locator('[data-row="newDefaultPermissions"] select');
  await expect(newSessionPerm).toBeVisible();
  await newSessionPerm.selectOption('auto');
  await expect(newSessionPerm).toHaveValue('auto');
  // Codex must still be 'ask', while Claude detail pane reflects 'auto'.
  await expect(codexPerm).toHaveValue('ask');
  await listbox.locator('[role="option"][data-agent="claude"]').click();
  await expect(detail.getByRole('combobox', { name: 'Permission · Claude' })).toHaveValue('auto');
  await listbox.locator('[role="option"][data-agent="codex"]').click();
  await expect(detail.getByRole('combobox', { name: 'Permission · Codex' })).toHaveValue('ask');

  await defaultAgentSelect.selectOption('');
  await expect(app.locator('[data-row="newDefaultModel"]')).toHaveCount(0);
  await expect(app.locator('[data-row="newDefaultEffort"]')).toHaveCount(0);
  await expect(app.locator('[data-row="newDefaultPermissions"] select')).toHaveCount(0);

  // 6. A failed check prints its text inside the detail pane.
  await detail.getByRole('button', { name: /Check/ }).first().click();
  await expect(detail.locator('[data-field="check-fail"]')).toBeVisible({ timeout: 15_000 });
  await expect(detail.locator('[data-field="check-fail"]')).toContainText(/Codex/);

  // 7. Selecting "+ Add agent" opens searchable Agent catalogue in the detail pane.
  await listbox.locator('[role="option"][data-agent="__add__"]').click();
  await expect(detail.locator('.psplit-dname')).toHaveText('Agent catalogue');
  const catSearch = detail.getByRole('searchbox', { name: 'Search agents' });
  await expect(catSearch).toBeVisible();
  await catSearch.fill('copilot');
  await expect(detail.locator('[data-tile="copilot"]')).toBeVisible();
  await catSearch.fill('');
  await detail.getByRole('button', { name: /Custom command/ }).click();
  await expect(detail.getByRole('textbox').first()).toBeVisible();

  // 8. Fixed-height split card keeps #s-accounts (New sessions + Agents split) <= 900px,
  // total page height bounded (header + #s-accounts + Environment and cache <= 1550px vs ~2700px pre-redesign;
  // #578 added the `providers.auto_update_idle` row inside .psplit, bringing measured scrollHeight to 1517px),
  // and strictly constant across agent selections.
  await listbox.locator('[role="option"][data-agent="claude"]').click();
  await expect(detail.locator('[data-agent-detail="claude"]')).toBeVisible();
  const measure = () =>
    app.evaluate(() => {
      const spage = document.querySelector<HTMLElement>(".settings[role='region'] .spage")!;
      const accounts = document.querySelector<HTMLElement>('#s-accounts')!;
      const split = document.querySelector<HTMLElement>('.psplit')!;
      const topCard = document.querySelector<HTMLElement>('section.env-cache-top > .scard')!;
      const bottomCard = document.querySelector<HTMLElement>('section.env-cache-bottom > .scard')!;
      return {
        spageScroll: spage.scrollHeight,
        accountsHeight: Math.round(accounts.getBoundingClientRect().height),
        splitHeight: Math.round(split.getBoundingClientRect().height),
        envCacheSeamGap: Math.round(bottomCard.getBoundingClientRect().top - topCard.getBoundingClientRect().bottom),
      };
    });
  const mClaude = await measure();
  expect(mClaude.splitHeight).toBeGreaterThanOrEqual(420);
  expect(mClaude.splitHeight).toBeLessThanOrEqual(560);
  expect(mClaude.accountsHeight).toBeLessThanOrEqual(900);
  expect(mClaude.spageScroll).toBeLessThanOrEqual(1550);
  expect(Math.abs(mClaude.envCacheSeamGap)).toBeLessThanOrEqual(1);

  await listbox.locator('[role="option"][data-agent="codex"]').click();
  await expect(detail.locator('[data-agent-detail="codex"]')).toBeVisible();
  const mCodex = await measure();
  expect(mCodex.accountsHeight).toBe(mClaude.accountsHeight);
  expect(mCodex.spageScroll).toBe(mClaude.spageScroll);

  // Block 3: Environment and cache merges cache timer and shell environment under one heading.
  await expect(app.locator('#h-cache-timer')).toHaveText('Environment and cache');
  await expect(app.locator('#h-shell-env')).toHaveCount(0);
  await expect(app.locator('section.env-cache-bottom')).toBeVisible();

  // Read-only permissions summary under New sessions omits disabled CLI agents.
  const permSummary = app.locator('[data-row="newDefaultPermissions"] .psplit-perm-summary');
  await expect(permSummary).toContainText('Claude');
  await expect(permSummary).toContainText('Codex');
  await detail.getByRole('switch', { name: 'Use Codex' }).click();
  await expect(permSummary).toContainText('Claude');
  await expect(permSummary).not.toContainText('Codex');
  await detail.getByRole('switch', { name: 'Use Codex' }).click();
});

test('providers_split_keyboard_and_narrow_back_button', async ({ app, core }) => {
  setupFourAgents(core);
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await openWindow(app);
  await openProviders(app);

  const listbox = app.locator('#s-accounts [role="listbox"]');
  await expect(listbox.locator('[role="option"]')).toHaveCount(5, { timeout: 15_000 });

  // Keyboard navigation in listbox: ArrowDown, End, Home.
  const claudeOpt = listbox.locator('[role="option"][data-agent="claude"]');
  await claudeOpt.focus();
  await app.keyboard.press('ArrowDown');
  await expect(listbox.locator('[role="option"][data-agent="codex"]')).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('#s-accounts .psplit-detail [data-agent-detail="codex"]')).toBeVisible();

  await app.keyboard.press('End');
  await expect(listbox.locator('[role="option"][data-agent="__add__"]')).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('#s-accounts .psplit-detail [data-agent-detail="__add__"]')).toBeVisible();

  await app.keyboard.press('Home');
  await expect(claudeOpt).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('#s-accounts .psplit-detail [data-agent-detail="claude"]')).toBeVisible();

  // Wide layout (> 700px): pressing Enter keeps focus in the listbox rather than jumping to the detail pane.
  await app.keyboard.press('Enter');
  await expect(claudeOpt).toBeFocused();

  // Narrow viewport (container <= 700px): Enter opens detail and focuses "‹ Agents" back button; activating back restores focus to the selected option.
  await app.setViewportSize({ width: 820, height: 900 });
  await expect(listbox).toBeVisible();
  await claudeOpt.focus();
  await app.keyboard.press('ArrowDown');
  const codexOpt = listbox.locator('[role="option"][data-agent="codex"]');
  await expect(codexOpt).toBeFocused();
  await app.keyboard.press('Enter');
  const backBtn = app.locator('#s-accounts .psplit-back');
  await expect(backBtn).toBeVisible();
  await expect(backBtn).toBeFocused();
  await expect(app.locator('#s-accounts .psplit-detail [data-agent-detail="codex"]')).toBeVisible();
  await app.keyboard.press('Enter');
  await expect(listbox).toBeVisible();
  await expect(codexOpt).toBeFocused();
});

test('providers_split_korean_locale: labels and split layout render cleanly in ko', async ({ app, core }) => {
  setupFourAgents(core);
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await app.addInitScript(() => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ language: 'ko' })));
  await app.goto('/');
  await expect(app.locator('.tab[data-tab]').first()).toBeVisible();
  await app.keyboard.press('Meta+Comma');
  await goPage(app, 'providers');
  await expect(app.locator('#s-accounts')).toBeVisible();

  const listbox = app.locator('#s-accounts [role="listbox"]');
  await expect(listbox.locator('[role="option"]')).toHaveCount(5, { timeout: 15_000 });
  await expect(app.locator('#h-new-sessions')).toHaveText('새 세션');
  await expect(app.locator('#h-cache-timer')).toHaveText('환경과 캐시');
  await expect(listbox.locator('[role="option"][data-agent="__add__"]')).toHaveAttribute('aria-label', '에이전트 추가');
  await listbox.locator('[role="option"][data-agent="codex"]').click();
  await expect(app.locator('#s-accounts [data-agent-detail="codex"] .psplit-sec-hd h3')).toHaveText(['계정', '모델', '권한', '버전', '명령']);
});
