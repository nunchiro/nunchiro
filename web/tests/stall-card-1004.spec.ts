// Ticket 1004 (updated for Digest receipts): `OwnerAsk::Stall` is a Digest receipt kind (`hasCard === false`,
// see receipts-undo.spec.ts and card-kinds.spec.ts). Stalled tasks are excluded from the Home lead's "needs you" chip,
// the Home Team view's `needs` group, and interactive Decisions cards.
import { expect, openWindow, test } from './fixtures';
import { mates, openSeat, openTeam } from './leader-990';
import { cardsInThisFile } from './digest-cards';

cardsInThisFile(test);

test('stall_receipt (ticket 1004): stalled tasks stay out of the Home lead chip, Team needs group, and interactive Decisions', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'lead-main', name: 'Main', project: alpha, lead: true },
  ]);
  const stall = (id: string, error?: string) => ({ id, session_id: '', scope: 'owner', kind: 'owner', text: 'task t1 (Add tax) is stuck', choices: [], observed_at: Date.now() - 60_000, actionable: true, owner: { type: 'stall', task: id, title: 'Add tax', place: alpha, seat: 'Builder · tax', ...(error ? { error } : {}) } });
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      if (typeof m !== 'string' || JSON.parse(m).event !== 'snapshot') return ws.send(m);
      const msg = JSON.parse(m);
      msg.owner_decisions = [...(msg.owner_decisions ?? []), stall('t1', 'Claude is not signed in'), stall('t2')];
      ws.send(JSON.stringify(msg));
    });
  });
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Chief');
  const chip = app.locator('.shead [data-team-chip]');
  await expect(chip).toHaveAccessibleName('1 project');
  const view = await openTeam(app);
  await expect(view.locator(`[data-part="projects"] .lead-grp[data-group="needs"] .lead-row[data-project="${alpha}"]`)).toHaveCount(0);
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Decisions' }).click();
  await expect(app.locator('.dw')).toContainText('Nothing waiting');
});
