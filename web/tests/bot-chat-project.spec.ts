import { expect, openWindow, test } from './fixtures';
import { mates, openSeat, sessions, tokenClaude } from './leader-990';

test('New conversation belongs to the project where the bot works', async ({ app, core }) => {
  tokenClaude(core);
  const bot = { id: 'reviewer', name: 'Reviewer', lead: true };
  const first = core.project('first');
  const second = core.project('second');
  mates(core, [{ ...bot, project: first }]);
  core.shell(first, 'shell');
  await openWindow(app, {}, core);
  const old = await openSeat(app, core, bot.name);
  const button = app.locator('.shead .fresh-seat');
  await expect(button).toBeVisible();
  mates(core, [{ ...bot, project: second }]);
  await app.reload();
  await expect(app.locator('.shead')).toContainText(bot.name);
  await expect(button).toHaveCount(0);
  expect(sessions(core).find((s) => s.id === old)?.state).toBe('running');
});
