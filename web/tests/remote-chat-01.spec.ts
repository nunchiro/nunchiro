// REMOTE-CHAT-01: Remote machine ChatView, ContextRing, SideChat, PermChip, Diff/Files,
// forward-compatible unknown feed item kind -> skipped, and graceful older-protocol PTY fallback.
import { expect, openWindow, test } from './fixtures';

function binaryOutputFrame(session: string, text: string): Buffer {
  const head = Buffer.from(
    JSON.stringify({ session, start: 0, end: Buffer.byteLength(text), truncated: false, replay: true }),
  );
  const size = Buffer.alloc(4);
  size.writeUInt32BE(head.length);
  return Buffer.concat([size, head, Buffer.from(text)]);
}

test('remote_chat_parity: remote Claude session renders ChatView, ContextRing, SideChat, PermChip, Diff, Files, and PTY tab', async ({ app, core }) => {
  core.shell(core.project('local'), 'alpha');
  const frames: Record<string, unknown>[] = [];
  let feedSocket: { send: (data: string) => void } | null = null;
  let sideStarted = false;

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const r = msg.request as { op?: string; id?: string; session?: string; machine?: string; label?: string; request?: { op?: string; session?: string; root?: string; path?: string } } | undefined;
      if (msg.layout_feed) feedSocket = ws;

      if (msg.chat === 'remote-1') {
        frames.push(msg);
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'chat_page',
                session: 'remote-1',
                page: {
                  schema_version: 1,
                  generation: 1,
                  events: [
                    { schema_version: 1, cursor: 1, data: { kind: 'message', role: 'user', text: 'Check remote repo' } },
                    { schema_version: 1, cursor: 2, data: { kind: 'message', role: 'assistant', text: 'Remote agent is live' } },
                  ],
                  before: null,
                  end: 2,
                  banner: null,
                  skipped: 0,
                },
              },
            },
          }),
        );
        return;
      }

      if (r?.op === 'machine_status' && !r.label) {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machines', machines: [{ machine: 'macbook', channel: { state: 'up' } }], local: { label: 'This Mac', active_workers: 0, max_workers: null } } } }));
        return;
      }

      if (msg.watch === 'remote-1') {
        frames.push(msg);
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'ack' } } }));
        ws.send(binaryOutputFrame('remote-1', 'remote-pty$ ready\n'));
        return;
      }
      if (msg.ack === 'remote-1' || msg.unwatch === 'remote-1') return;

      if (r?.op === 'session_context' && r.id === 'remote-1') {
        frames.push(msg);
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: { type: 'session_context', used: 80_000, window: 200_000, used_percentage: 40, model: 'claude-sonnet-4-20250514' },
            },
          }),
        );
        return;
      }

      if (r?.op === 'pr_chip' && r.id === 'remote-1') {
        frames.push(msg);
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'pr_chip', chip: null } } }));
        return;
      }

      if (r?.op === 'set_mode' && r.id === 'remote-1') {
        frames.push(msg);
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'ack' } } }));
        return;
      }

      if (r?.op === 'handoff_preview' && r.id === 'remote-1') {
        frames.push(msg);
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: { Ok: { type: 'handoff', text: 'Remote handoff summary', bytes: 22, prompts: 1, files: [] } },
          }),
        );
        return;
      }

      if (r?.op === 'remote' && r.machine === 'macbook') {
        frames.push(msg);
        const inner = r.request;
        if (inner?.op === 'diff_list') {
          ws.send(
            JSON.stringify({
              id: msg.id,
              response: {
                Ok: {
                  type: 'diff',
                  base: { kind: 'commit', sha: 'abc1234' },
                  files: [{ path: 'src/remote.ts', status: 'M', old_path: null, additions: 3, deletions: 1, binary: false }],
                  truncated: false,
                },
              },
            }),
          );
          return;
        }
        if (inner?.op === 'diff_file') {
          ws.send(
            JSON.stringify({
              id: msg.id,
              response: {
                Ok: {
                  type: 'diff_file',
                  path: inner.path ?? 'src/remote.ts',
                  status: 'M',
                  old_path: null,
                  binary: false,
                  too_large: false,
                  patch: '@@ -1,1 +1,2 @@\n+export const remote = true;\n',
                },
              },
            }),
          );
          return;
        }
        if (inner?.op === 'files_list') {
          ws.send(
            JSON.stringify({
              id: msg.id,
              response: {
                Ok: {
                  type: 'files',
                  entries: [{ name: 'remote.ts', dir: false, ignored: false, git: 'M' }],
                },
              },
            }),
          );
          return;
        }
        if (inner?.op === 'start') {
          sideStarted = true;
          ws.send(
            JSON.stringify({
              id: msg.id,
              response: {
                Ok: {
                  type: 'started',
                  session: {
                    id: 'remote-side-1',
                    kind: 'claude',
                    project: '/srv/app',
                    cwd: '/srv/app',
                    label: 'Side chat',
                    state: 'running',
                    machine: 'macbook',
                    side_chat: true,
                    attention: { working: false, waiting: false, stalled: false, completion_seq: 0, last_activity: 1 },
                    pending: [],
                    untested: false,
                  },
                },
              },
            }),
          );
          return;
        }
      }

      if (msg.chat === 'remote-side-1') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'chat_page',
                session: 'remote-side-1',
                page: { schema_version: 1, generation: 1, events: [], before: null, end: 0, banner: null, skipped: 0 },
              },
            },
          }),
        );
        return;
      }

      server.send(raw);
    });

    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (msg?.event === 'snapshot') {
        const like = msg.sessions[0] as Record<string, unknown>;
        const remote = {
          ...like,
          id: 'remote-1',
          kind: 'claude',
          project: '/srv/app',
          cwd: '/srv/app',
          label: 'remote agent',
          machine: 'macbook',
          permission_mode: 'accept edits',
          mode_state: { skip: 'available' },
          pending: [],
        };
        const extras = sideStarted
          ? [{ ...remote, id: 'remote-side-1', label: 'Side chat', side_chat: true }]
          : [];
        return ws.send(JSON.stringify({ ...msg, sessions: [...msg.sessions, remote, ...extras] }));
      }
      ws.send(raw);
    });
  });

  await openWindow(app);
  core.shell(core.project('local'), 'beta');

  const projects = app.getByRole('navigation', { name: 'Projects' });
  await expect(projects.locator('button[title*="Runs on macbook"]')).toBeVisible();
  await app.locator('.grp[data-project="app"] .row.head .n b').click(); // an ordinary session has no row: its project's head opens it

  // 1. ChatView renders initial remote transcript + live pushed event.
  const chat = app.locator('.chat[data-session="remote-1"]');
  await expect(chat).toBeVisible();
  await expect(chat.getByText('Check remote repo')).toBeVisible();
  await expect(chat.getByText('Remote agent is live')).toBeVisible();
  feedSocket!.send(
    JSON.stringify({
      event: 'chat',
      session: 'remote-1',
      page: {
        schema_version: 1,
        generation: 1,
        events: [{ schema_version: 1, cursor: 3, data: { kind: 'message', role: 'assistant', text: 'Live pushed remote line' } }],
        before: null,
        end: 3,
        banner: null,
        skipped: 0,
      },
    }),
  );
  await expect(chat.getByText('Live pushed remote line')).toBeVisible();

  // 2. ContextRing renders remote context fill.
  await expect(app.getByRole('img', { name: 'Context 80k / 200k' })).toBeVisible();

  // 3. PermChip renders and sends set_mode for remote Claude session.
  const permChip = app.locator('button.ch.perm[data-mode="accept edits"]');
  await expect(permChip).toBeVisible();
  await permChip.click();
  await app.getByRole('menuitemradio', { name: 'Plan' }).click();
  await expect.poll(() =>
    frames.some((f) => {
      const req = f.request as { op?: string; id?: string; mode?: string } | undefined;
      return req?.op === 'set_mode' && req.id === 'remote-1' && req.mode === 'plan';
    }),
  ).toBe(true);

  // 4. SideChat button is visible and starts a remote side chat.
  await app.getByRole('button', { name: 'Side chat' }).click();
  await expect.poll(() =>
    frames.some((f) => (f.request as { op?: string; id?: string } | undefined)?.op === 'handoff_preview'),
  ).toBe(true);
  await expect.poll(() =>
    frames.some((f) => {
      const req = f.request as { op?: string; machine?: string; request?: { op?: string } } | undefined;
      return req?.op === 'remote' && req.machine === 'macbook' && req.request?.op === 'start';
    }),
  ).toBe(true);

  // 5. Diff panel renders remote diff list & patch.
  await app.locator('#icon-diff').click();
  await expect(app.getByRole('region', { name: 'Diff of src/remote.ts' })).toBeVisible();
  await expect(app.getByText('export const remote = true;')).toBeVisible();

  // 6. Files sidebar renders remote files list.
  await app.locator('#icon-files').click();
  await expect(app.locator('aside.sbar[data-side="left"]').getByText('remote.ts', { exact: true })).toBeVisible();

  // 7. Raw PTY remains accessible in the PTY tab of the side pane.
  await app.locator('#icon-terminal').click();
  await expect(app.locator('.xterm-rows').filter({ hasText: 'remote-pty$ ready' })).toHaveCount(1);
});

test('unknown_feed_kind: unknown feed item kind renders as skipped without crashing or leaking raw JSON', async ({ app, core }) => {
  core.shell(core.project('local'), 'alpha');
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      if (msg.chat === 'remote-fwd') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'chat_page',
                session: 'remote-fwd',
                page: {
                  schema_version: 1,
                  generation: 1,
                  events: [
                    { schema_version: 1, cursor: 1, data: { kind: 'message', role: 'assistant', text: 'Known remote message' } },
                    { schema_version: 1, cursor: 2, data: { kind: 'command', name: '/compact', secret: 'RAW_UNKNOWN_KIND_PAYLOAD' } },
                    { schema_version: 1, cursor: 3, data: { kind: 'boundary', from: 'A', to: 'B' } },
                  ],
                  before: null,
                  end: 3,
                  banner: null,
                  skipped: 0,
                },
              },
            },
          }),
        );
        return;
      }
      if (msg.request?.op === 'machine_status' && !msg.request?.label) {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machines', machines: [{ machine: 'macbook', channel: { state: 'up' } }], local: { label: 'This Mac', active_workers: 0, max_workers: null } } } }));
        return;
      }
      if (msg.request?.op === 'pr_chip' || msg.request?.op === 'session_context') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'unknown' } } }));
        return;
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (msg?.event === 'snapshot') {
        const like = msg.sessions[0] as Record<string, unknown>;
        const remote = { ...like, id: 'remote-fwd', kind: 'claude', project: '/srv/app', cwd: '/srv/app', label: 'future remote', machine: 'macbook', pending: [] };
        return ws.send(JSON.stringify({ ...msg, sessions: [...msg.sessions, remote] }));
      }
      ws.send(raw);
    });
  });

  await openWindow(app);
  core.shell(core.project('local'), 'beta');
  const projects = app.getByRole('navigation', { name: 'Projects' });
  await expect(projects.locator('button[title*="Runs on macbook"]')).toBeVisible();
  await app.locator('.grp[data-project="app"] .row.head .n b').click(); // an ordinary session has no row: its project's head opens it

  const chat = app.locator('.chat[data-session="remote-fwd"]');
  await expect(chat.getByText('Known remote message')).toBeVisible();
  await expect(chat.locator('.skipped')).toHaveText('Some lines could not be shown');
  expect(await chat.innerText()).not.toContain('RAW_UNKNOWN_KIND_PAYLOAD');
});

test('older_protocol_fallback: unsupported_version on remote chat falls back cleanly to raw PTY with notice and no retry loop', async ({ app, core }) => {
  core.shell(core.project('local'), 'alpha');
  let chatCalls = 0;
  let contextCalls = 0;
  const sentKeys: string[] = [];

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      if (msg.chat === 'remote-old') {
        chatCalls += 1;
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: { Err: 'unsupported_version: macbook runs an older Nunchiro without remote chat support' },
          }),
        );
        return;
      }
      if (msg.request?.op === 'machine_status' && !msg.request?.label) {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machines', machines: [{ machine: 'macbook', channel: { state: 'up' } }], local: { label: 'This Mac', active_workers: 0, max_workers: null } } } }));
        return;
      }
      if (msg.watch === 'remote-old') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'ack' } } }));
        ws.send(binaryOutputFrame('remote-old', 'older-remote$ fallback ok\n'));
        return;
      }
      if (msg.ack === 'remote-old' || msg.unwatch === 'remote-old') return;
      if (msg.request?.op === 'send_text' && msg.request?.id === 'remote-old') {
        sentKeys.push(String(msg.request.text));
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'ack' } } }));
        return;
      }
      if (msg.request?.op === 'session_context' || msg.request?.op === 'pr_chip') {
        if (msg.request.op === 'session_context' && msg.request.id === 'remote-old') contextCalls += 1;
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: { Err: 'unsupported_version: macbook runs an older Nunchiro without remote chat support' },
          }),
        );
        return;
      }
      server.send(raw);
    });
    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (msg?.event === 'snapshot') {
        const like = msg.sessions[0] as Record<string, unknown>;
        const remote = { ...like, id: 'remote-old', kind: 'claude', project: '/srv/app', cwd: '/srv/app', label: 'old remote', machine: 'macbook', pending: [] };
        return ws.send(JSON.stringify({ ...msg, sessions: [...msg.sessions, remote] }));
      }
      ws.send(raw);
    });
  });

  await openWindow(app);
  core.shell(core.project('local'), 'beta');
  const projects = app.getByRole('navigation', { name: 'Projects' });
  await expect(projects.locator('button[title*="Runs on macbook"]')).toBeVisible();
  const head = (name: string) => app.locator(`.grp[data-project="${name}"] .row.head .n b`); // an ordinary session has no row: its project's head opens it
  await head('app').click();

  // Falls back to raw PTY with a calm status notice naming the machine, and never loops chat requests.
  await expect(app.locator('.remote-pty-fallback')).toBeVisible();
  await expect(app.locator('.remote-pty-fallback')).toContainText('macbook');
  await expect(app.locator('.xterm-rows').filter({ hasText: 'older-remote$ fallback ok' })).toHaveCount(1);
  await app.getByRole('textbox', { name: 'Terminal: old remote (claude)' }).focus();
  await app.keyboard.type('z');
  await expect.poll(() => sentKeys.includes('z')).toBe(true);
  expect(chatCalls).toBe(1);

  // Carbon NIT 2: once marked olderRemote, switching away and back never issues new session_context or chat calls.
  const ctxBeforeSwitch = contextCalls;
  await head('local').click();
  await expect(app.locator('.remote-pty-fallback')).toHaveCount(0);
  await head('app').click();
  await expect(app.locator('.remote-pty-fallback')).toBeVisible();
  expect(chatCalls).toBe(1);
  expect(contextCalls).toBe(ctxBeforeSwitch);
});
