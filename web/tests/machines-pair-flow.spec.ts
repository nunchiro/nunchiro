// Phase 3 PR 3: Pair a machine in 4 steps (Address, Verify, Access, Project folders). Test is optional; a pasted link
// whose host key differs stops at Verify; access and folders go with `machine_set` after `add_machine`, and a refused
// `machine_set` leaves the machine at Approval required with a Retry. Back and Esc keep or drop the typed values.
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { accessChip, card, localProject, mockMachines, openPage, openPairForm, sets } from './machines-mock';

const form = (app: Page) => app.locator('form.machine-add');
const host = (app: Page) => form(app).getByRole('combobox', { name: 'Host', exact: true });
const step = (app: Page) => form(app).locator('[aria-current="step"]');
const press = (app: Page, name: string) => form(app).getByRole('button', { name, exact: true }).click();
// The pair form opens from Link a machine > Other address…; Esc gives focus back to Link a machine.
const pairButton = (app: Page) => app.getByRole('button', { name: 'Link a machine', exact: true });

test('four_steps_pair_with_add_then_machine_set', async ({ app, core }) => {
  const local = localProject(core);
  const sent = await mockMachines(app, []);
  await openPage(app, 'SSH machines');
  await openPairForm(app);
  await expect(step(app)).toHaveText('1. Address');
  await host(app).fill('mini');
  await press(app, 'Continue');
  await expect(step(app)).toHaveText('2. Verify');
  await expect(form(app)).toContainText('ssh mini');
  await press(app, 'Continue');
  await expect(step(app)).toHaveText('3. Access');
  await expect(form(app).getByRole('radio', { name: /^Manual · Recommended/ })).toBeChecked();
  await form(app).locator('label', { hasText: 'Full access' }).click();
  await expect(form(app)).toContainText('Folder trust questions and new-command approvals stay yours');
  await press(app, 'Continue');
  await expect(step(app)).toHaveText('4. Project folders');
  await press(app, 'Add a folder');
  await form(app).getByRole('textbox', { name: 'Folder on mini for local', exact: true }).fill('/srv/app');
  await press(app, 'Pair machine');
  await expect(form(app)).toHaveCount(0);
  await expect(accessChip(app, 'mini')).toHaveText('Full access');
  const ops = sent.filter((r) => r.op === 'add_machine' || r.op === 'machine_set');
  expect(ops).toEqual([{ op: 'add_machine', alias: 'mini', host: 'mini' }, { op: 'machine_set', alias: 'mini', access: 'full-access', projects: { [local]: '/srv/app' } }]);
});

test('continue_works_without_a_test', async ({ app }) => {
  const sent = await mockMachines(app, []);
  await openPage(app, 'SSH machines');
  await openPairForm(app);
  await host(app).fill('mini');
  for (let i = 0; i < 3; i++) await press(app, 'Continue');
  await press(app, 'Pair machine');
  await expect(app.locator('[data-machine-node="mini"]')).toBeVisible();
  expect(sent.map((r) => r.op)).not.toContain('machine_probe');
  expect(sent.filter((r) => r.op === 'add_machine')).toHaveLength(1);
  // The default with no folders is what the core already has: no `machine_set`.
  expect(sets(sent)).toEqual([]);
});

test('a_link_host_key_mismatch_blocks_continue', async ({ app }) => {
  const KEY = 'SHA256:abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQ';
  const LIVE = 'SHA256:ZYXWVUTSRQPONMLKJIHGFEDCBAzyxwvutsrqponmlkj';
  const sent = await mockMachines(app, [], { trust: { type: 'machine_trust', live: LIVE, trusted: false, error: null } });
  await openPage(app, 'SSH machines');
  await openPairForm(app);
  await press(app, 'Paste link');
  await form(app).getByRole('textbox', { name: 'Share link', exact: true }).fill(`nunchiro-machine:v1?host=studio.local&user=ada&port=2222&hostkey=${KEY}&label=studio`);
  await press(app, 'Continue');
  await press(app, 'Test');
  await expect(form(app).getByRole('alert')).toContainText('Not trusted');
  await expect(form(app).getByRole('button', { name: 'Continue', exact: true })).toBeDisabled();
  await form(app).evaluate((f: HTMLFormElement) => f.requestSubmit());
  await expect(step(app)).toHaveText('2. Verify');
  expect(sent.map((r) => r.op)).not.toContain('add_machine');
});

test('a_failed_machine_set_leaves_approval_required_and_offers_retry', async ({ app }) => {
  const sent = await mockMachines(app, [], { refuseSet: 1 });
  await openPage(app, 'SSH machines');
  await openPairForm(app);
  await host(app).fill('mini');
  await press(app, 'Continue');
  await press(app, 'Continue');
  await form(app).locator('label', { hasText: 'Accept edits' }).click();
  await press(app, 'Continue');
  await press(app, 'Pair machine');
  await expect(form(app)).toHaveCount(0);
  const failed = card(app, 'mini').locator('.machine-setfail');
  await expect(failed).toContainText('mini is paired at Manual with no project folders');
  await expect(accessChip(app, 'mini')).toHaveText('Manual');
  await failed.getByRole('button', { name: 'Retry', exact: true }).click();
  await expect(failed).toHaveCount(0);
  await expect(accessChip(app, 'mini')).toHaveText('Accept edits');
  expect(sets(sent)).toEqual([
    { op: 'machine_set', alias: 'mini', access: 'auto-accept-edits', projects: {} },
    { op: 'machine_set', alias: 'mini', access: 'auto-accept-edits', projects: {} },
  ]);
});

test('esc_and_back_keep_typed_values', async ({ app }) => {
  const sent = await mockMachines(app, []);
  await openPage(app, 'SSH machines');
  await openPairForm(app);
  await host(app).fill('mini');
  await press(app, 'User and port (optional)');
  await form(app).getByRole('textbox', { name: 'User', exact: true }).fill('me');
  await form(app).getByRole('textbox', { name: 'Port', exact: true }).fill('2222');
  await press(app, 'Continue');
  await press(app, 'Continue');
  await form(app).locator('label', { hasText: 'Accept edits' }).click();
  await press(app, 'Continue');
  for (let i = 0; i < 3; i++) await press(app, 'Back');
  await expect(step(app)).toHaveText('1. Address');
  await expect(host(app)).toHaveValue('mini');
  await expect(form(app).getByRole('textbox', { name: 'User', exact: true })).toHaveValue('me');
  await expect(form(app).getByRole('textbox', { name: 'Port', exact: true })).toHaveValue('2222');
  await press(app, 'Continue');
  await press(app, 'Continue');
  await expect(form(app).getByRole('radio', { name: /^Accept edits/ })).toBeChecked();
  await app.keyboard.press('Escape');
  await expect(form(app)).toHaveCount(0);
  await expect(pairButton(app)).toBeFocused();
  expect(sent.map((r) => r.op)).not.toContain('add_machine');
  await openPairForm(app);
  await expect(host(app)).toHaveValue('');
});
