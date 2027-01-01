import { expect, openWindow, test } from './fixtures';
import { mates, openBoardConv, openSeat, owner, tokenClaude } from './leader-990';

test('Conversation follows the named Lead and does not substitute a helper after it ends', async ({ app, core }, info) => {
  const project = core.project('demo');
  core.agent(project, 'Helper', 'never');
  const named = core.agent(project, 'Planner', 'never');
  owner(core, { op: 'task', operation: 'coordinator', project, text: named.id });
  await openWindow(app, {}, core);
  const panel = await openBoardConv(app);
  const to = panel.getByRole('combobox', { name: 'To' });
  const field = panel.getByRole('textbox', { name: 'Message', exact: true });
  await expect(to).toHaveValue(named.id);
  await expect(panel.locator(`[data-seat="${named.id}"] .room-role`)).toHaveText('lead');
  await expect(field).toBeEnabled();
  await app.screenshot({ path: `../.scratch/shots/lead-${info.project.name}.png` });
  core.cli('session', 'close', named.id);
  await expect(to).toHaveValue('');
  await expect(field).toBeDisabled();
});

test('Home Conversation addresses the Home Lead bot', async ({ app, core }) => {
  tokenClaude(core);
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }]);
  await openWindow(app, {}, core);
  const chief = await openSeat(app, core, 'Chief');
  const panel = await openBoardConv(app, true);
  await expect(panel.getByRole('combobox', { name: 'To' })).toHaveValue(chief);
});
