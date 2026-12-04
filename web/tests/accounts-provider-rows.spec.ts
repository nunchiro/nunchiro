// Phase 3 PR 2 & PR 1A Commit 6 (§4.10): the Providers split card (left listbox + right detail pane),
// account usage chips inside detail, Default tag sync with New sessions, Agent catalogue with steps/custom form,
// and detail section order for Claude, Codex, approved ACP and pinned Antigravity.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const iso = (daysAgo: number) => new Date(Date.now() - daysAgo * 86_400_000).toISOString();
const feature = (app: Page, key: string) => app.evaluate((k) => JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}').features?.[k], key);
async function providers(app: Page) {
  await openSettings(app);
  await goPage(app, 'Providers');
  await expect(app.locator('.settings .phd h1')).toHaveText('Providers');
}
const selectAgent = (app: Page, id: string) => app.locator(`#s-accounts [role="listbox"] [role="option"][data-agent="${id}"]`).click();
function fakes(core: Core) {
  for (const name of ['claude', 'codex']) fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
}
function approvedAcme(core: Core) {
  fs.writeFileSync(agentsToml(core), tomlEntry('acme', fakeAcp(core, 'acme', 'acme 0.9.1')));
  ownerOk(core, { op: 'acp_agent_grant', name: 'acme', hash: ownerOk(core, { op: 'acp_agent_status', name: 'acme' }).view.hash });
}

test('detail_shows_the_picked_accounts_usage_chips: Codex shows its session and weekly limits in its Accounts section, Claude nothing', async ({ app, core }) => {
  const resets = Math.floor(Date.now() / 1000) + 3 * 3600;
  const file = path.join(core.home, 'codex-home/sessions/2026/10/24/rollout-1.jsonl');
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(
    file,
    JSON.stringify({
      timestamp: iso(0),
      type: 'event_msg',
      payload: { type: 'token_count', info: { total_token_usage: { total_tokens: 1200 }, last_token_usage: { input_tokens: 1200, output_tokens: 0 } }, rate_limits: { primary: { used_percent: 25, window_minutes: 300, resets_at: resets }, secondary: { used_percent: 60, window_minutes: 10080, resets_at: resets + 86_400 } } },
    }) + '\n',
  );
  fakes(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await selectAgent(app, 'codex');
  const codexAcct = app.locator('#s-accounts [data-agent-detail="codex"] .acct-card').first();
  await expect(codexAcct).toContainText('Session (5 hours) · 25% used');
  await expect(codexAcct).toContainText('Weekly · 60% used');
  await selectAgent(app, 'claude');
  await expect(app.locator('#s-accounts [data-agent-detail="claude"] .acct-chip.lim')).toHaveCount(0);
});

test('default_agent_select_marks_listbox_row_with_default_tag', async ({ app, core }) => {
  fakes(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  const select = app.locator('[data-row="newDefaultAgent"] select');
  await select.selectOption('codex');
  expect(await feature(app, 'onboarding.default_agent')).toBe('codex');
  await expect(app.locator('#s-accounts [role="option"][data-agent="codex"] .psplit-tag')).toHaveText('Default');
  await expect(app.locator('#s-accounts [role="option"][data-agent="claude"] .psplit-tag')).toHaveCount(0);
});

test('add_agent_opens_catalogue_with_steps_custom_form_and_agents_toml_footer', async ({ app, core }) => {
  fakes(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await selectAgent(app, '__add__');
  const detail = app.locator('#s-accounts .psplit-detail');
  await expect(detail.locator('.psplit-dname')).toHaveText('Agent catalogue');
  // A listed agent opens its four steps; Enter manually opens the form.
  await detail.locator('[data-tile="copilot"] > .psplit-cat-act > button.btn').click();
  for (const step of ['Install', 'Approve', 'Sign in', 'Test']) await expect(detail.locator('[data-field="acp-steps"]')).toContainText(step);
  await detail.getByRole('button', { name: 'Enter manually' }).click();
  await expect(detail.locator('[data-field="acp-steps"]')).toHaveCount(0);
  await expect(detail.getByRole('textbox').first()).toBeVisible();
  // Returning to catalogue and opening Custom command.
  await detail.locator('.psplit-back-inline').click();
  await detail.getByRole('button', { name: /Custom command/ }).click();
  await expect(detail.getByRole('textbox').first()).toBeVisible();
  // The agents.toml slim footer stays at the bottom of the Agents card.
  await expect(app.locator('#s-accounts [data-row="agentsFile"]')).toContainText('agents.toml');
});

test('every_section_of_a_detail_pane_is_present_in_order: Claude, Codex, an approved ACP agent and pinned Antigravity', async ({ app, core }) => {
  fakes(core);
  approvedAcme(core);
  ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: ['acme'], model: null, effort: null, resume: null } }); // lists its models
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  const heads = (agent: string) => app.locator(`#s-accounts [data-agent-detail="${agent}"] .psplit-sec-hd h3`);

  await selectAgent(app, 'claude');
  await expect(heads('claude')).toHaveText(['Accounts', 'Models', 'Permission', 'Version', 'Command']);

  await selectAgent(app, 'codex');
  await expect(heads('codex')).toHaveText(['Accounts', 'Models', 'Permission', 'Version', 'Limit resets', 'Command']);

  await selectAgent(app, 'acme');
  await expect(heads('acme')).toHaveText(['Sign in', 'Try', 'Models', 'Version', 'Command']);

  await selectAgent(app, 'antigravity');
  await expect(heads('antigravity').first()).toHaveText('Sign in');
  await expect(heads('antigravity').last()).toHaveText('Command');
});

test('an_unapproved_agent_is_not_offered_in_default_agent_select', async ({ app, core }) => {
  fakes(core);
  fakeAcp(core, 'agy', 'agy 1.0'); // found, not approved
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await selectAgent(app, 'antigravity');
  await expect(app.locator('#s-accounts [data-agent-detail="antigravity"]')).toBeVisible();
  await expect(app.locator('[data-row="newDefaultAgent"] select option[value="acp:antigravity"]')).toHaveCount(0);
});
