// Integrations M1: the Files view of a session on another machine. The tree and the viewer send their reads through
// the core's `remote` wrapper (as the Diff panel does); this core stands in for the other machine's here, the real
// transport and the other side's confinement are crates/nunchiro/tests/machine_transport.rs. A remote file is read-only.
import fs from 'node:fs';
import path from 'node:path';
import { expect, test } from './fixtures';
import { openFile, row, setup, view } from './fixtures/files/harness';

test('files over ssh: the tree and the viewer read through the machine, and its file is read-only here', async ({ app, core }) => {
  const sent: { op: string; machine?: string; request?: { op: string } }[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const r = msg?.request;
      if (r && /^file/.test(r.op === 'remote' ? r.request.op : r.op)) sent.push(r);
      server.send(r?.op === 'remote' ? JSON.stringify({ ...msg, request: r.request }) : m);
    });
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.event === 'snapshot') return ws.send(JSON.stringify({ ...msg, sessions: msg.sessions.map((x: object) => ({ ...x, machine: 'mac2' })) }));
      ws.send(m);
    });
  });
  await setup(app, core);
  await expect(row(app, 'README.md')).toBeVisible();
  await openFile(app, 'hello.ts');
  const v = view(app, 'hello.ts');
  await expect(v.locator('.cm-content')).toContainText('export function hello(name: string): string {');
  await expect(v.getByRole('button', { name: 'Edit', exact: true })).toHaveCount(0);
  // An HTML file shows its source: the app's sandbox reads through this Mac's core, which does not have it.
  await openFile(app, 'page.html');
  await expect(view(app, 'page.html')).toHaveAttribute('data-view', 'text');
  await expect(view(app, 'page.html').locator('iframe')).toHaveCount(0);
  expect(sent.length).toBeGreaterThan(0);
  expect(sent.filter((r) => r.op !== 'remote' || r.machine !== 'mac2')).toEqual([]);
  expect(new Set(sent.map((r) => r.request!.op))).toEqual(new Set(['files_list', 'file_read']));
});

// Fix round: a remote listing holds one of the window's 4 shared request slots for a whole SSH round trip, so a remote
// tree sends one request at a time, also for the root and 4 open folders on each refresh.
test('files over ssh: a tree with 4 open folders sends one request at a time', async ({ app, core }) => {
  let flying = 0;
  let most = 0;
  const ids = new Set<unknown>();
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const r = msg?.request;
      if (r?.op === 'remote' && /^file/.test(r.request.op)) (ids.add(msg.id), (most = Math.max(most, ++flying)));
      server.send(r?.op === 'remote' ? JSON.stringify({ ...msg, request: r.request }) : m);
    });
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.event === 'snapshot') return ws.send(JSON.stringify({ ...msg, sessions: msg.sessions.map((x: object) => ({ ...x, machine: 'mac2' })) }));
      if (msg && ids.delete(msg.id)) return void setTimeout(() => (flying--, ws.send(m)), 300); // an SSH round trip
      ws.send(m);
    });
  });
  const dirs = ['d1', 'd2', 'd3', 'd4'];
  await setup(app, core, { extra: (dir) => dirs.forEach((d) => (fs.mkdirSync(path.join(dir, d)), fs.writeFileSync(path.join(dir, d, `in-${d}.txt`), d))) });
  for (const d of dirs) {
    await row(app, d).click();
    await expect(row(app, `${d}/in-${d}.txt`)).toBeVisible();
  }
  // Refreshes wait while the pointer or focus is in the tree.
  await app.mouse.move(1, 1);
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await app.waitForTimeout(6000); // one 5 s refresh of the root and the 4 folders
  expect(most).toBe(1);
  for (const d of dirs) await expect(row(app, `${d}/in-${d}.txt`)).toBeVisible();
  await expect(app.getByText(/too many requests/i)).toHaveCount(0);
});

// Fix round: Quick Open says it cannot search another Mac yet, and a file whose SSH reply passes 8 MiB gets one plain line.
test('files over ssh: Quick Open and an over-8 MiB reply say so plainly', async ({ app, core }) => {
  const searches: unknown[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const r = msg?.request?.op === 'remote' ? msg.request.request : msg?.request;
      if (r?.op === 'files_search') searches.push(r);
      if (r?.op === 'file_read' && r.path === 'dot.png') return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'remote reply exceeds 8 MiB limit' } }));
      server.send(msg?.request?.op === 'remote' ? JSON.stringify({ ...msg, request: r }) : m);
    });
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.event === 'snapshot') return ws.send(JSON.stringify({ ...msg, sessions: msg.sessions.map((x: object) => ({ ...x, machine: 'mac2' })) }));
      ws.send(m);
    });
  });
  await setup(app, core);
  await row(app, 'dot.png').click();
  await expect(view(app, 'dot.png').getByRole('alert')).toContainText('The file is too large to show from another Mac.');
  await app.keyboard.press('Meta+KeyP');
  const finder = app.getByRole('dialog', { name: 'Go to file' });
  await finder.getByRole('combobox').fill('hello');
  await expect(finder.getByRole('status')).toHaveText('This view is not available yet for a session on another Mac.');
  expect(searches).toEqual([]);
});
