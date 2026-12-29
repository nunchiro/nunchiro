// What the sidebar's row specs share: a real core whose snapshots the window's socket patches by session label, and the
// machine list it answers.
import type { Page } from '@playwright/test';

export type St = 'need' | 'fail' | 'work' | 'idle' | 'ended' | 'dead' | 'shut';
/** A patch by label: `parent` names another label; `age` in minutes; `asks` pending permission asks. */
export type P = { st?: St; parent?: string; kind?: 'claude' | 'codex'; machine?: string; asks?: number; age?: number; children?: number; as?: string; level?: string; model?: string; account?: string; /** Runs again: a closed row the core resumed. */ run?: true; /** This many more sessions like it, under ids of their own. */ copies?: number; /** Messages of another sender in its queue: minutes waited, why, and the words. */ mail?: [age: number, wait?: string, words?: string][] };
type Machine = string | { machine: string; access: string; channel?: { state: string }; projects?: Record<string, string> };
export type Opts = { now?: number; listed?: { project: string; path: string; label: string }[]; machines?: Machine[]; gone?: { project: string; name: string }[]; /** Keeps a request from the core until this ends. */ hold?: (r: { op: string; operation?: string }) => Promise<void> | undefined };

export const MIN = 60_000;

export async function harness(app: Page, opts: Opts = {}) {
  let patches: Record<string, P> = {};
  let last = '';
  const sockets: { send(m: string): void }[] = [];
  const apply = (raw: string) => {
    const msg = JSON.parse(raw);
    const now = opts.now ?? Date.now();
    const copies: unknown[] = [];
    const id = (label: string) => (msg.sessions ?? []).find((s: { label: string }) => s.label === label)?.id;
    for (const s of msg.sessions ?? []) {
      const p = patches[s.label];
      if (!p) continue;
      const at = now - (p.age ?? 5) * MIN;
      const st = p.st ?? 'idle';
      Object.assign(s.attention, { working: st === 'work', waiting: st === 'need', failed: st === 'fail', stale: false, input_blocked: false, last_activity: at, working_since: st === 'work' ? at : 0 });
      if (p.kind) s.kind = p.kind;
      if (p.parent) s.parent = id(p.parent);
      if (p.machine) s.machine = p.machine;
      if (p.mail) Object.assign(s, { send_queue: p.mail.map(([age, , words], i) => ({ id: `m${i}`, sender: 'core', content: words ?? `Message ${i}`, status: 'queued', at: now - age * MIN })), send_waits: Object.fromEntries(p.mail.flatMap(([, why], i) => (why ? [[`m${i}`, why]] : []))) });
      if (p.run) Object.assign(s, { state: 'running', closed_at: undefined, ended_at: undefined });
      if (p.level) Object.assign(s, { level: p.level, model: p.model });
      if (p.account) Object.assign(s, { account: p.account, model: p.model });
      // `dead`: the core's own failed state, the agent gone (not a live session with a failure flag).
      if (st === 'dead') Object.assign(s, { state: 'failed', ended_at: at });
      // `shut`: closed by hand earlier today; it is a done item at once, with no 10 minutes as a row.
      if (st === 'shut') Object.assign(s, { state: 'closed', ended_at: at, closed_at: at });
      if (p.children !== undefined) s.children = { running: p.children, needs_you: 0, failed: 0 };
      if (st === 'ended') Object.assign(s, { state: 'exited', ended_at: at, started_at: at - 4 * MIN });
      if (p.as) s.label = p.as; // last use of the label as a key is above
      const n = p.asks ?? (st === 'need' ? 1 : 0);
      s.pending = Array.from({ length: n }, (_, i) => ({ id: `d-${s.label}-${i}`, session_id: s.id, scope: s.project, kind: 'permission', text: `Run step ${i}`, choices: [], observed_at: at, actionable: false }));
      for (let i = 0; i < (p.copies ?? 0); i++) copies.push({ ...s, id: `${s.id}-${i}`, label: `${s.label}-${i}`, pending: s.pending.map((d: { id: string }) => ({ ...d, id: `${d.id}-${i}`, session_id: `${s.id}-${i}` })) });
    }
    msg.sessions?.push(...copies);
    return JSON.stringify(msg);
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    sockets.push(ws);
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? (JSON.parse(m) as { id: number; request?: { op: string; operation?: string; label?: string } }) : null;
      const r = frame?.request;
      const ok = (body: unknown) => ws.send(JSON.stringify({ id: frame!.id, response: { Ok: body } }));
      if (r?.op === 'machine_status' && !r.label) return ok({ type: 'machines', machines: (opts.machines ?? []).map((m) => ({ status: 'x', channel: { state: 'up' }, ...(typeof m === 'string' ? { machine: m, access: 'full' } : m) })) });
      if (r?.op === 'worktree' && r.operation === 'list' && (opts.gone || opts.listed))
        return ok({ type: 'worktree', worktrees: opts.listed ?? (opts.gone ?? []).map((g) => ({ project: g.project, path: `${g.project}/.wt/${g.name}`, branch: `feat/${g.name}`, label: g.name, missing: true })) });
      const wait = r && opts.hold?.(r);
      if (wait) return void wait.then(() => server.send(m));
      server.send(m);
    });
    server.onMessage((m) => ws.send(typeof m === 'string' && JSON.parse(m).event === 'snapshot' ? apply((last = m)) : m));
  });
  return (next: Record<string, P>) => {
    patches = next;
    if (last) for (const ws of sockets) ws.send(apply(last));
  };
}

export const row = (app: Page, id: string) => app.locator(`.tree button.row.wt2[data-menu-session="${id}"]`);
export const head = (app: Page, name: string) => app.locator(`.tree .grp[data-project="${name}"] > .row.head`);

/** The sidebar's holds still under the pointer or focus: away from both, pending changes apply. */
export async function letGo(app: Page) {
  await app.mouse.move(1200, 700);
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
}
export const link = (app: Page) => app.evaluate(() => window.dispatchEvent(new Event('nunchiro:machines-changed')));
export async function viewMenu(app: Page) {
  await app.getByRole('button', { name: 'View options' }).click();
  return app.getByRole('menu', { name: 'View options' });
}
