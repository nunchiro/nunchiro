// ACP SideChat and conversation Fork parity: running ACP sessions show Side chat (read-only) and
// Fork from here on user/assistant messages while keeping Rewind strictly Claude-only.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import type { Session } from '../src/types';
import { agentsToml, fakeAcp, owner, ownerOk, tomlEntry } from './acp-fakes';
import { expect, openWindow, test, type Core } from './fixtures';

type Req = { op: string; [key: string]: unknown };

function watchWs(app: Page) {
  const sent: Req[] = [];
  app.on('websocket', (ws) => {
    ws.on('framesent', (f) => {
      if (typeof f.payload !== 'string') return;
      try {
        const msg = JSON.parse(f.payload);
        if (msg.request) sent.push(msg.request as Req);
      } catch {
        // ignore non-JSON frames
      }
    });
  });
  return { sent, ops: (op: string) => sent.filter((r) => r.op === op) };
}

function startFakeAcp(core: Core, name: string, modes: string[] = []) {
  const cmd = fakeAcp(core, name, `${name} 1.5.28`, modes);
  fs.writeFileSync(agentsToml(core), tomlEntry(name, cmd));
  const hash = ownerOk(core, { op: 'acp_agent_status', name }).view.hash as string;
  ownerOk(core, { op: 'acp_agent_grant', name, hash });
  const id = owner(core, {
    op: 'start',
    session: { kind: 'acp', project: core.project('demo'), args: [name], model: null, effort: null, resume: null },
  }).Ok!.session.id as string;
  return { id, log: path.join(core.home, `${name}.log`) };
}

test('acp_sidechat_and_fork_parity: Side chat opens read-only, Fork works on ACP rows, Rewind stays absent', async ({ app, core }) => {
  const { id } = startFakeAcp(core, 'talker', ['modes:request-review,accept-edits,plan']);
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as Session[]).find((s) => s.id === id)?.state).toBe('running');

  const w = watchWs(app);
  await openWindow(app);
  await app.locator(`.tab[data-tab="${id}"]`).click();

  // Send two turns via composer so ACP chat renders user and assistant message rows.
  const box = app.locator('.cbox textarea').first();
  await box.fill('say:first-acp-reply');
  await box.press('Enter');
  const chat = app.locator(`.chat[data-session="${id}"]`);
  await expect(chat.getByText('first-acp-reply', { exact: true })).toBeVisible();

  await box.fill('say:second-acp-reply');
  await box.press('Enter');
  await expect(chat.getByText('second-acp-reply', { exact: true })).toBeVisible();

  // 1. Header Side chat button is shown for running ACP session and opens a read-only ACP Side chat.
  const sideBtn = app.getByRole('button', { name: 'Side chat' });
  await expect(sideBtn).toBeVisible();
  await sideBtn.click();

  await expect.poll(() =>
    w.ops('handoff_preview').some((r) => r.id === id && r.last_five === true),
  ).toBe(true);
  await expect.poll(() =>
    w.ops('start').some((r) => {
      const s = r.session as { kind?: string; args?: string[] } | undefined;
      return (
        s?.kind === 'acp' &&
        Array.isArray(s.args) &&
        s.args[0] === 'talker' &&
        s.args[1] === '--nunchiro-read-only' &&
        s.args[2] === '--nunchiro-side-chat' &&
        s.args[3] === id
      );
    }),
  ).toBe(true);
  await expect(app.locator('[data-side-chat]')).toBeVisible();
  // The ACP Side chat's permission chip is locked to Read-only.
  const sidePerm = app.locator('button.ch.perm[disabled]');
  await expect(sidePerm).toHaveText('Read-only');

  // 2. Message rows show Fork from here on both user and assistant messages, while Rewind stays absent.
  const userRow = chat.locator('.message-row').filter({ hasText: 'say:first-acp-reply' });
  const assistantRow = chat.locator('.message-row').filter({ hasText: 'first-acp-reply' }).nth(1);
  await userRow.hover();
  await expect(userRow.getByRole('button', { name: 'Fork from here', exact: true })).toBeVisible();
  await expect(userRow.getByRole('button', { name: 'Rewind', exact: true })).toHaveCount(0);

  await assistantRow.hover();
  const forkBtn = assistantRow.getByRole('button', { name: 'Fork from here', exact: true });
  await expect(forkBtn).toBeVisible();
  await expect(assistantRow.getByRole('button', { name: 'Rewind', exact: true })).toHaveCount(0);

  // 3. Clicking Fork from here dispatches handoff_preview with `through` and starts a new ACP session.
  const startsBefore = w.ops('start').length;
  await forkBtn.click();
  await expect.poll(() =>
    w.ops('handoff_preview').some((r) => r.id === id && typeof r.through === 'string' && r.through.includes(':')),
  ).toBe(true);
  await expect.poll(() => w.ops('start').length).toBeGreaterThan(startsBefore);
  const forkStart = w.ops('start').slice(startsBefore).find((r) => {
    const s = r.session as { kind?: string; args?: string[] } | undefined;
    return s?.kind === 'acp' && Array.isArray(s.args) && s.args.length === 1 && s.args[0] === 'talker';
  });
  expect(forkStart).toBeTruthy();
  const forkSession = forkStart!.session as { model?: string; effort?: string };
  expect(forkSession.model).toBe('fast');
  expect(forkSession.effort).toBe('high');
  await expect(app.locator('[data-handoff-chip]')).toBeVisible();
});

test('remote_acp_side_chat: remote ACP session shows Side chat and dispatches wrapped remote start', async ({ app, core }) => {
  core.shell(core.project('local'), 'alpha');
  let sideStarted = false;
  const remoteStarts: Record<string, unknown>[] = [];

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    // Per socket: the chat feed socket can get a snapshot too, and a shared resend then skips the window's socket.
    let snapshot = () => {}; // sends the last snapshot again, as a real core does when a session starts
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const r = msg.request as
        | { op?: string; id?: string; machine?: string; request?: { op?: string; session?: Record<string, unknown> } }
        | undefined;

      if (msg.chat === 'remote-acp-1') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'chat_page',
                session: 'remote-acp-1',
                page: {
                  schema_version: 1,
                  generation: 1,
                  events: [
                    { schema_version: 1, cursor: 1, data: { kind: 'message', role: 'user', text: 'Inspect remote ACP' } },
                    { schema_version: 1, cursor: 2, data: { kind: 'message', role: 'assistant', text: 'Remote ACP reply' } },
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

      if (msg.chat === 'remote-acp-side-1') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'chat_page',
                session: 'remote-acp-side-1',
                page: { schema_version: 1, generation: 1, events: [], before: null, end: 0, banner: null, skipped: 0 },
              },
            },
          }),
        );
        return;
      }

      if (r?.op === 'handoff_preview' && r.id === 'remote-acp-1') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: { Ok: { type: 'handoff', text: 'Remote ACP handoff summary', bytes: 26, prompts: 1, files: [] } },
          }),
        );
        return;
      }

      if (r?.op === 'pr_chip' && r.id === 'remote-acp-1') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'pr_chip', chip: null } } }));
        return;
      }

      if (r?.op === 'remote' && r.machine === 'macbook' && r.request?.op === 'start') {
        sideStarted = true;
        remoteStarts.push(r as Record<string, unknown>);
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'started',
                session: {
                  id: 'remote-acp-side-1',
                  kind: 'acp',
                  acp_agent: 'opencode',
                  project: '/srv/app',
                  cwd: '/srv/app',
                  label: 'Side chat',
                  state: 'running',
                  machine: 'macbook',
                  side_chat: true,
                  read_only: true,
                  side_parent: 'remote-acp-1',
                  attention: { working: false, waiting: false, stalled: false, completion_seq: 0, last_activity: 1 },
                  pending: [],
                  untested: false,
                },
              },
            },
          }),
        );
        snapshot();
        return;
      }

      server.send(raw);
    });

    server.onMessage((raw) => {
      const msg = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (msg?.event !== 'snapshot') return ws.send(raw);
      snapshot = () => {
        const like = msg.sessions[0] as Record<string, unknown>;
        const remote = {
          ...like,
          id: 'remote-acp-1',
          kind: 'acp',
          acp_agent: 'opencode',
          project: '/srv/app',
          cwd: '/srv/app',
          label: 'remote opencode',
          machine: 'macbook',
          pending: [],
        };
        const extras = sideStarted
          ? [{ ...remote, id: 'remote-acp-side-1', label: 'Side chat', side_chat: true, read_only: true, side_parent: 'remote-acp-1' }]
          : [];
        ws.send(JSON.stringify({ ...msg, sessions: [...msg.sessions, remote, ...extras] }));
      };
      snapshot();
    });
  });

  await openWindow(app);
  core.shell(core.project('local'), 'beta');

  // An ordinary session has no row: its project's head opens it.
  await app.locator('.grp[data-project="app"] .row.head .n b').click();

  const chat = app.locator('.chat[data-session="remote-acp-1"]');
  await expect(chat).toBeVisible();
  await expect(chat.getByText('Remote ACP reply')).toBeVisible();

  const sideBtn = app.getByRole('button', { name: 'Side chat' });
  await expect(sideBtn).toBeVisible();
  await sideBtn.click();

  await expect.poll(() => remoteStarts.length).toBe(1);
  const sent = remoteStarts[0] as { op: string; machine: string; request: { op: string; session: { kind: string; project: string; args: string[] } } };
  expect(sent.op).toBe('remote');
  expect(sent.machine).toBe('macbook');
  expect(sent.request.op).toBe('start');
  expect(sent.request.session.kind).toBe('acp');
  expect(sent.request.session.project).toBe('/srv/app');
  expect(sent.request.session.args.slice(0, 4)).toEqual([
    'opencode',
    '--nunchiro-read-only',
    '--nunchiro-side-chat',
    'remote-acp-1',
  ]);
  expect(sent.request.session.args[4]).toBeTruthy();

  await expect(app.locator('[data-side-chat]')).toBeVisible();
  await expect(app.locator('button.ch.perm[disabled]')).toHaveText('Read-only');
});
