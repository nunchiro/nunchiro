import type { Page } from '@playwright/test';
import { expect, stripOnTop, test } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

const spread = (app: Page, mine: string[], on: (project: string) => string[]) =>
  app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.event !== 'snapshot') return ws.send(m);
      const sessions = msg.sessions.filter((s: { machine?: string }) => !s.machine).flatMap((s: { id: string; project: string }) => (mine.includes(s.project) ? on(s.project) : ['']).map((machine) => (machine ? { ...s, id: `${s.id}@${machine}`, machine } : s)));
      ws.send(JSON.stringify({ ...msg, sessions }));
    });
  });

async function rows(app: Page) {
  await app.goto('/');
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await openSettings(app);
  await goPage(app, 'projects');
  return app.locator('.settings .pj-row');
}

test('project list: a remote project that shares a folder name with another carries its machine badge', async ({ app, core }) => {
  const remote = core.project('mac/home');
  const other = core.project('mac/other');
  core.shell(core.project('home'), 'l1');
  core.shell(remote, 'r1');
  core.shell(other, 'o1');
  await spread(app, [remote, other], () => ['macbook']);
  const picks = await rows(app);
  await expect(picks).toHaveCount(3);
  const homes = picks.filter({ has: app.locator('.pj-name', { hasText: /^home$/ }) });
  await expect(homes).toHaveCount(2);
  await expect(homes.locator('[data-machine-badge]')).toHaveText(['macbook']);
  await expect(picks.filter({ hasText: 'macbook' })).toHaveCount(1);
  await expect(picks.filter({ hasText: 'other' }).locator('[data-machine-badge]')).toHaveCount(0);
});

test('project list: the same path here and on a machine is one row that names the machine', async ({ app, core }) => {
  const home = core.project('a/home');
  core.shell(home, 'l1');
  await spread(app, [home], () => ['', 'macbook']);
  const picks = await rows(app);
  await expect(picks).toHaveCount(1);
  await expect(picks.locator('[data-machine-badge]')).toHaveText(['macbook']);
});

test('project list: two folders of one name on the same machine, none here, carry no badge', async ({ app, core }) => {
  const [a, b] = [core.project('a/home'), core.project('b/home')];
  core.shell(a, 'r1');
  core.shell(b, 'r2');
  await spread(app, [a, b], () => ['macbook']);
  const picks = await rows(app);
  await expect(picks).toHaveCount(2);
  await expect(picks.locator('[data-machine-badge]')).toHaveCount(0);
});

test('project list: a path on two machines is one row that names both', async ({ app, core }) => {
  const shared = core.project('b/home');
  core.shell(core.project('a/home'), 'l1');
  core.shell(shared, 'r1');
  await spread(app, [shared], () => ['macbook', 'studio']);
  const picks = await rows(app);
  await expect(picks).toHaveCount(2);
  await expect(picks.locator('[data-machine-badge]')).toHaveText(['macbook', 'studio']);
});
