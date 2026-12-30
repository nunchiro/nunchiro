// The Inspector's socket stand-in (inspector-01.spec.ts, inspector-look.spec.ts): a real core behind it, the reads a test
// needs answered here (children, machines, editors, git, team), and the way to open the widget.
import type { Page } from '@playwright/test';
import { expect, openChat } from './fixtures/chat/harness';
import type { AskView, Session } from '../src/types';

export type Req = { op: string; [k: string]: unknown };
export type Child = { id: string; label: string; state?: 'need' | 'fail' | 'work' | 'idle' | 'ended'; machine?: string; age?: number; teammate?: string; asks?: number; kind?: Session['kind'] };
/** `asks` are the questions in each snapshot, read as it goes out; `push` of the seed sends the last snapshot again.
 *  `reply` answers a request in the core's place (`{ Err }` refuses it), `late` when its promise ends; `patch` changes the
 *  session in view, or the one `of` names. */
export type Opts = { asks?: AskView[]; children?: Child[]; machines?: string[]; reply?: (r: Req) => object | undefined; late?: (r: Req) => Promise<object> | undefined; patch?: Partial<Session>; of?: string; team?: { id: string; name: string; lead?: boolean; project?: string }[] };

export const MIN = 60_000;
/** A child session as the snapshot would carry it, made from its parent's row. */
export function child(parent: Session, c: Child, now: number): Session {
  const ago = now - (c.age ?? 5) * MIN;
  const st = c.state ?? 'work';
  return {
    ...parent,
    id: c.id,
    kind: c.kind ?? parent.kind,
    label: c.label,
    parent: parent.id,
    machine: c.machine,
    teammate: c.teammate,
    pending: Array.from({ length: c.asks ?? 0 }, (_, i) => ({ id: `${c.id}-${i}`, session_id: c.id, scope: 'turn', kind: 'permission' as const, text: 'Run a command', choices: [], observed_at: ago, actionable: false })),
    state: st === 'ended' ? 'exited' : 'running',
    started_at: ago - MIN,
    ended_at: st === 'ended' ? ago : undefined,
    attention: { ...parent.attention, working: st === 'work', waiting: st === 'need', failed: st === 'fail', stale: false, last_activity: ago, working_since: st === 'work' ? ago : 0 },
  };
}

/** The real core sends a list's git facts only when the request asks for them (diff/mod.rs), so the stand-in does too. */
export function asCore(r: Req, reply: object | undefined): object | undefined {
  if (r.op !== 'diff_list' || r.git === true || !reply) return reply;
  const { git: _unasked, ...list } = reply as { git?: unknown };
  return list;
}

export async function seed(page: Page, opts: Opts = {}) {
  const sent: Req[] = [];
  const now = Date.now();
  const last = new Map<object, () => void>(); // the window has more than one connection, and each gets the snapshots
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const ok = (id: number, body: unknown) => ws.send(JSON.stringify({ id, response: { Ok: body } }));
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? (JSON.parse(m) as { id: number; request?: Req }) : null;
      const r = frame?.request;
      if (r) sent.push(r);
      if (!frame || !r) return server.send(m);
      const late = opts.late?.(r);
      if (late) return void late.then((own) => ws.send(JSON.stringify({ id: frame.id, response: 'Err' in own ? own : { Ok: own } })));
      const own = asCore(r, opts.reply?.(r));
      if (own) ws.send(JSON.stringify({ id: frame.id, response: 'Err' in own ? own : { Ok: own } }));
      else if (r.op === 'team_list' && opts.team) ok(frame.id, { type: 'team', home: '', teammates: opts.team ?? [], bots: [] });
      else if (r.op === 'session_context') ok(frame.id, { type: 'session_context', used: 201_500, window: 1_000_000, model: 'claude-fable-5-2' });
      else if (r.op === 'subagents') ok(frame.id, { type: 'subagents', session: r.id, kids: [] });
      else if (r.op === 'machine_status' && !r.label) ok(frame.id, { type: 'machines', machines: (opts.machines ?? []).map((machine) => ({ machine, status: 'x', channel: { state: 'up' }, access: 'full-access' })) });
      else if (r.op === 'editor_apps') ok(frame.id, { type: 'editor_apps', apps: ['Visual Studio Code', 'Cursor', 'Zed'] });
      else if (r.op === 'open_in_editor') ok(frame.id, { type: 'ack' }); // the real core would start an app
      else if (r.op === 'diff_list') ok(frame.id, asCore(r, { type: 'diff', base: null, base_missing: false, files: [{ path: 'a.ts', status: 'modified', additions: 420, deletions: 18 }], truncated: false, git: { branch: 'feat/design-fnd-01-app', dirty: true, upstream: true, ahead: 0, behind: 0 } })!);
      else if (r.op === 'pr_branch') ok(frame.id, { type: 'pr_branch', pr: { url: 'https://github.com/nunchiro/nunchiro/pull/563', number: 563, state: 'checks_pass', failed: [] } });
      else if (r.op === 'worktree' && r.operation === 'list') ok(frame.id, { type: 'worktrees', worktrees: [] });
      else server.send(m);
    });
    const down = (m: string | Buffer) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (frame?.event === 'snapshot') last.set(ws, () => down(m));
      if (frame?.event === 'snapshot' && (opts.children?.length || opts.patch || opts.asks) && frame.sessions?.length) {
        const all = frame.sessions as Session[];
        const first = all.find((s) => s.id === opts.of) ?? all[0];
        const others = all.filter((s) => s !== first);
        const parent = { ...first, ...opts.patch };
        ws.send(JSON.stringify({ ...frame, ...(opts.asks ? { asks: opts.asks } : {}), sessions: [parent, ...others, ...(opts.children ?? []).map((c) => child(parent, c, now))] }));
      } else ws.send(m);
    };
    server.onMessage(down);
  });
  return { push: () => [...last.values()].forEach((f) => f()), sent, count: (op: string) => sent.filter((r) => r.op === op).length };
}

/** Opens the chat, then the Inspector through the composer's context ring (it lands on the right bar). */
export async function inspector(page: Page, id: string) {
  await openChat(page, id);
  await page.locator('.composer .context-ring-btn').click();
  const w = page.locator('.sbar[data-widget="inspector"] .insp');
  await expect(w).toBeVisible();
  return w;
}

/** Opens the Inspector from the command palette: the way that works for every state of a session, with or without a composer. */
export async function byPalette(page: Page, id: string) {
  await page.goto('/');
  await expect(page.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await page.locator(`.tab[data-tab="${id}"]`).click();
  await page.getByRole('button', { name: 'Open command palette' }).click();
  await page.getByRole('combobox', { name: 'Command palette search' }).fill('Open Inspector');
  await page.getByRole('option', { name: /Open Inspector/ }).first().click();
  const w = page.locator('.sbar[data-widget="inspector"] .insp');
  await expect(w).toBeVisible();
  return w;
}
