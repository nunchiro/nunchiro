// Exercise the Board against the real ledger, including a cleared and a cyclic dependency.
import { expect, nunchiro, openWindow, test } from './fixtures';
import { mates, openSeat, openTeam, repo, tokenClaude } from './leader-990';

test('task_deps_real_core: Stop waiting and Wait for… work after a blocker landed, against the real core', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'lexer');
  mates(core, [{ id: 'lead-main', name: 'Ada', project, lead: true }]);
  const task = (...a: string[]) => nunchiro(core.env, ['task', ...a, '--project', project]);
  // r waits for p and q; p lands, q is dropped: r asks.
  for (const [title, after] of [['p', []], ['q', []], ['r', ['t1', 't2']], ['x', []], ['y', ['t4']], ['z', []]] as const)
    task('new', title, ...after.flatMap((id) => ['--after', id]));
  task('done', 't1');
  task('drop', 't2');
  task('done', 't4'); // y waited for x, which landed: y is free, its list still names x
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Ada');
  const side = await openTeam(app);
  const open = (name: string) => side.locator('.wcard').filter({ has: app.locator('.wtt', { hasText: new RegExp(`^${name}$`) }) }).click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  await open('r');
  await detail.getByRole('button', { name: 'Stop waiting', exact: true }).click();
  await expect.poll(() => task('show', 't3')).not.toContain('  waits for t');
  await open('y');
  const wait = detail.getByRole('button', { name: 'Wait for…' });
  await wait.click();
  const menu = detail.getByRole('menu');
  await menu.getByRole('menuitemcheckbox', { name: /^z\b/ }).click();
  await expect.poll(() => task('show', 't5')).toContain('  waits for t6 "z" (plan)');
  await app.keyboard.press('Escape');
  await open('z');
  await wait.click();
  const cycle = menu.getByRole('menuitemcheckbox', { name: /^y\b/ });
  await cycle.click();
  await expect(menu.getByRole('alert')).toContainText('already waits');
  await expect(cycle).toHaveAttribute('aria-checked', 'false');
  await app.keyboard.press('Escape');
  await open('y');
  await wait.click();
  await menu.getByRole('menuitem', { name: 'Wait for nothing' }).click();
  await expect.poll(() => task('show', 't5')).not.toContain('  waits for t');
});
