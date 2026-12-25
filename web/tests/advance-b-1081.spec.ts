// Ticket 1081 part B: the core staffs the Reviewer. A task whose review waits for a free seat says so in one quiet word in
// its row, a task whose Reviewer the core started says "auto review", and the head counts the waiting reviews. Lead
// structure m5 F4: no seat number to set; the section says one writer per task instead.
import { expect, openWindow, test } from './fixtures';
import { mates, openSeat, openTeam, repo, tokenClaude } from './leader-990';
import { rulesPanel } from './settings-nav';

const min = (n: number) => Date.now() - n * 60_000;

test('advance_b_1081: a review waiting for a seat shows in its row and the head; the section has no live seats to set', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'demo-shop');
  mates(core, [{ id: 'lead-main', name: 'Lead', project, lead: true }]);
  const [b1, b2] = ['tax', 'fee'].map((k) => core.shell(project, k).id);
  const asked: { operation?: string; text?: string }[] = [];
  const place = { way: 'team', seats: 'ask' };
  const seat = (session: string, name: string) => ({ session, name, role: 'builder', writes: true, at: min(40) });
  const tasks = (p: string) => [
    { id: 't1', place: p, title: 'tax', created: min(60), updated: min(30), seats: [seat(b1, 'tax')], state: 'idle', waits: 'review', advance: { review: 'waits' } },
    { id: 't2', place: p, title: 'fee', created: min(60), updated: min(20), seats: [seat(b2, 'fee')], state: 'idle', advance: { review: 'started' } },
  ];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const r = msg?.request;
      if (r?.op !== 'task') return server.send(m);
      asked.push(r);
      ws.send(JSON.stringify({ id: msg.id, response: { Ok: { tasks: r.operation === 'list' ? tasks(r.project) : [], place: { ...place } } } }));
    });
    server.onMessage((m) => ws.send(m));
  });
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Lead');
  const team = await openTeam(app);
  await expect(team.locator('.lead-row[data-task="t1"] [data-auto-review="waits"]')).toHaveText('review waits');
  await expect(team.locator('.lead-row[data-task="t2"] [data-auto-review="started"]')).toHaveText('auto review');
  await expect(app.locator('.teamv-head [data-waits]')).toHaveText('1 report waiting · 1 review waits for a free seat');
  // The Settings section (ticket 1099: the gear opens it): no seat number, one writer per task with no control.
  await app.locator('.teamv-head [data-place-gear]').click();
  const sec = rulesPanel(app);
  await expect(sec.getByRole('radiogroup', { name: 'Live seats' })).toHaveCount(0);
  await expect(sec.locator('.srow', { hasText: 'Writers' }).locator('.place-enforced')).toHaveText('Enforced by Nunchiro');
  expect(asked.some((r) => r.operation === 'cap')).toBe(false);
});
