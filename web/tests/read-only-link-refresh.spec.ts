// ROL5 round 2: a key stopped by a stale Read only link asks for the fleet once (not for each key) so the next key
// goes, and the remote terminal tells the user why nothing happens, as the chat does.
import { expect, openWindow, test } from './fixtures';
import { CoreRefusal } from '../src/api';
import { fleetFrom, setFleet } from '../src/machines/fleet';
import { setFleetRefresh, setWatched } from '../src/machines/watch';
import { knowSessions, ordered } from '../src/terminal/keys';
import type { Session } from '../src/types';

const refusal = (p: Promise<unknown>) => p.then(() => null, (e: unknown) => e);

test.afterEach(() => {
  setFleetRefresh(null);
  setWatched([]);
  knowSessions([]);
});

test('a stopped write asks for the fleet once while in flight, and checks again immediately once finished', async () => {
  knowSessions([{ id: 'far-ro', machine: 'studio', pending: [] as Session['pending'] }]);
  setFleet(fleetFrom({ machines: [{ machine: 'studio', access: 'read-only' }] }));

  let calls = 0;
  let release!: () => void;
  let nextAccess: 'read-only' | 'auto' = 'auto';
  setFleetRefresh(() => {
    calls++;
    return new Promise<void>((resolve) => {
      release = () => {
        setFleet(fleetFrom({ machines: [{ machine: 'studio', access: nextAccess }] }));
        resolve();
      };
    });
  });

  const sent: string[] = [];
  const send = (r: { op: string; [k: string]: unknown }) => (sent.push(String(r.text ?? r.op)), Promise.resolve({}));

  // Three rapid keys while the refresh is in flight trigger only one fleet refresh.
  for (const key of ['a', 'b', 'c']) {
    const err = await refusal(ordered({ op: 'send_text', id: 'far-ro', text: key }, send));
    expect(err).toBeInstanceOf(CoreRefusal);
    expect((err as CoreRefusal).knownCode).toBe('read_only_link');
  }
  expect(calls).toBe(1);
  expect(sent).toEqual([]);

  // Once the refresh reports writable, the next key goes through.
  release();
  await Promise.resolve();
  await Promise.resolve();
  await ordered({ op: 'send_text', id: 'far-ro', text: 'd' }, send);
  expect(sent).toEqual(['d']);

  // Refresh finishes while still Read only; another window widens it right away: no cooldown blocks the next lookup.
  setFleet(fleetFrom({ machines: [{ machine: 'studio', access: 'read-only' }] }));
  calls = 0;
  nextAccess = 'read-only';
  await refusal(ordered({ op: 'send_text', id: 'far-ro', text: 'x' }, send));
  expect(calls).toBe(1);
  release();
  await Promise.resolve();
  await Promise.resolve();

  nextAccess = 'auto';
  for (const key of ['y', 'z']) await refusal(ordered({ op: 'send_text', id: 'far-ro', text: key }, send));
  expect(calls).toBe(2);
  release();
  await Promise.resolve();
  await Promise.resolve();
  await ordered({ op: 'send_text', id: 'far-ro', text: 'k' }, send);
  expect(sent).toEqual(['d', 'k']);

  // If the core itself refuses with read_only_link while this window still thought it was writable, refresh immediately.
  calls = 0;
  const coreErr = await refusal(
    ordered({ op: 'send_text', id: 'far-ro', text: 'w' }, () => Promise.reject(new CoreRefusal('read_only_link: link lowered'))),
  );
  expect(coreErr).toBeInstanceOf(CoreRefusal);
  expect(calls).toBe(1);
});

test('remote terminal shows the Read only note and unblocks after one fleet refresh when another window widens the link', async ({ app, core }) => {
  core.shell(core.project('local'), 'alpha');
  let access: 'read-only' | 'auto' = 'read-only';
  let statusReads = 0;
  const sent: string[] = [];

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const ack = { Ok: { type: 'ack' } };
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const r = msg.request as { op: string; id?: string; text?: string } | undefined;
      const answer = (response: unknown) => ws.send(JSON.stringify({ id: msg.id, response }));
      if (r?.op === 'machine_status') {
        statusReads++;
        return answer({
          Ok: {
            type: 'machines',
            machines: [{ machine: 'macbook', status: 'x', channel: { state: 'up', since_ms: 0, local_protocol: 2 }, access, projects: {} }],
          },
        });
      }
      if (r?.op === 'send_text' && r.id === 'remote-1') {
        sent.push(r.text!);
        return answer(ack);
      }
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
  core.shell(core.project('local'), 'beta');
  await app.locator('.grp[data-project="app"] .row.head .n b').click();
  await expect(app.locator('.xterm-rows').filter({ hasText: 'remote$ hello' })).toHaveCount(1);

  const note = app.locator('.term[data-session="remote-1"]').getByRole('status').filter({ hasText: 'Read only link. Change it in Settings > Machines.' });
  await expect(note).toBeVisible();

  // Another window made the link writable; the first stopped key refreshes the fleet once, clears the note, and the next key goes.
  const readsBefore = statusReads;
  access = 'auto';
  await app.getByRole('textbox', { name: 'Terminal: remote agent (claude)' }).focus();
  await app.keyboard.type('a');
  await expect(note).toHaveCount(0);
  expect(statusReads - readsBefore).toBe(1);
  expect(sent).toEqual([]);

  await app.keyboard.type('b');
  await expect.poll(() => sent).toEqual(['b']);
});
