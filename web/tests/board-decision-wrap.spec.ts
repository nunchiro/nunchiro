import { expect, openWindow, test } from './fixtures';
import { asking, fakes, gitRepo, noFront, PERMISSION, proxy, show } from './decision-rows-seed';
import { icon, sidebar } from './d5b';

test('hosted_decisions_wraps_long_command: a long unbroken command wraps inside the Decisions card without overflowing the sidebar', async ({ app, core }) => {
  fakes(core);
  const p = gitRepo(core, 'repo');
  const agent = core.agent(p, 'wt-a', 'go-a', true);
  await proxy(app);
  await openWindow(app);
  await noFront(app);

  const longArg = `curl https://example.test/${'segment-'.repeat(40)}done`;
  show(agent.cwd, 'go-a', PERMISSION(longArg));
  await expect(asking(app, agent.id)).toBeVisible({ timeout: 8000 });

  await icon(app, 'right', 'Decisions').click();
  const side = sidebar(app, 'right');
  await expect(side).toHaveAttribute('data-widget', 'decisions');
  const card = side.locator(`[data-session="${agent.id}"]`);
  await expect(card).toBeVisible();

  const fit = await card.evaluate((el) => {
    const s = el.closest('aside.sbar')!.getBoundingClientRect();
    const c = el.getBoundingClientRect();
    const what = el.querySelector<HTMLElement>('.dc-what');
    const code = el.querySelector<HTMLElement>('.dc-code');
    return {
      cardFits: c.right <= s.right + 1 && el.scrollWidth <= el.clientWidth + 1,
      whatFits: !what || what.scrollWidth <= what.clientWidth + 1,
      codeFits: !code || code.scrollWidth <= code.clientWidth + 1,
    };
  });
  expect(fit).toEqual({ cardFits: true, whatFits: true, codeFits: true });
});
