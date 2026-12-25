// Typing in a terminal of another Mac, in the window: one text at a time, and a lost one is told. The rules of the queue
// itself are in remote-keys-model.spec.ts.
import { expect, goTab, openWindow, test } from './fixtures';

const NOTE = 'The last keys may not have arrived.';

test('remote_keys: after a lost key the waiting ones are not sent and the terminal says so; local keys never wait', async ({ app, core }) => {
  test.slow(); // it waits out the note's ten seconds twice
  const local = core.shell(core.project('local'), 'alpha');
  const sent: string[] = [];
  const localSent: string[] = [];
  const open: ((response: unknown) => void)[] = [];
  let hold = true;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const ack = { Ok: { type: 'ack' } };
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const r = msg.request as { op: string; id?: string; text?: string } | undefined;
      const answer = (response: unknown) => ws.send(JSON.stringify({ id: msg.id, response }));
      if (r?.op === 'send_text' && r.id === 'remote-1') {
        sent.push(r.text!);
        if (hold) open.push(answer);
        else setTimeout(() => answer(ack), 20);
        return;
      }
      // Never answered: a local terminal sends its next key all the same.
      if (r?.op === 'send_text' && r.id === local.id) return void localSent.push(r.text!);
      if (msg.chat === 'remote-1') return answer({ Err: 'unsupported_version: macbook runs an older Nunchiro without remote chat support' });
      if (msg.watch === 'remote-1' || r?.id === 'remote-1') {
        answer(ack);
        if (!msg.watch) return;
        const head = Buffer.from(JSON.stringify({ session: 'remote-1', start: 0, end: 14, truncated: false, replay: true }));
        const size = Buffer.alloc(4);
        size.writeUInt32BE(head.length);
        return ws.send(Buffer.concat([size, head, Buffer.from('remote$ hello\n')]));
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (msg?.event !== 'snapshot') return ws.send(raw);
      const remote = { ...msg.sessions[0], id: 'remote-1', kind: 'claude', state: 'running', project: '/srv/app', cwd: '/srv/app', label: 'remote agent', machine: 'macbook', pending: [] };
      ws.send(JSON.stringify({ ...msg, sessions: [...msg.sessions, remote] }));
    });
  });
  await openWindow(app);
  // A local change makes the core push a snapshot, which carries the machine's row.
  core.shell(core.project('local'), 'beta');
  await app.locator('.grp[data-project="app"] .row.head .n b').click();
  await expect(app.locator('.xterm-rows').filter({ hasText: 'remote$ hello' })).toHaveCount(1);
  await app.getByRole('textbox', { name: 'Terminal: remote agent (claude)' }).focus();

  await app.keyboard.type('abc');
  await expect.poll(() => sent).toEqual(['a']);
  const note = app.locator('.term[data-session="remote-1"]').getByRole('status').filter({ hasText: NOTE });
  await expect(note).toHaveCount(0);
  open.shift()!({ Err: 'machine macbook: SSH exit status: 255: Connection closed' });
  await expect(note).toBeVisible();
  // Its ten seconds count only while the user can see it: not in a hidden window (a hidden tab: keys-breaker.spec.ts).
  const hide = (hidden: boolean) =>
    app.evaluate((h) => (Object.defineProperty(document, 'hidden', { value: h, configurable: true }), document.dispatchEvent(new Event('visibilitychange'))), hidden);
  await hide(true);
  await app.waitForTimeout(11_000);
  await expect(note).toBeVisible();
  await hide(false);
  await expect(note).toHaveCount(0, { timeout: 15_000 });
  hold = false;
  await app.keyboard.type('d');
  await expect.poll(() => sent).toEqual(['a', 'd']);

  const keys = Array.from({ length: 50 }, (_, i) => String.fromCharCode(65 + (i % 26))).join('');
  await app.keyboard.type(keys);
  await expect.poll(() => sent.slice(2).join('')).toBe(keys);
  expect(sent.length - 2).toBeLessThan(50);

  await goTab(app, core, local.id);
  await app.getByRole('textbox', { name: /^Terminal: alpha/ }).focus();
  await app.keyboard.type('xyz');
  await expect.poll(() => localSent).toEqual(['x', 'y', 'z']);
});
