// Phase 3 PR 2: the provider rows of Settings > Accounts & Models > Providers. Each row opens in place; its head gets the picked
// account's usage line, the open row a "Use as default for new sessions" button, and "Add an agent" is the last row, open by
// default and closable. Real core, fake agents on its PATH; nothing here signs in anywhere.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { openRow } from './accounts-rows';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const iso = (daysAgo: number) => new Date(Date.now() - daysAgo * 86_400_000).toISOString();
const feature = (app: Page, key: string) => app.evaluate((k) => JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}').features?.[k], key);
async function providers(app: Page) {
  await openSettings(app);
  await goPage(app, 'Providers');
  await expect(app.locator('.settings button.sfoldhd[aria-current="page"] .sfoldtt')).toHaveText('Providers');
}
function fakes(core: Core) {
  for (const name of ['claude', 'codex']) fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
}
function approvedAcme(core: Core) {
  fs.writeFileSync(agentsToml(core), tomlEntry('acme', fakeAcp(core, 'acme', 'acme 0.9.1')));
  ownerOk(core, { op: 'acp_agent_grant', name: 'acme', hash: ownerOk(core, { op: 'acp_agent_status', name: 'acme' }).view.hash });
}

test('row_head_shows_the_picked_accounts_usage_line: Codex shows its session and weekly limits under its head, Claude (no limits) nothing', async ({ app, core }) => {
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
  const line = app.locator('#s-accounts [data-usage="codex"]');
  await expect(line).toContainText('Session (5 hours) · 25% used');
  await expect(line).toContainText('Weekly · 60% used');
  await expect(app.locator('#s-accounts [data-usage="claude"]')).toHaveCount(0);
});

test('use_as_default_sets_the_provider_and_hides_itself', async ({ app, core }) => {
  fakes(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await openRow(app, 'Codex');
  const codex = app.locator('#s-accounts .acct-agent[data-agent="codex"]');
  const use = codex.getByRole('button', { name: 'Use as default for new sessions' });
  await use.click();
  expect(await feature(app, 'onboarding.default_agent')).toBe('codex');
  await expect(use).toHaveCount(0);
  await expect(app.getByRole('radiogroup', { name: 'Default agent' }).getByRole('radio', { checked: true }).locator('.pk3-l')).toHaveText('Codex');
  await openRow(app, 'Claude');
  await expect(app.locator('#s-accounts .acct-agent[data-agent="claude"]').getByRole('button', { name: 'Use as default for new sessions' })).toBeVisible();
});

test('add_an_agent_row_is_open_and_keeps_tiles_custom_form_and_steps', async ({ app, core }) => {
  fakes(core);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  const add = app.locator('#s-accounts .prv-sec', { has: app.getByRole('heading', { name: 'Add an agent' }) });
  await expect(add.locator('.prv-pick')).not.toHaveCount(0);
  // A listed agent's tile opens its four steps; Custom opens the form.
  await add.locator('[data-tile="copilot"]').click();
  for (const step of ['Install', 'Approve', 'Sign in', 'Test']) await expect(add.locator('[data-field="acp-steps"]')).toContainText(step);
  await add.getByRole('button', { name: 'Enter manually' }).click();
  await expect(add.locator('[data-field="acp-steps"]')).toHaveCount(0);
  await expect(add.getByRole('textbox').first()).toBeVisible();
  // It closes, and the page action opens it again.
  await add.getByRole('button', { name: 'Show or hide the add-an-agent tiles' }).click();
  await expect(add.locator('.prv-pick')).toHaveCount(0);
  await app.getByRole('button', { name: 'Add an agent' }).first().click();
  await expect(add.locator('.prv-pick')).not.toHaveCount(0);
  // The agents.toml row stays last.
  await expect(app.locator('#s-accounts .prv-sec').last()).toContainText('agents.toml');
});

test('every_block_of_an_open_row_is_present_in_order: Claude, Codex, an approved ACP agent and the pinned Antigravity', async ({ app, core }) => {
  fakes(core);
  approvedAcme(core);
  ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: ['acme'], model: null, effort: null, resume: null } }); // lists its models
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  const heads = (agent: string) => app.locator(`#s-accounts .acct-agent[data-agent="${agent}"] .prv-bh`);
  for (const agent of ['Claude', 'Codex']) {
    await openRow(app, agent);
    await expect(heads(agent.toLowerCase())).toHaveText(['Connection & sign-in', /^Accounts/, /^Models/, /^New session defaults/, 'Advanced']);
  }
  await openRow(app, 'acme');
  await expect(heads('acme')).toHaveText(['Connection & sign-in', /^Models/, 'New session defaults', 'Advanced']);
  await openRow(app, 'antigravity');
  await expect(heads('antigravity').first()).toHaveText('Connection & sign-in');
  await expect(heads('antigravity').last()).toHaveText('Advanced');
});

test('an_unapproved_agent_row_has_no_use_as_default_button', async ({ app, core }) => {
  fakes(core);
  fakeAcp(core, 'agy', 'agy 1.0'); // found, not approved
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await providers(app);
  await openRow(app, 'antigravity');
  await expect(app.locator('#s-accounts .acct-agent[data-agent="antigravity"] .prv-body')).toBeVisible();
  await expect(app.getByRole('button', { name: 'Use as default for new sessions' })).toHaveCount(0);
});
