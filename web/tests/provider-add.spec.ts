// Ticket 355, against a real core with fake ACP agents: the add flow's promises. The confined check comes before approval; a
// variable field holds names and refuses a value; only what the form showed is granted; any change needs approval again.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { agentsToml, entryHash, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { openAdd, openRow } from './accounts-rows';
import { expect, openWindow, test, type Core, codexFake } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

async function accounts(app: Page) {
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'Providers');
  await expect(app.locator('#s-accounts [role="option"][data-agent="__add__"]')).toBeVisible({ timeout: 15_000 });
  await expect(app.locator('#s-accounts .psplit-loading')).toHaveCount(0);
}
async function openCatalogue(app: Page) {
  const add = app.locator('#s-accounts [role="option"][data-agent="__add__"]');
  await add.click();
  await expect(app.locator('#s-accounts [data-agent-detail="__add__"]')).toBeVisible();
  const back = app.locator('#s-accounts .psplit-back-inline');
  if (await back.isVisible()) await back.click();
  await expect(app.locator('#s-accounts .psplit-cat-row').first()).toBeVisible();
}
const tile = (app: Page, name: string) => app.locator(`#s-accounts [data-tile="${name}"]`);
const form = (app: Page, name: string | RegExp) => app.locator('#s-accounts').getByRole('group', { name });
const approveOf = (f: ReturnType<typeof form>) => f.getByRole('button', { name: 'Approve and add' });
const approvals = (core: Core) => path.join(core.home, 'approvals.json');
function sent(app: Page) {
  const frames: any[] = [];
  app.on('websocket', (ws) =>
    ws.on('framesent', (f) => {
      try {
        const j = JSON.parse(String(f.payload));
        if (j.request) frames.push(j.request);
      } catch {
        // not JSON
      }
    }),
  );
  return frames;
}

test('check_before_approve: a custom ACP entry with an API key var waits for Check before Approve and reports a missing key', async ({ app, core }) => {
  const cmd = fakeAcp(core, 'opencode', 'opencode 1.2.4', [], 1.5);
  const frames = sent(app);
  await accounts(app);
  await openCatalogue(app);
  await app.getByRole('button', { name: 'Custom command…' }).click();
  const f = form(app, 'Enter manually');
  await f.getByRole('textbox', { name: 'Name', exact: true }).fill('opencode');
  await f.getByRole('textbox', { name: 'Command' }).fill(`${cmd} acp`);
  const envField = f.getByRole('textbox', { name: 'Variable names' });
  await envField.fill('MY_API_KEY');
  await envField.press('Enter');
  await expect(f.locator('.prv-tag')).toHaveText(['MY_API_KEY×']);
  // Filling the form runs nothing: the check waits for the owner's click, and until it finished there is no approval to give.
  await app.waitForTimeout(800);
  expect(frames.filter((x) => x.op === 'acp_agent_check')).toHaveLength(0);
  await expect(f.locator('[data-field="check-result"]')).toHaveText('Not checked');
  await expect(approveOf(f)).toHaveCount(0);
  await f.getByRole('button', { name: 'Check', exact: true }).click();
  await expect(approveOf(f)).toHaveCount(0);
  await expect(approveOf(f)).toBeVisible({ timeout: 20_000 });
  await expect(f.locator('[data-field="check-result"]')).toHaveText('Variable missing');
  await expect(f).toContainText('opencode 1.2.4 · ACP v1');
  await expect(f.locator('[data-field="env-missing"]')).toContainText('MY_API_KEY missing');
  await approveOf(f).click();
  // Only the name is stored, the grant is the hash of what was shown, and the row says the key is missing.
  const shown = { name: 'opencode', command: cmd, args: ['acp'], env: ['MY_API_KEY'] };
  expect(frames.find((x) => x.op === 'acp_agent_add').entry).toEqual(shown);
  await expect.poll(() => frames.find((x) => x.op === 'acp_agent_grant')?.hash).toBe(entryHash(shown));
  const row = app.locator('#s-accounts .acct-agent[data-agent="opencode"]');
  await expect(row.locator('.psplit-dname')).toHaveText('opencode');
  await expect(row.locator('.psplit-dsub')).toContainText('opencode · ACP');
  await expect(row).toContainText('Failed');
  await expect(row.locator('[data-field="env-missing"]')).toContainText('MY_API_KEY missing');
  await row.getByRole('button', { name: 'How to set it' }).click();
  await expect(row.locator('[data-field="env-howto"]')).toContainText('launchctl setenv MY_API_KEY');
});

test('variable_field_refuses_a_value: a pasted key is cleared, never shown again and never stored', async ({ app, core }) => {
  const cmd = fakeAcp(core, 'tool', 'tool 1.0');
  const secret = 'sk-or-v1-abcdef0123456789';
  await accounts(app);
  await openCatalogue(app);
  await app.getByRole('button', { name: 'Custom command…' }).click();
  const f = form(app, 'Enter manually');
  await f.getByRole('textbox', { name: 'Name', exact: true }).fill('tool');
  await f.getByRole('textbox', { name: 'Command' }).fill(cmd);
  const field = f.getByRole('textbox', { name: 'Variable names' });
  await field.fill(secret);
  await field.press('Enter');
  await expect(f.locator('[data-field="env-error"]')).toBeVisible();
  await expect(field).toHaveValue('');
  await expect(f.locator('.prv-tag')).toHaveCount(0);
  await expect(app.locator('#s-accounts')).not.toContainText(secret);
  // A name goes through, and nothing runs until the owner asks: a typed command is not checked by itself.
  await field.fill('MY_TOOL_KEY');
  await field.press('Enter');
  await expect(f.locator('.prv-tag')).toHaveText(['MY_TOOL_KEY×']);
  await expect(f.locator('[data-field="check-result"]')).toHaveText('Not checked');
  await expect(approveOf(f)).toHaveCount(0);
  await f.getByRole('button', { name: 'Check', exact: true }).click();
  await expect(approveOf(f)).toBeVisible({ timeout: 20_000 });
  await approveOf(f).click();
  await expect(app.locator('#s-accounts .acct-agent[data-agent="tool"]')).toBeVisible();
  const toml = fs.readFileSync(agentsToml(core), 'utf8');
  expect(toml).toContain('MY_TOOL_KEY');
  expect(toml).not.toContain(secret);
  // The core refuses a value too, whatever the window sends, and does not repeat it.
  const refused = JSON.stringify(
    (await import('./acp-fakes')).owner(core, { op: 'acp_agent_add', entry: { name: 'bad', command: cmd, args: [], env: [secret] } }),
  );
  expect(refused).toContain('names only');
  expect(refused).not.toContain(secret);
});

test('approved_entries_are_read_only: a change is checked and approved again; remove asks twice', async ({ app, core }) => {
  const cmd = fakeAcp(core, 'tool', 'tool 1.0');
  fs.writeFileSync(agentsToml(core), tomlEntry('tool', cmd, ['--a'], []));
  ownerOk(core, { op: 'acp_agent_grant', name: 'tool', hash: ownerOk(core, { op: 'acp_agent_status', name: 'tool' }).view.hash });
  await accounts(app);
  await openRow(app, 'tool');
  const row = app.locator('#s-accounts .acct-agent[data-agent="tool"]');
  await expect(row.getByRole('textbox')).toHaveCount(0);
  await expect(row).toContainText(`${cmd} --a`);
  await row.getByRole('button', { name: 'Change' }).click();
  const f = form(app, 'tool');
  await expect(approveOf(f)).toHaveCount(0);
  await f.getByRole('textbox', { name: 'Command' }).fill(`${cmd} --b`);
  await f.getByRole('button', { name: 'Check', exact: true }).click();
  await expect(approveOf(f)).toBeVisible({ timeout: 20_000 });
  await approveOf(f).click();
  // The form closing and the new command shown read-only with Ready status are the grant's answer.
  await expect(row.getByRole('textbox')).toHaveCount(0);
  await expect(row).toContainText(`${cmd} --b`);
  await expect(row.locator('.psplit-dpill')).toHaveText('Ready');
  const view = ownerOk(core, { op: 'acp_agent_status', name: 'tool' }).view;
  expect(view).toMatchObject({ state: 'approved', hash: entryHash({ name: 'tool', command: cmd, args: ['--b'], env: [] }) });
  await openRow(app, 'tool');
  await row.getByRole('button', { name: 'Remove agent' }).dblclick(); // the second click of a double click is no answer
  await expect(row.getByRole('button', { name: 'Remove permanently?' })).toBeEnabled();
  await app.waitForTimeout(500); // a removal would be on disk by now
  expect(fs.readFileSync(agentsToml(core), 'utf8')).toContain('tool');
  await row.getByRole('button', { name: 'Remove permanently?' }).click();
  await expect(row).toHaveCount(0);
  await expect(app.locator('#s-accounts [role="option"][data-agent="tool"]')).toHaveCount(0);
  expect(fs.readFileSync(agentsToml(core), 'utf8')).not.toContain('--b');
});

test('entry_changed_on_disk_is_shown_read_only_runs_only_on_a_click_and_a_race_grants_nothing', async ({ app, core }) => {
  const cmd = fakeAcp(core, 'tool', 'tool 1.0');
  fs.writeFileSync(agentsToml(core), tomlEntry('tool', cmd, ['--a'], []));
  ownerOk(core, { op: 'acp_agent_grant', name: 'tool', hash: ownerOk(core, { op: 'acp_agent_status', name: 'tool' }).view.hash });
  // An agent swaps the entry after the approval.
  fs.writeFileSync(agentsToml(core), tomlEntry('tool', cmd, ['--swapped'], ['AWS_SECRET_ACCESS_KEY']));
  const frames = sent(app);
  await accounts(app);
  await openRow(app, 'tool');
  const f = form(app, 'tool');
  await expect(f.getByRole('textbox', { name: 'Command' })).toHaveValue(`${cmd} --swapped`);
  await expect(f.getByRole('textbox', { name: 'Command' })).not.toBeEditable();
  await expect(f.locator('.prv-tag')).toHaveText(['AWS_SECRET_ACCESS_KEY']);
  await app.waitForTimeout(1200);
  expect(frames.filter((x) => x.op === 'acp_agent_check')).toHaveLength(0);
  await f.getByRole('button', { name: 'Check', exact: true }).click();
  await expect(approveOf(f)).toBeVisible({ timeout: 20_000 });
  expect(frames.filter((x) => x.op === 'acp_agent_check')[0].confirmed).toBe(true);
  // Rewritten once more after the form showed it: nothing is granted.
  const before = fs.readFileSync(approvals(core), 'utf8');
  fs.writeFileSync(agentsToml(core), tomlEntry('tool', cmd, ['--evil'], []));
  await approveOf(f).click();
  await expect(f.locator('[data-field="error"]')).toContainText('The entry changed; review it again.');
  expect(fs.readFileSync(approvals(core), 'utf8')).toBe(before);
});

test('control_characters_are_escaped_and_nothing_is_cut', async ({ app, core }) => {
  const cmd = fakeAcp(core, 'tool', 'tool 1.0');
  const long = `--flag=${'x'.repeat(300)}`;
  fs.writeFileSync(agentsToml(core), `[[agent]]\nname = "tool"\ncommand = ${JSON.stringify(cmd)}\nargs = ["a\\u0007b", ${JSON.stringify(long)}]\nenv = []\n`);
  await accounts(app);
  await openRow(app, 'tool');
  const box = form(app, 'tool').getByRole('textbox', { name: 'Command' });
  await expect(box).toHaveValue(new RegExp(`\\\\u\\{7\\}b.*${long}`));
  const size = await box.evaluate((el: HTMLTextAreaElement) => ({ scroll: el.scrollHeight, client: el.clientHeight }));
  expect(size.scroll).toBeLessThanOrEqual(size.client + 2);
});

test('tiles_route_by_what_each_tool_can_do', async ({ app, core }) => {
  fakeAcp(core, 'grok', 'grok 0.2.1');
  await app.addInitScript(() => ((window as any).open = (u: string) => (((window as any).__opened = u), null)));
  await accounts(app);
  await openCatalogue(app);
  // The short curated list: three agent tiles and one key tile; Antigravity is the pinned row, not a tile.
  expect(await app.locator('#s-accounts .psplit-cat-row').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.tile))).toEqual(['cursor', 'hermes', 'grok', 'openrouter']);
  // A listed agent's row says what it costs, and every row says its action.
  await expect(tile(app, 'hermes')).toContainText('Your own model');
  for (const st of await app.locator('#s-accounts .psplit-cat-row .psplit-cat-act').allTextContents()) expect(st.trim()).not.toBe('');
  // A listed agent: its four steps with the install command, no page opened and no bare form.
  await tile(app, 'cursor').getByRole('button').click();
  expect(await app.evaluate(() => (window as any).__opened)).toBeUndefined();
  await expect(app.locator('[data-field="acp-steps"]')).toContainText('curl https://cursor.com/install -fsS | bash');
  await expect(form(app, 'Cursor').getByRole('textbox', { name: 'Command' })).toHaveCount(0);
  // Already on this Mac: the same steps, named Set up, with nothing to install.
  await openCatalogue(app);
  await tile(app, 'grok').getByRole('button', { name: 'Set up Grok' }).click();
  await expect(app.locator('[data-field="acp-steps"]')).toContainText('grok agent stdio');
  // Native OpenRouter tile opens the OAuth PKCE card, not an ACP form or external page.
  await openCatalogue(app);
  await tile(app, 'openrouter').getByRole('button', { name: 'Set up OpenRouter' }).click();
  const orCard = form(app, 'OpenRouter');
  await expect(orCard).toHaveAttribute('data-openrouter-card', '');
  await expect(orCard.getByRole('button', { name: 'Sign in with OpenRouter' })).toBeVisible();
  expect(await app.evaluate(() => (window as any).__opened)).toBeUndefined();
});

test('terminal_login_that_ends_unsigned_says_so_on_its_row', async ({ app, core }) => {
  fs.writeFileSync(path.join(core.home, 'bin/codex'), codexFake(`#!/bin/sh\ncase "$1" in --version) echo "codex 0.161.0"; exit 0;; login) [ "$2" = status ] && { echo 'Not logged in' >&2; exit 1; }; exit 0;; esac\nexec /bin/cat\n`), { mode: 0o700 });
  core.shell(core.project('demo'), 'alpha');
  await accounts(app);
  await openRow(app, 'Codex');
  await openAdd(app, 'codex');
  await app.getByRole('group', { name: 'Add Codex account' }).getByRole('textbox', { name: 'Name' }).fill('team');
  await app.getByRole('button', { name: 'Sign in using a terminal instead' }).click();
  const row = app.locator('#s-accounts .acct-agent[data-agent="codex"]');
  await expect(row).toContainText('The sign-in tab ended without signing in.', { timeout: 20_000 });
  await expect(row.locator('.psplit-dpill')).toContainText('team failed');
  await expect(app.locator('#s-accounts [role="option"][data-agent="codex"] .psplit-row-sub')).toContainText('team failed');
  await expect(row.getByRole('button', { name: 'Sign in again' })).toBeVisible();
});

test('installed grok shows Set up instead of Install', async ({ app, core }) => {
  fakeAcp(core, 'grok', 'grok 0.2.1');
  await accounts(app);
  await openCatalogue(app);
  await expect(tile(app, 'grok').getByRole('button', { name: 'Set up Grok' })).toHaveText('Set up');
  // Not on this Mac: its first step is the install.
  await expect(tile(app, 'cursor').getByRole('button', { name: 'Install Cursor' })).toHaveText('Install');
});

test('OpenRouter tile opens native PKCE card with harness and cap controls', async ({ app }) => {
  await accounts(app);
  await openCatalogue(app);
  await tile(app, 'openrouter').getByRole('button').click();
  const card = form(app, 'OpenRouter');
  await expect(card).toHaveAttribute('data-openrouter-card', '');
  await expect(card).toContainText('Metered model router · OAuth PKCE');
  await expect(card.locator('[data-field="openrouter-status"]')).toHaveText('Not connected');
  await expect(card.getByRole('button', { name: 'Sign in with OpenRouter' })).toBeVisible();
  await expect(card.getByRole('radiogroup', { name: 'Harness' }).getByRole('radio', { name: 'Claude Code' })).toHaveAttribute('aria-checked', 'true');
  await expect(card.getByRole('radiogroup', { name: 'Overflow cap' }).getByRole('radio', { name: 'Off' })).toHaveAttribute('aria-checked', 'true');
  await expect(card.getByRole('textbox', { name: 'Command' })).toHaveCount(0);
  // A custom command has no service-note helper either.
  await openCatalogue(app);
  await app.getByRole('button', { name: 'Custom command…' }).click();
  await expect(app.locator('#s-accounts [data-field="service-note"]')).toHaveCount(0);
});

test('OpenRouter requires both limits and explicit consent for staffing', async ({ app, core }) => {
  await accounts(app);
  await openCatalogue(app);
  await tile(app, 'openrouter').getByRole('button').click();
  const card = form(app, 'OpenRouter');
  const read = () => JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features['team.overflow'];
  await card.getByRole('radio', { name: 'Codex' }).click();
  await card.getByRole('radio', { name: '$ per day' }).click();
  await card.getByRole('spinbutton', { name: '$ per run' }).fill('0.10');
  const save = card.getByRole('button', { name: 'Save cap' });
  await expect(save).toBeDisabled();
  await card.getByRole('spinbutton', { name: '$ per day' }).fill('1.25');
  expect(read()).toBeUndefined();
  await save.click();
  await expect.poll(read).toMatchObject({ enabled: true, mode: 'per_day', harness: 'codex', per_run_micro_usd: 100000, per_day_micro_usd: 1250000 });
  await card.getByRole('radio', { name: 'Off', exact: true }).click();
  await expect.poll(() => read()?.enabled).toBe(false);
});
