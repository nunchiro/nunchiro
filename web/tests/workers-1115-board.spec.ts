import { expect, openWindow, test } from './fixtures';
import { seed } from './fixtures/board/coord';
import { goPage } from './settings-nav';

test('Board terminal preview preserves the size, input and GPU renderer of the open seat', async ({ app, core }) => {
  const id = core.shell(core.project('demo'), 'search', '/bin/sh', '-c', 'exec cat').id;
  seed(core, [{ id: 'c1', title: 'Search work', column: 'working', attachments: [{ session_id: id, role: 'build' }] }]);
  let resizes = 0;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const req = typeof m === 'string' && JSON.parse(m).request;
      if (req?.op === 'resize' && req.id === id) resizes++;
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  await openWindow(app, {}, core);
  await app.keyboard.press('Meta+Comma');
  await goPage(app, 'Terminal');
  const closed = app.locator('details.term-more:not([open]) > summary');
  while (await closed.count()) await closed.first().click();
  await app.getByRole('switch', { name: 'GPU rendering' }).check();
  await app.keyboard.press('Escape');
  const tabTerm = app.locator(`.pane > .term[data-session="${id}"]:not([data-peek])`);
  await expect(tabTerm).toHaveAttribute('data-renderer', 'webgl');
  const canvases = () => tabTerm.locator('.xterm-screen canvas').count();
  const before = await canvases();
  expect(before).toBeGreaterThan(0);
  // A peek opens and closes. Before the fix it loaded a second WebGL addon into the tab's xterm and, closing, disposed it:
  // the tab drew with the DOM renderer while it still said webgl.
  const sized = resizes;
  await app.locator('.ib.r').getByRole('button', { name: /^Board/ }).click();
  const view = app.locator('.board');
  await view.locator('.wcard', { hasText: 'Search work' }).click();
  await view.getByRole('tab', { name: 'Terminal' }).click();
  const peek = view.locator('.term[data-peek]');
  await expect(peek.locator('.xterm-screen')).toBeVisible();
  await expect(peek).toHaveAttribute('data-renderer', 'webgl'); // the peek's own addon, in its own xterm (canvas: no DOM text)
  await peek.click();
  await app.keyboard.type('zz-typed');
  await app.keyboard.press('Escape');
  await expect(peek).toHaveCount(0);
  await app.keyboard.press('Meta+KeyW');
  await expect(view).toHaveCount(0);
  expect(core.read(id)).not.toContain('zz-typed');
  expect(resizes).toBe(sized);
  await expect(tabTerm).toHaveAttribute('data-renderer', 'webgl');
  await app.waitForTimeout(300);
  expect(await canvases()).toBe(before);
  await expect(tabTerm.locator('.xterm-rows')).toHaveCount(0); // no DOM renderer took over in the tab
});
