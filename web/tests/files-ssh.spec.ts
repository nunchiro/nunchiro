// Integrations M1: the Files view of a session on another machine. The tree and the viewer send their reads through
// the core's `remote` wrapper (as the Diff panel does); this core stands in for the other machine's here, the real
// transport and the other side's confinement are crates/nunchiro/tests/machine_transport.rs. Phase 4 M1: Search, Quick
// Open and Save go the same way.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { FIX, openFile, row, setup, view } from './fixtures/files/harness';

type Sent = { op: string; machine?: string; request?: { op: string } };
/** Marks every session as on `mac2` and passes its `remote` requests to this core; returns the file requests sent. */
async function asRemote(app: Page) {
  const sent: Sent[] = [];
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
  return sent;
}
/** Every file request went to `mac2`; the ops sent. */
const ops = (sent: Sent[]) => (expect(sent.filter((r) => r.op !== 'remote' || r.machine !== 'mac2')).toEqual([]), new Set(sent.map((r) => r.request!.op)));

test('files over ssh: the tree and the viewer read through the machine', async ({ app, core }) => {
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

// Fix round: a file whose SSH reply passes 8 MiB gets one plain line.
test('files over ssh: an over-8 MiB reply says so plainly', async ({ app, core }) => {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const r = msg?.request?.op === 'remote' ? msg.request.request : msg?.request;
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
});

// Phase 4 M1: Go to file (⌘P) finds and opens a file of the session on the other machine.
test('files over ssh: Quick Open searches the machine and opens its file', async ({ app, core }) => {
  const sent = await asRemote(app);
  await setup(app, core);
  await app.keyboard.press('Meta+KeyP');
  const finder = app.getByRole('dialog', { name: 'Go to file' });
  await finder.getByRole('combobox').fill('hello');
  await expect(finder.getByRole('option').first()).toContainText('hello.ts');
  await app.keyboard.press('Enter');
  await expect(view(app, 'hello.ts').locator('.cm-content')).toContainText('export function hello(name: string): string {');
  expect(ops(sent)).toEqual(new Set(['files_list', 'files_search', 'file_read']));
});

// Phase 4 M1: Search finds text in the session on the other machine and opens the hit.
test('files over ssh: Search searches the machine and opens a hit', async ({ app, core }) => {
  const sent = await asRemote(app);
  await setup(app, core);
  await app.getByRole('button', { name: 'Search', exact: true }).click();
  const box = app.locator('.spanel .sscope:not([hidden])').getByRole('searchbox');
  await box.fill('Greets the reader');
  await box.press('Enter');
  const hit = app.locator('.spanel .hit[data-path="hello.ts"]');
  await expect(hit).toHaveCount(1);
  await hit.click();
  await expect(view(app, 'hello.ts')).toBeVisible();
  expect(ops(sent)).toEqual(new Set(['files_list', 'files_search', 'file_read']));
});

// Phase 4 M1: Edit and Save of a file on the other machine; the save goes there, and its HTML still shows as source.
test('files over ssh: Save writes the file through the machine', async ({ app, core }) => {
  const sent = await asRemote(app);
  const { dir } = await setup(app, core);
  await openFile(app, 'hello.ts');
  const v = view(app, 'hello.ts');
  await v.getByRole('button', { name: 'Edit', exact: true }).click();
  const line = v.locator('.cm-line').first();
  await line.click();
  await app.keyboard.press('Meta+ArrowRight');
  await app.keyboard.type(' remote');
  await app.keyboard.press('Meta+KeyS');
  await expect(v.locator('[data-state="unsaved"]')).toHaveCount(0);
  const want = fs.readFileSync(path.join(FIX, 'hello.ts'), 'utf8').replace('// Greets the reader.', '// Greets the reader. remote');
  await expect.poll(() => fs.readFileSync(path.join(dir, 'hello.ts'), 'utf8')).toBe(want);
  expect(sent.some((r) => r.request?.op === 'file_write')).toBe(true);
  expect(ops(sent)).toEqual(new Set(['files_list', 'file_read', 'file_write']));
  await openFile(app, 'page.html');
  await expect(view(app, 'page.html')).toHaveAttribute('data-view', 'text');
  await expect(view(app, 'page.html').locator('iframe')).toHaveCount(0);
});
