// Ticket 1003 (updated for Digest receipts): `OwnerAsk::Loop` is a Digest receipt kind (`hasCard === false`,
// see receipts-undo.spec.ts and card-kinds.spec.ts). Loop items are excluded from the Home lead's "needs you" chip,
// the Home Team view's `needs` group, and interactive Decisions cards.
import { expect, openWindow, test } from './fixtures';
import { mates, openSeat, openTeam } from './leader-990';
import { cardsInThisFile } from './digest-cards';

cardsInThisFile(test);

test('open_loops_receipt (ticket 1003): loop items stay out of the Home lead chip, Team needs group, and interactive Decisions', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }]);
  const card = (id: string, change: string, row: Record<string, unknown>, more: Record<string, unknown> = {}) => ({ id, session_id: '', scope: 'owner', kind: 'owner', text: `overdue: ${row.what}`, choices: [], observed_at: Date.now() - 60_000, actionable: true, owner: { type: 'loop', change, row: { source: 'Outbox card c1', at: 1, ...row }, ...more } });
  const loops = [
    card('loop-late', 'overdue', { id: 'L2', kind: 'waiting', who: 'Mina Park', what: 'the signed contract', due: '2026-11-20', asked: true }),
    card('loop-add', 'add', { id: '', kind: 'promise', who: 'Alex Kim', what: 'the Q4 roadmap', due: '2026-11-27', source: "the user's words, heard by the Home lead" }, { from: 'Chief' }),
  ];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      if (typeof m !== 'string' || JSON.parse(m).event !== 'snapshot') return ws.send(m);
      const msg = JSON.parse(m);
      msg.owner_decisions = [...(msg.owner_decisions ?? []), ...loops];
      ws.send(JSON.stringify(msg));
    });
    ws.onMessage((m) => server.send(m));
  });
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Chief');
  await expect(app.locator('.shead [data-team-chip]')).toHaveAccessibleName('1 project');
  const view = await openTeam(app);
  await expect(view.locator('[data-board-asks]')).toHaveCount(0);
  await app.locator('.ovl-head .ovl-x').click();
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Decisions' }).click();
  await expect(app.locator('.dw')).toContainText('Nothing waiting');
});
