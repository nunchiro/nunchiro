// An ordinary session in a project's main folder (no Lead, no bot, no worktree) has no row in the tree: it is a tab. When
// it asks, its project's orange bar counts it, its tab's dot says so, and a press on the bar opens it.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { fakes, gitRepo, PERMISSION, proxy, QUESTION, show, asking } from './decision-rows-seed';

type Agent = { id: string; cwd: string };
async function setup(app: Page, core: Core) {
  fakes(core);
  const p = gitRepo(core, 'repo');
  const wt = core.agent(p, 'wt-a', 'go-a', true) as Agent;
  const main = core.agent(p, 'main-a', 'go-m') as Agent;
  const px = await proxy(app);
  await openWindow(app);
  // Starts from the visible Tree control on the Left bar.
  const tree = app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Tree' });
  if ((await tree.getAttribute('aria-pressed')) !== 'true') await tree.click();
  await expect(tree).toHaveAttribute('aria-pressed', 'true');
  return { p, wt, main, px };
}
const grp = (app: Page) => app.locator('.grp[data-project="repo"]');
const line = (app: Page, a: Agent) => asking(app, a.id);
const rowOf = (app: Page, a: Agent) => grp(app).locator(`.row.wt2[data-menu-session="${a.id}"]`);
const bar = (app: Page) => grp(app).locator('.row.head .hb[data-tone="need"]');
const dot = (app: Page, a: Agent) => app.locator(`.tab[data-tab="${a.id}"] .tdot`);

for (const [what, screen] of [['permission', PERMISSION('touch out-m')], ['question', QUESTION]] as const)
  test(`main_waiting ${what}: a waiting main-folder session is on its project's orange bar and its tab, with no row; the bar opens it`, async ({ app, core }) => {
    const { wt, main } = await setup(app, core);
    await app.locator(`.tab[data-tab="${wt.id}"]`).click();
    await app.mouse.move(900, 600); // pointer outside the tree: nothing is frozen
    show(main.cwd, 'go-m', screen);
    await expect(bar(app)).toHaveAttribute('data-n', '1', { timeout: 8000 });
    await expect(bar(app)).toHaveAttribute('data-ids', main.id);
    await expect(dot(app, main)).toHaveAttribute('data-s', 'waiting');
    await expect(rowOf(app, main)).toHaveCount(0);
    await bar(app).click();
    await expect(app.locator(`.tab[data-tab="${main.id}"]`)).toHaveAttribute('aria-selected', 'true');
  });

test('main_idle_no_row: an idle main-folder session has no row in an open project; a worktree session has one', async ({ app, core }) => {
  const { main, wt } = await setup(app, core);
  await app.mouse.move(900, 600);
  show(wt.cwd, 'go-a', PERMISSION('touch out-a'));
  await expect(line(app, wt)).toBeVisible({ timeout: 8000 });
  await expect(rowOf(app, wt)).toHaveCount(1);
  await expect(rowOf(app, main)).toHaveCount(0);
  await expect(app.locator(`.tab[data-tab="${main.id}"]`)).toBeVisible();
});

test('main_waiting freeze: a main session that starts waiting while the tree is held shows the new chip, then the bar counts it (needs 49)', async ({ app, core }) => {
  const { main, wt } = await setup(app, core);
  show(wt.cwd, 'go-a', PERMISSION('touch out-a'));
  await expect(line(app, wt)).toBeVisible({ timeout: 8000 });
  await grp(app).locator('.row.head .n').hover(); // the pointer is in the tree: rows are read at freeze
  show(main.cwd, 'go-m', PERMISSION('touch out-m'));
  await expect(grp(app).locator('.head .chip')).toHaveText('new 1', { timeout: 8000 });
  await app.mouse.move(900, 600);
  await expect(bar(app)).toHaveAttribute('data-n', '2');
  await expect(rowOf(app, main)).toHaveCount(0);
});
