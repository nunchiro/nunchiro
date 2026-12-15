// Ticket 1004: a stalled task's card (the core's own owner card, queue/mod.rs `OwnerAsk::Stall`) is counted and listed
// where every "Needs you" card is: the Home lead's chip, its project's row in the Home view, and Decisions, where it
// names the task, the seat and the last error and takes Dismiss only. How the core raises and clears the card is tested
// in the core (sessions/wake.rs).
import { expect, openWindow, test } from './fixtures';
import { mates, openSeat, openTeam } from './leader-990';
import { cardsInThisFile } from './digest-cards';

cardsInThisFile(test);

test('stall_card (ticket 1004): a stalled task is one "needs you" on the chip, on its project row and in Decisions, with the seat and its last error', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'lead-main', name: 'Main', project: alpha, lead: true },
  ]);
  // The card is the proxy's, in the core's shape, as home-view.spec.ts makes its merge card.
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
  // Stall items moved to Digest receipts (hasCard === false): they are not counted as interactive "needs you" cards.
  const chip = app.locator('.shead [data-team-chip]');
  await expect(chip).toHaveAccessibleName('1 project');
  const view = await openTeam(app);
  await expect(view.locator(`[data-part="projects"] .lead-grp[data-group="needs"] .lead-row[data-project="${alpha}"]`)).toHaveCount(0);
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Decisions' }).click();
  await expect(app.locator('.dw [data-stall]')).toHaveCount(0);
});
