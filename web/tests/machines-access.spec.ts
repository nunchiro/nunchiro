// Phase 3 PR 3: each machine's access ceiling (T3 Code's levels) as a pill on the row and a control in it; Full access
// asks once, in the row; project folders list and edit with `machine_set`; Connect, Diagnostics, Open terminal and
// Edit address sit under More.
import { expect, test } from './fixtures';
import { card, localProject, mockMachines, openPage, row, sets } from './machines-mock';

const level = (alias: string, app: Parameters<typeof card>[0]) => card(app, alias).getByRole('radiogroup', { name: `Access on ${alias}`, exact: true });

test('access_pill_and_control_send_machine_set', async ({ app }) => {
  const sent = await mockMachines(app, [row('macbook', 'up', { access: 'auto' })]);
  await openPage(app, 'SSH machines');
  const pill = card(app, 'macbook').locator('.machine-row .machine-access');
  await expect(pill).toHaveText('Auto');
  await card(app, 'macbook').locator('.machine-row').click();
  await expect(level('macbook', app).getByRole('radio', { name: 'Auto', exact: true })).toBeChecked();
  await level('macbook', app).locator('label', { hasText: 'Auto-accept edits' }).click();
  await expect(pill).toHaveText('Auto-accept edits');
  expect(sets(sent)).toEqual([{ op: 'machine_set', alias: 'macbook', access: 'auto-accept-edits' }]);
});

test('full_access_asks_once_in_the_row', async ({ app }) => {
  const sent = await mockMachines(app, [row('macbook', 'up', { access: 'auto' })]);
  await openPage(app, 'SSH machines');
  await card(app, 'macbook').locator('.machine-row').click();
  const ask = card(app, 'macbook').getByRole('group', { name: 'Full access', exact: true });
  await level('macbook', app).locator('label', { hasText: 'Full access' }).click();
  await expect(ask).toContainText('Folder trust and new commands still ask you.');
  expect(sets(sent)).toEqual([]);
  await ask.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(ask).toHaveCount(0);
  await expect(level('macbook', app).getByRole('radio', { name: 'Auto', exact: true })).toBeChecked();
  expect(sets(sent)).toEqual([]);
  await level('macbook', app).locator('label', { hasText: 'Full access' }).click();
  await ask.getByRole('button', { name: 'Allow Full access', exact: true }).click();
  await expect(card(app, 'macbook').locator('.machine-row .machine-access')).toHaveText('Full access');
  expect(sets(sent)).toEqual([{ op: 'machine_set', alias: 'macbook', access: 'full-access' }]);
  // Going down asks nothing.
  await level('macbook', app).locator('label', { hasText: 'Approval required' }).click();
  await expect(card(app, 'macbook').locator('.machine-row .machine-access')).toHaveText('Approval required');
  await expect(ask).toHaveCount(0);
  expect(sets(sent).at(-1)).toEqual({ op: 'machine_set', alias: 'macbook', access: 'approval-required' });
});

test('missing_access_reads_approval_required', async ({ app }) => {
  await mockMachines(app, [row('studio', 'down'), row('odd', 'down', { access: 'everything' })]);
  await openPage(app, 'SSH machines');
  await expect(card(app, 'studio').locator('.machine-row .machine-access')).toHaveText('Approval required');
  // A value that is no known level fails closed, as the core reads it.
  await expect(card(app, 'odd').locator('.machine-row .machine-access')).toHaveText('Approval required');
  await expect(card(app, 'studio').locator('.machine-row')).toContainText('Folders: 0');
  await card(app, 'studio').locator('.machine-row').click();
  await expect(level('studio', app).getByRole('radio', { name: 'Approval required', exact: true })).toBeChecked();
  await expect(card(app, 'studio')).toContainText('No project folders. A session there starts in a folder you type.');
});

test('folders_list_and_edit_send_machine_set', async ({ app, core }) => {
  const local = localProject(core);
  const sent = await mockMachines(app, [row('macbook', 'up', { projects: { [local]: '/srv/app' } })]);
  await openPage(app, 'SSH machines');
  await expect(card(app, 'macbook').locator('.machine-row')).toContainText('Folders: 1');
  await card(app, 'macbook').locator('.machine-row').click();
  const folders = card(app, 'macbook').getByRole('group', { name: 'Project folders', exact: true });
  await expect(folders.locator('li')).toHaveText('local → /srv/app');
  await folders.getByRole('button', { name: 'Edit folders', exact: true }).click();
  const field = folders.getByRole('textbox', { name: 'Folder on macbook for local', exact: true });
  await expect(field).toHaveValue('/srv/app');
  // A folder the core would refuse is caught here and sends nothing.
  await field.fill('srv/app/');
  await folders.getByRole('button', { name: 'Save folders', exact: true }).click();
  await expect(folders.getByRole('alert')).toContainText('Each folder is a full path on macbook');
  expect(sets(sent)).toEqual([]);
  await field.fill('/srv/app2');
  await folders.getByRole('button', { name: 'Save folders', exact: true }).click();
  await expect(folders.locator('li')).toHaveText('local → /srv/app2');
  expect(sets(sent)).toEqual([{ op: 'machine_set', alias: 'macbook', projects: { [local]: '/srv/app2' } }]);
  await folders.getByRole('button', { name: 'Edit folders', exact: true }).click();
  await folders.getByRole('button', { name: 'Remove the folder for local', exact: true }).click();
  await folders.getByRole('button', { name: 'Save folders', exact: true }).click();
  await expect(card(app, 'macbook').locator('.machine-row')).toContainText('Folders: 0');
  expect(sets(sent).at(-1)).toEqual({ op: 'machine_set', alias: 'macbook', projects: {} });
});

test('more_shows_connect_diagnostics_terminal_edit', async ({ app }) => {
  await mockMachines(app, [row('macbook', 'up'), row('studio', 'down')]);
  await openPage(app, 'SSH machines');
  for (const [alias, connect] of [['macbook', 'Reconnect'], ['studio', 'Connect']] as const) {
    const c = card(app, alias);
    await c.locator('.machine-row').click();
    const more = c.getByRole('button', { name: 'More', exact: true });
    await expect(more).toHaveAttribute('aria-expanded', 'false');
    for (const name of [connect, 'Diagnostics', 'Open terminal', 'Edit address']) await expect(c.getByRole('button', { name, exact: true })).toHaveCount(0);
    for (const name of ['Test', 'Remove']) await expect(c.getByRole('button', { name, exact: true })).toBeVisible();
    // New session here only while the machine is connected.
    await expect(c.getByRole('button', { name: 'New session here', exact: true })).toHaveCount(alias === 'macbook' ? 1 : 0);
    await more.click();
    await expect(more).toHaveAttribute('aria-expanded', 'true');
    for (const name of [connect, 'Diagnostics', 'Open terminal', 'Edit address']) await expect(c.getByRole('button', { name, exact: true })).toBeVisible();
  }
});
