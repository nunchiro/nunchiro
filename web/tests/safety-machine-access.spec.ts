// Phase 3 PR 3: Safety & Trust lists each paired machine's access level, with the rule that holds at every level and a
// button to that machine's row in Settings > Machines.
import { expect, test } from './fixtures';
import { card, mockMachines, openPage, row } from './machines-mock';

test('paired_machines_section_lists_access_and_opens_the_row', async ({ app }) => {
  await mockMachines(app, [row('macbook', 'up', { access: 'auto' }), row('studio', 'down')]);
  await openPage(app, 'Assistants');
  await expect(app.locator('#sec-paired-machines')).toHaveText('Paired machines');
  const section = app.locator('.settings');
  await expect(section).toContainText('Folder trust questions and new-command approvals stay yours on every machine, at every level.');
  await expect(section.locator('[data-paired="macbook"] .machine-access')).toHaveText('Auto');
  await expect(section.locator('[data-paired="studio"] .machine-access')).toHaveText('Approval required');
  await section.getByRole('button', { name: 'Open studio', exact: true }).click();
  await expect(app.locator('.machines-page')).toBeVisible();
  await expect(card(app, 'studio').locator('.machine-row')).toBeFocused();
});
