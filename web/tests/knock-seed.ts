// The knock's scene: a lead and a worker in project `p`, and the window's socket rewriting each snapshot so a message
// from another sender waits on the worker (knock.spec.ts, and the themes sweep).
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow } from './fixtures';

type Row = { id: string; sender: string; content: string; status: string; at: number; completion_seq: number; last_activity: number; keys: string[]; submit: boolean };
type Snap = { id: string; label?: string; teammate?: string; send_queue?: Row[]; send_log?: Row[]; send_waits?: Record<string, string> };
const BOT = { id: 'ada', name: 'Ada', job: 'lead', face: { shape: 'cat', tile: 'peach' }, seat: { kind: 'none' }, agent: 'claude', model: { rule: 'follow' } };
export const row = (id: string, sender: string, content: string): Row => ({ id, sender, content, status: 'queued', at: Date.UTC(2026, 0, 1, 14, 2), completion_seq: 0, last_activity: 0, keys: [], submit: true });

/** The window's socket: `edit` rewrites each snapshot's sessions, `sent` keeps every request op, `team_list` has Ada. The
 *  tree shows the bots' rows only with a `home` folder. */
export async function wire(app: Page, home = '') {
  // Every socket the page opens (a reconnect opens another): `again` resends each one's last snapshot.
  const replays = new Map<object, () => void>();
  const w = { edit: null as ((s: Snap) => void) | null, again: () => replays.forEach((f) => f()), sent: [] as { op: string; [k: string]: unknown }[] };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const r = typeof m === 'string' ? JSON.parse(m) : null;
      if (r?.request) w.sent.push(r.request);
      if (r?.request?.op === 'team_list') return ws.send(JSON.stringify({ id: r.id, response: { Ok: { teammates: [{ id: 'ada', name: 'Ada', job: 'lead', kind: 'claude' }], bots: [BOT], home } } }));
      // The knock's choices and `typing` are answered here: their rows exist only in the rewritten snapshot.
      if (['send_now', 'send_later', 'send_attach', 'send_detach', 'typing'].includes(r?.request?.op)) return ws.send(JSON.stringify({ id: r.id, response: { Ok: { type: 'ack' } } }));
      server.send(m);
    });
    server.onMessage((m) => {
      if (typeof m !== 'string') return ws.send(m);
      const f = JSON.parse(m) as { event?: string; sessions?: Snap[] };
      if (f.event !== 'snapshot') return ws.send(m);
      const replay = () => {
        const copy = JSON.parse(m) as { sessions?: Snap[] };
        if (w.edit) for (const s of copy.sessions ?? []) w.edit(s);
        ws.send(JSON.stringify(copy));
      };
      replays.set(ws, replay);
      replay();
    });
  });
  return w;
}

/** Sends the last snapshot again, rewritten, until the window has one (a snapshot comes only when something changes). */
export async function apply(app: Page, w: Awaited<ReturnType<typeof wire>>, ready: string) {
  await expect.poll(async () => (w.again(), app.locator(ready).count())).toBeGreaterThan(0);
}

export async function setup(app: Page, core: Core, home?: string) {
  const w = await wire(app, home);

  const project = core.project('p');
  const lead = core.agent(project, 'lead', 'x');
  const worker = core.agent(project, 'parser-fix', 'x', true);
  await openWindow(app);
  return { w, lead, worker };
}
