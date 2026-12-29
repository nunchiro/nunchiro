// Q10 / REMOTE-CHAT-01: when a remote host runs an older protocol without structured chat, the tab falls back
// cleanly to its raw terminal: bytes read from the machine, typing goes back as plain `send_text`, and its
// pushed decision shows and is answered as a local one is.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';

const ASK = { id: 'q10-item', session_id: 'remote-1', scope: '/srv/app', kind: 'permission', text: 'Allow the fixture tool?', choices: [], sources: ['fixture'], observed_at: 1, actionable: true, reconciled: true, hook_event_id: null, risky: false };

async function olderRemote(app: Page, core: Core) {
  core.shell(core.project('local'), 'alpha');
  const frames: Record<string, unknown>[] = [];
  let asking = false;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const r = msg.request as { op: string; id?: string; item?: string; label?: string } | undefined;
      if (r?.op === 'machine_status' && !r.label) {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machines', machines: [{ machine: 'macbook', channel: { state: 'up' } }], local: { label: 'This Mac', active_workers: 0, max_workers: null } } } }));
        return;
      }
      if (msg.watch === 'remote-1' || msg.chat === 'remote-1' || r?.id === 'remote-1' || r?.item === ASK.id) {
        frames.push(msg);
        if (msg.chat) return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'unsupported_version: macbook runs an older Nunchiro without remote chat support' } }));
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'ack' } } }));
        if (msg.watch) {
          const head = Buffer.from(JSON.stringify({ session: 'remote-1', start: 0, end: 14, truncated: false, replay: true }));
          const size = Buffer.alloc(4);
          size.writeUInt32BE(head.length);
          ws.send(Buffer.concat([size, head, Buffer.from('remote$ hello\n')]));
        }
        return;
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (msg?.event === 'snapshot') {
        const like = msg.sessions[0] as Record<string, unknown>;
        const remote = { ...like, id: 'remote-1', kind: 'claude', state: 'running', project: '/srv/app', cwd: '/srv/app', label: 'remote agent', machine: 'macbook', pending: asking ? [ASK] : [] };
        return ws.send(JSON.stringify({ ...msg, sessions: [...msg.sessions, remote] }));
      }
      ws.send(raw);
    });
  });
  await openWindow(app);
  // A local change makes the core push a snapshot, which carries the machine's row.
  core.shell(core.project('local'), 'beta');
  const projects = app.getByRole('navigation', { name: 'Projects' });
  await expect(projects.locator('button[title*="Runs on macbook"]')).toBeVisible();
  await app.locator('.grp[data-project="app"] .row.head .n b').click(); // an ordinary session has no row: its project's head opens it
  const term = app.locator('.xterm-rows');
  await expect(term.filter({ hasText: 'remote$ hello' })).toHaveCount(1);
  // Older-protocol remote asked once for chat, then fell back cleanly to PTY without retrying.
  expect(frames.filter((f) => f.chat)).toHaveLength(1);
  await app.getByRole('textbox', { name: 'Terminal: remote agent (claude)' }).focus();
  await app.keyboard.type('x');
  await expect.poll(() => frames.some((f) => (f.request as { op?: string; text?: string } | undefined)?.op === 'send_text' && (f.request as { text?: string }).text === 'x')).toBe(true);
  // The machine pushes a permission prompt: its tab has no composer to show a card above, so Decisions lists it, and its
  // answer is the plain `answer` the core forwards to the machine.
  asking = true;
  core.shell(core.project('local'), 'gamma');
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: /^Decisions/ }).click();
  await app.getByRole('complementary', { name: 'Right sidebar' }).getByRole('button', { name: 'Allow', exact: true }).click();
  await expect.poll(() => frames.some((f) => (f.request as { op?: string; item?: string } | undefined)?.op === 'answer' && (f.request as { item?: string }).item === ASK.id)).toBe(true);
}

test('remote_tab_q10: an older-protocol remote agent tab falls back cleanly to its terminal, and typing goes to that session', ({ app, core }) => olderRemote(app, core));

test('older_remote_keeps_its_permission_with_a_pinned_composer: a pinned composer draws no card, so Decisions keeps Allow', async ({ app, core }) => {
  const zone = (id: string, widget: string) => `\n[[root.children]]\nid = "${id}"\nwidgets = ["${widget}"]\n`;
  fs.writeFileSync(path.join(core.home, 'layout.toml'), `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n${zone('terminal', 'terminal')}${zone('box', 'composer@remote-1')}`);
  await olderRemote(app, core);
});
