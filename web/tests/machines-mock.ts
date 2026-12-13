// Phase 3 PR 3: paired machines stood in for on the window's socket, with `machine_set` and `add_machine` changing the
// rows the next `machine_details` reads. The real core answers everything else.
import type { Page } from '@playwright/test';
import { expect, openWindow, type Core } from './fixtures';
import { goPage } from './settings-nav';

export type Req = { op: string; action?: { op: string; to?: string; access?: string }; alias?: string; access?: string; projects?: Record<string, string>; label?: string; retry?: boolean; host?: string };
type Row = { machine: string; channel: { state: string; since_ms: number; local_protocol: number }; access?: string; projects?: Record<string, string> };
export const row = (machine: string, state = 'up', extra: Partial<Row> = {}): Row => ({ machine, host: machine, user: null, port: null, keys: [], fingerprint: null, channel: { state, since_ms: 0, local_protocol: 2 }, ...extra } as Row);

/** `refuseSet`: that many `machine_set` requests are refused before one is taken. `trust`: the `machine_trust` reply. */
export async function mockMachines(app: Page, rows: Row[], opts: { refuseSet?: number; trust?: unknown; allowFull?: boolean } = {}) {
  const sent: Req[] = [];
  let refusals = opts.refuseSet ?? 0;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const reply = (id: number, response: unknown) => ws.send(JSON.stringify({ id, response }));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: Req };
      const r = msg.request;
      if (r) sent.push(r);
      const pick = (alias?: string) => (alias ? rows.filter((m) => m.machine === alias) : rows);
      if (r?.op === 'machine_details') reply(msg.id, { Ok: { type: 'machine_details', machines: pick(r.alias) } });
      else if (r?.op === 'machine_status') reply(msg.id, { Ok: { type: 'machines', machines: pick(r.label).map((m) => ({ machine: m.machine, status: 'x', channel: m.channel, access: m.access, projects: m.projects ?? {} })) } });
      else if (r?.op === 'add_machine') { rows.push(row(r.alias!)); reply(msg.id, { Ok: { type: 'ack' } }); }
      else if (r?.op === 'machine_set' && refusals > 0) { refusals--; reply(msg.id, { Err: 'settings.json could not be written' }); }
      else if (r?.op === 'machine_set') { const m = rows.find((x) => x.machine === r.alias)!; if (r.access) m.access = r.access; if (r.projects) m.projects = r.projects; reply(msg.id, { Ok: { type: 'ack' } }); }
      else if (r?.op === 'machine_aliases') reply(msg.id, { Ok: { type: 'machine_aliases', aliases: [] } });
      // The Link dialog's save: the link's access is the row's access the next status read reports.
      else if (r?.op === 'machine_policy' && r.action?.op === 'link') { const m = rows.find((x) => x.machine === r.action!.to); if (m && r.action.access) m.access = r.action.access; reply(msg.id, { Ok: { type: 'ack' } }); }
      // `allowFull: false`: the core's Allow Full access is off (Permissions & Approvals).
      else if (r?.op === 'agent_permission_get' && opts.allowFull === false) reply(msg.id, { Ok: { type: 'agent_permission', allow_full_access: false } });
      else if (r?.op === 'machine_probe') reply(msg.id, { Ok: { type: 'machine_probe', error: null } });
      else if (r?.op === 'machine_trust' && opts.trust) reply(msg.id, { Ok: opts.trust });
      else server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
  return sent;
}
/** A project on this Mac (a session runs in it), as the window and the core name it. */
export function localProject(core: Core) {
  core.shell(core.project('local'), 'alpha');
  return (core.cli('snapshot', '--json').sessions as { project: string }[])[0]!.project;
}
export async function openPage(app: Page, page: 'SSH machines' | 'Permissions & Approvals') {
  await openWindow(app);
  await app.getByRole('button', { name: 'Settings', exact: true }).click();
  await goPage(app, page);
  if (page === 'SSH machines') await expect(app.locator('.machines-page')).toBeVisible();
}
export const card = (app: Page, alias: string) => app.locator(`[data-machine="${alias}"]`);
export const sets = (sent: Req[]) => sent.filter((r) => r.op === 'machine_set');
/** Opens one machine's inline detail panel and its `Connection` part, where the saved address and its actions are
 *  (the `[data-machine]` block). The Machines page has no row list since the map and the inline detail. */
export async function openRow(app: Page, alias: string) {
  const panel = app.locator(`[data-machine-detail="${alias}"]`);
  const machine = app.locator(`[data-machine-node="${alias}"], [data-machine-item="${alias}"]`).first();
  // The page may open the panel by itself (after a pair): click only when it is still closed, so it does not toggle.
  await expect(machine).toBeVisible();
  if (!(await panel.isVisible())) await machine.click();
  await expect(panel).toBeVisible();
  const connection = panel.getByRole('button', { name: /^Connection/ });
  if ((await connection.getAttribute('aria-expanded')) !== 'true') await connection.click();
  await expect(app.locator(`[data-machine="${alias}"]`)).toBeVisible();
}
/** The 4-step pair form for a new address: `Link a machine`, then `Other address…` in its Machine menu. */
export async function openPairForm(app: Page) {
  await app.getByRole('button', { name: 'Link a machine', exact: true }).click();
  await app.getByRole('dialog', { name: /^Link This Mac to/ }).getByRole('combobox', { name: 'Machine' }).selectOption('other');
}
/** The access word on the map arrow from This Mac to a machine (the Link dialog changes it). */
export const accessChip = (app: Page, alias: string) => app.locator(`[data-edge="${alias}"] .mach-achip`);
