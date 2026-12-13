// Phase 3 PR 3, moved by the Machines map: each machine's access level is the text chip on its map arrow and is changed
// in the Link dialog (one clean Save, an amber sentence for Full access, locked while Allow Full access is off); project
// folders live in Settings > Projects; Connect, Diagnostics, Open terminal and Edit address sit under More in Connection.
import { expect, test } from './fixtures';
import { accessChip, card, localProject, mockMachines, openPage, openRow, row, type Req } from './machines-mock';

const dialog = (app: Parameters<typeof card>[0]) => app.getByRole('dialog', { name: 'Link This Mac to macbook' });
const links = (sent: Req[]) => sent.filter((r) => r.op === 'machine_policy').map((r) => r.action);

test('access_chip_and_link_dialog_send_the_link', async ({ app }) => {
  const sent = await mockMachines(app, [row('macbook', 'up', { access: 'auto' }), row('studio', 'down')]);
  await openPage(app, 'SSH machines');
  await expect(accessChip(app, 'macbook')).toHaveText('Auto');
  await accessChip(app, 'macbook').click();
  const access = dialog(app).getByRole('radiogroup', { name: 'Access' });
  await expect(access.getByRole('radio', { name: 'Auto', exact: true })).toHaveAttribute('aria-checked', 'true');
  // An unchanged level has nothing to save.
  await expect(dialog(app).getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await access.getByRole('radio', { name: 'Accept edits', exact: true }).click();
  await dialog(app).getByRole('button', { name: 'Save', exact: true }).click();
  await expect(dialog(app)).toHaveCount(0);
  await expect(accessChip(app, 'macbook')).toHaveText('Accept edits');
  expect(links(sent)).toEqual([{ op: 'link', to: 'macbook', access: 'auto-accept-edits' }]);
});

test('full_access_says_what_it_does_before_save', async ({ app }) => {
  const sent = await mockMachines(app, [row('macbook', 'up', { access: 'auto' }), row('studio', 'down')]);
  await openPage(app, 'SSH machines');
  await accessChip(app, 'macbook').click();
  const access = dialog(app).getByRole('radiogroup', { name: 'Access' });
  await access.getByRole('radio', { name: 'Full access', exact: true }).click();
  // One amber sentence above the button replaces the old in-row confirmation; nothing is sent before Save.
  await expect(dialog(app)).toContainText('Sessions that This Mac starts on macbook will run every command without asking.');
  expect(links(sent)).toEqual([]);
  await dialog(app).getByRole('button', { name: 'Save', exact: true }).click();
  await expect(accessChip(app, 'macbook')).toHaveText('Full access');
  // Going down asks nothing.
  await accessChip(app, 'macbook').click();
  await access.getByRole('radio', { name: 'Manual', exact: true }).click();
  await expect(dialog(app)).not.toContainText('without asking');
  await dialog(app).getByRole('button', { name: 'Save', exact: true }).click();
  await expect(accessChip(app, 'macbook')).toHaveText('Manual');
  expect(links(sent)).toEqual([{ op: 'link', to: 'macbook', access: 'full-access' }, { op: 'link', to: 'macbook', access: 'approval-required' }]);
});

test('full_access_locked_while_allow_full_access_is_off', async ({ app }) => {
  await mockMachines(app, [row('macbook', 'up', { access: 'auto' }), row('studio', 'down')], { allowFull: false });
  await openPage(app, 'SSH machines');
  await accessChip(app, 'macbook').click();
  await expect(dialog(app).getByRole('radiogroup', { name: 'Access' }).getByRole('radio', { name: 'Full access', exact: true })).toBeDisabled();
  await expect(dialog(app)).toContainText('Turn on Allow Full access in Permissions & Approvals.');
});

test('missing_access_reads_approval_required', async ({ app }) => {
  await mockMachines(app, [row('studio', 'down'), row('odd', 'down', { access: 'everything' })]);
  await openPage(app, 'SSH machines');
  await expect(accessChip(app, 'studio')).toHaveText('Manual');
  // A value that is no known level fails closed, as the core reads it.
  await expect(accessChip(app, 'odd')).toHaveText('Manual');
});

test('folders_are_counted_here_and_edited_in_projects', async ({ app, core }) => {
  const local = localProject(core);
  await mockMachines(app, [row('macbook', 'up', { projects: { [local]: '/srv/app' } }), row('studio', 'down')]);
  await openPage(app, 'SSH machines');
  await app.locator('[data-machine-node="macbook"]').click();
  const panel = app.locator('[data-machine-detail="macbook"]');
  await panel.getByRole('button', { name: /^Connection/ }).click();
  await expect(panel).toContainText('Projects: 1 of 1 have a folder here');
  await panel.getByRole('button', { name: 'Open Projects', exact: true }).click();
  await app.locator('.pj-open').first().click();
  await expect(app.getByRole('table', { name: 'Folders' }).getByRole('row', { name: 'macbook' })).toContainText('/srv/app');
});

test('more_shows_connect_diagnostics_terminal_edit', async ({ app }) => {
  await mockMachines(app, [row('macbook', 'up'), row('studio', 'down')]);
  await openPage(app, 'SSH machines');
  for (const [alias, connect] of [['macbook', 'Reconnect'], ['studio', 'Connect']] as const) {
    const c = card(app, alias);
    await openRow(app, alias);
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
