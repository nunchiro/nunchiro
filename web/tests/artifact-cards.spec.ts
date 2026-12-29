// Cards and file tabs of a session's artifact folder (root "data"), which only the Mac that holds the folder can read:
// a card of a session on another Mac says so instead of "missing", and the file tab offers no Edit, as the core
// refuses a save there.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { showFrame } from './fixtures/artifacts/cards/host';
import { openAt, setup, view } from './fixtures/files/harness';

const FAR = 'remote-art';
const NEAR = 'local-art';
const PNG = [...Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64')];
const artifact = (type: string, root: string, file: string, title: string) => ({ kind: 'artifact', tool_id: null, source: 'written', type, root, path: file, title });

/** Lists a session on another Mac (project "app") and one of this Mac (project "near"), each with its chat page. `asked`: each
 *  file the window asks for, as root:path. `far` and `near` change the sessions in the next list, which `list` sends. An image is
 *  read once `slow.until` is over. */
async function stage(app: Page, core: Core, chats: Record<string, object[]>) {
  core.shell(core.project('local'), 'alpha');
  const dir = core.project('near');
  const asked: string[] = [];
  const far: { machine?: string } = { machine: 'macbook' };
  const near: { machine?: string } = {};
  const slow: { until?: Promise<void> } = {};
  let list = () => {};
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const r = msg.request as { op?: string; root?: string; path?: string; label?: string } | undefined;
      const ok = (reply: object) => ws.send(JSON.stringify({ id: msg.id, response: { Ok: reply } }));
      if (chats[msg.chat]) {
        const events = chats[msg.chat]!.map((d, i) => ({ schema_version: 1, cursor: i + 1, data: d }));
        return ok({ type: 'chat_page', session: msg.chat, page: { schema_version: 1, generation: 1, events, before: null, end: events.length, banner: null, skipped: 0 } });
      }
      if (r?.op === 'machine_status' && !r.label) return ok({ type: 'machines', machines: [{ machine: 'macbook', channel: { state: 'up' } }], local: { label: 'This Mac', active_workers: 0, max_workers: null } });
      if (r?.op === 'pr_chip' || r?.op === 'session_context') return ok({ type: 'unknown' });
      if (r?.op === 'file_read') {
        asked.push(`${r.root}:${r.path}`);
        // The core reads a file of the session's own folder on that Mac.
        if (r.root === NEAR || r.path?.endsWith('/shot.png')) return void Promise.resolve(slow.until).then(() => ok({ type: 'file', kind: 'image', size: PNG.length, too_large: false, text: null, data: PNG }));
        if (r.root === FAR) return ok({ type: 'file', kind: 'markdown', size: 7, too_large: false, text: '# Hello', data: null });
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (msg?.event !== 'snapshot') return ws.send(raw);
      const one = { ...msg.sessions[0], kind: 'claude', pending: [] };
      list = () => {
        const sessions = [...msg.sessions, { ...one, id: FAR, project: '/srv/app', cwd: '/srv/app', label: 'far', ...far }, { ...one, id: NEAR, project: dir, cwd: dir, label: 'near', ...near }];
        ws.send(JSON.stringify({ ...msg, sessions }));
      };
      list();
    });
  });
  await openWindow(app);
  core.shell(core.project('local'), 'beta');
  const open = async (project: 'app' | 'near') => {
    await app.locator(`.grp[data-project="${project}"] .row.head .n b`).click();
    return app.locator(`.chat[data-session="${project === 'app' ? FAR : NEAR}"]`);
  };
  return { asked, far, near, slow, dir, open, list: () => list() };
}

/** Opens the chat of the session on another Mac, whose page holds `data`. */
async function openFar(app: Page, core: Core, data: object[]) {
  const s = await stage(app, core, { [FAR]: data });
  await s.open('app');
  return s.asked;
}

test('a card of a session on another Mac says that its artifact is there, and never asks this Mac for it', async ({ app, core }) => {
  const plan = `artifacts/${FAR}/plan.md`;
  const report = `artifacts/${FAR}/report.html`;
  const asked = await openFar(app, core, [artifact('markdown', 'data', plan, 'Plan'), artifact('html', 'data', report, 'Report'), artifact('markdown', FAR, 'README.md', 'Readme')]);

  const card = (file: string) => app.locator(`.chat[data-session="${FAR}"] .acard[data-path="${file}"]`);
  await expect(card('README.md'), 'a file of the session folder still opens').toHaveAttribute('data-state', 'ready');
  await expect(card(plan).locator('.astate')).toHaveText('on another Mac');
  await expect(card(plan)).toHaveAttribute('title', /on another Mac/);
  await showFrame(card(report));
  await expect(card(report).locator('.astate')).toHaveText('on another Mac');
  await expect(card(report).locator('.abody')).toContainText('on another Mac');

  await app.getByRole('button', { name: 'Artifacts', exact: true }).click();
  const rows = app.getByRole('complementary', { name: 'Artifacts' }).getByRole('list', { name: 'This session' }).getByRole('listitem');
  await expect(rows).toHaveCount(3);
  await expect(rows.nth(0).locator('.astate')).toHaveText('on another Mac');
  expect(asked.filter((a) => a.startsWith('data:'))).toEqual([]);
});

test('an image in the artifact folder of a session on another Mac says so, and never asks this Mac for it', async ({ app, core }) => {
  const at = (name: string) => `/srv/.nunchiro/artifacts/${FAR}/${name}`;
  const asked = await openFar(app, core, [
    { kind: 'image', role: 'user', source: { type: 'path', path: at('sent.png') } },
    { kind: 'message', role: 'assistant', text: `![chart](${at('chart.png')})\n\n![drawing](${at('drawing.svg')})\n\n![own](own.png)` },
  ]);
  const view = app.locator(`.chat[data-session="${FAR}"]`);
  await expect(view.locator('.thumb.iph')).toHaveAttribute('title', /on another Mac/);
  for (const name of ['chart.png', 'drawing.svg']) await expect(view.locator('.mdimg.off', { hasText: name })).toHaveAttribute('title', /on another Mac/);
  // An image of the session's own folder is still asked for: the core reads it on that Mac.
  await expect.poll(() => asked).toContain(`${FAR}:own.png`);
  expect(asked.filter((a) => a.startsWith('data:'))).toEqual([]);
});

test('an image in the own folder of a session here opens, also below a folder named after a session on another Mac', async ({ app, core }) => {
  const chats: Record<string, object[]> = {};
  const s = await stage(app, core, chats);
  const file = `artifacts/${FAR}/chart.png`;
  chats[NEAR] = [{ kind: 'image', role: 'user', source: { type: 'path', path: path.join(s.dir, file) } }];
  const near = await s.open('near');
  await expect(near.locator('.thumb.ithumb img')).toBeVisible();
  await expect(near.locator('.thumb.iph')).toHaveCount(0);
  expect(s.asked).toContain(`${NEAR}:${file}`);
});

for (const first of ['app', 'near'] as const)
  test(`the same image path on two Macs shows each its own answer (${first} first)`, async ({ app, core }) => {
    const chats: Record<string, object[]> = {};
    const s = await stage(app, core, chats);
    // Two Macs with the same user name: one path names a file here and an artifact there.
    const file = path.join(s.dir, 'artifacts', FAR, 'chart.png');
    chats[FAR] = chats[NEAR] = [{ kind: 'message', role: 'assistant', text: `![chart](${file})` }];
    const says = {
      app: async () => {
        const view = await s.open('app');
        await expect(view.locator('.mdimg.off')).toHaveAttribute('title', /on another Mac/);
        await expect(view.locator('.thumb img')).toHaveCount(0);
      },
      near: async () => expect((await s.open('near')).locator('.thumb.ithumb.inline img')).toBeVisible(),
    };
    await says[first]();
    await says[first === 'app' ? 'near' : 'app']();
  });

for (const first of ['app', 'near'] as const)
  test(`the same image path in two sessions of one Mac shows each its own answer (${first} first)`, async ({ app, core }) => {
    const chats: Record<string, object[]> = {};
    const s = await stage(app, core, chats);
    s.near.machine = 'macbook';
    s.list();
    // In the folder of one session, and in the artifact folder of the other.
    chats[FAR] = chats[NEAR] = [{ kind: 'image', role: 'user', source: { type: 'path', path: path.join(s.dir, 'artifacts', FAR, 'chart.png') } }];
    const says = {
      app: async () => {
        const view = await s.open('app');
        await expect(view.locator('.thumb.iph')).toHaveAttribute('title', /on another Mac/);
        await expect(view.locator('.thumb img')).toHaveCount(0);
      },
      near: async () => expect((await s.open('near')).locator('.thumb.ithumb img')).toBeVisible(),
    };
    await says[first]();
    await says[first === 'app' ? 'near' : 'app']();
  });

test('an image on the page shows neither its old answer nor its old picture while it is read from another Mac', async ({ app, core }) => {
  const kept = `artifacts/${FAR}/shot.png`;
  const image = (file: string) => ({ kind: 'image', role: 'user', source: { type: 'path', path: file } });
  const s = await stage(app, core, { [FAR]: [image(`/srv/.nunchiro/${kept}`), image('/srv/app/img/shot.png')] });
  const view = await s.open('app');
  await expect(view.locator('.thumb.iph')).toHaveAttribute('title', /on another Mac/);
  await expect(view.locator('.thumb.ithumb img')).toHaveCount(1);

  let done = () => {};
  s.slow.until = new Promise((r) => (done = r));
  delete s.far.machine;
  s.list();
  await expect.poll(() => s.asked).toContain(`data:${kept}`);
  await expect(view.locator('.thumb.iph')).toHaveCount(0);
  await expect(view.locator('.thumb img')).toHaveCount(0);
  await expect(view.locator('button.thumb:disabled')).toHaveCount(2);
  done();
  await expect(view.locator('.thumb.ithumb img')).toHaveCount(2);
});

test('a card and the Artifacts list follow a session that changes its Mac', async ({ app, core }) => {
  const plan = `artifacts/${FAR}/plan.md`;
  const s = await stage(app, core, { [FAR]: [artifact('markdown', 'data', plan, 'Plan')] });
  const card = (await s.open('app')).locator(`.acard[data-path="${plan}"]`);
  await app.getByRole('button', { name: 'Artifacts', exact: true }).click();
  const row = app.getByRole('complementary', { name: 'Artifacts' }).getByRole('list', { name: 'This session' }).getByRole('listitem');
  const both = async (problem: string) => {
    for (const at of [card, row]) await expect(at.locator('.astate')).toHaveAttribute('data-problem', problem);
  };
  await both('other_mac');
  delete s.far.machine;
  s.list();
  await both('missing'); // this Mac's core is asked now, and it has no such file
  expect(s.asked).toContain(`data:${plan}`);
  s.far.machine = 'macbook';
  s.list();
  await both('other_mac');
  const before = s.asked.length;
  await app.waitForTimeout(2500); // over one poll: nothing on the page changes, so there is nothing to wait for
  expect(s.asked.slice(before).filter((a) => a.startsWith('data:'))).toEqual([]);
});

test('a file of an artifact folder opens without Edit; the same file in the session folder has it', async ({ app, core }) => {
  const { s } = await setup(app, core, { extra: (dir) => fs.writeFileSync(path.join(dir, 'notes.md'), '# Notes\n') });
  const rel = 'artifacts/earlier-session/notes.md';
  fs.mkdirSync(path.dirname(path.join(core.home, rel)), { recursive: true });
  fs.writeFileSync(path.join(core.home, rel), '# Notes\n');
  const edit = (file: string) => view(app, file).getByRole('button', { name: 'Edit', exact: true });
  await openAt(app, s.id, 'notes.md');
  await expect(edit('notes.md')).toBeVisible();
  await openAt(app, 'data', rel);
  await expect(view(app, rel)).toHaveAttribute('data-view', 'markdown');
  await expect(edit(rel)).toHaveCount(0);
});
