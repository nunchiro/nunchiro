import { expect, openWindow, test } from './fixtures';
import { openBoard } from './fixtures/board/coord';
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

test('Activity keeps the digest footer above the road note', async ({ app, core }, info) => {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((msg) => server.send(msg));
    server.onMessage((msg) => {
      const reply = typeof msg === 'string' ? JSON.parse(msg) : null;
      const daily = reply?.response?.Ok?.digest;
      if (!daily?.lines) return server.send(msg);
      for (let i = 0; i < 24; i++) daily.lines.push({ at: Date.now() - i, group: 'schedules', text: `Schedule ran: Release notes ${i}` });
      ws.send(JSON.stringify(reply));
    });
  });
  await openWindow(app, {}, core);
  const panel = app.locator('.board [data-panel-kind="act"]');
  const foot = panel.locator('.dg-foot');
  const note = panel.locator('.road-panel-note');
  await expect(panel).toContainText('Release notes 0');
  await expect(foot).toBeVisible();
  for (const [width, zoom] of [[1440, 1], [640, 1], [640, 1.5]]) {
    await app.setViewportSize({ width, height: 900 });
    await app.evaluate((scale) => { document.documentElement.style.zoom = String(scale); }, zoom);
    await note.scrollIntoViewIfNeeded();
    const a = (await foot.boundingBox())!;
    const b = (await note.boundingBox())!;
    expect(a.y + a.height).toBeLessThanOrEqual(b.y);
    await app.screenshot({ path: `../.scratch/shots/activity-${info.project.name}-${width}-${zoom}.png` });
  }
});

test('columns offers the selected project’s plan in View: watch', async ({ app, core }) => {
  const project = core.project('orchard');
  core.shell(project, 'Work');
  core.cli('task', 'road', '--project', project, '--json', 'stage', 'add', 'Harvest');
  const board = await openBoard(app, core);
  const hint = board.getByRole('button', { name: 'Plan in View: watch' });
  await expect(hint).toHaveCount(0);
  await board.locator('.bproj').click();
  await board.getByRole('option', { name: 'orchard' }).click();
  await hint.click();
  await expect(board.locator('.road')).toContainText('Harvest');
  await expect(hint).toHaveCount(0);
});
