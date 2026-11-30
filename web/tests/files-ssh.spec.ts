// Integrations M1: the Files view of a session on another machine. The tree and the viewer send their reads through
// the core's `remote` wrapper (as the Diff panel does); this core stands in for the other machine's here, the real
// transport and the other side's confinement are crates/nunchiro/tests/machine_transport.rs. A remote file is read-only.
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
