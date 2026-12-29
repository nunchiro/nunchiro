// Settings > Machines on the live fleet snapshot: the calm 1-Mac card, Map | List, the inline
// detail panel below the machines, the 2-field Link modal with its folder preview, Projects as the one folder editor,
// and the shared machine module (order, pill, start-picker rows, Desktop signs).
// The fleet is stood in for on the window's socket; the real core answers everything else.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { goPage } from './settings-nav';
import { fakes, gitRepo, PERMISSION, show, asking } from './decision-rows-seed';
import { icon, sidebar } from './d5b';
import { seed as seedTree } from './tree-seed';
import { chatPill, decisionSign, machineOrder, startTargets, type FleetMachine } from '../src/machines/fleet';

type Spec = { alias: string; state?: string; access?: string; projects?: Record<string, string>; folders?: Record<string, { path?: string; state: string; source?: string }>; active?: number; cores?: number; max?: number };
type Sent = { op: string; [k: string]: unknown };
const health = (name: string, cores = 10, active = 0) => ({
  v: 1, at_ms: Date.now(), machine: { id: name, name, form: 'laptop', os: 'macos', os_version: '15', arch: 'arm64', nunchiro: '0.1.101', protocol: 2 },
  hw: { cores, ram_gb: 32 }, capacity: { limit: 256, limit_reason: 'pty', owner_max: null, suggested: 24, active, starting: 0, held: 0 },
  heavy: { slots: 2, source: 'auto', running: 0, waiting: 0 },
  health: { memory: { level: 'normal', free_pct: 40 }, cpu: { load1: 1 }, disk: [{ role: 'state', free_gb: 212, total_gb: 500, level: 'normal' }], power: { source: 'ac' }, signals: {} },
  provides: ['os:macos'], accepts: { new_workers: true, reasons: [] },
});

/** The fleet on the socket. `aliases`: the SSH config candidates; `probe`: what a machine's folder search finds;
 *  `remote`: the labels of real local sessions the window is told run on `macbook`. */
async function fleet(app: Page, specs: Spec[], opts: { reverse?: boolean; aliases?: { name: string; host?: string }[]; origins?: Record<string, string>; probe?: Record<string, string[]>; localMax?: number; remote?: string[] } = {}) {
  const sent: Sent[] = [];
  const status = () => specs.map((m) => ({
    machine: m.alias, display_name: opts.reverse ? 'MacBook' : undefined, status: 'x', error: null, channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2, latency_ms: 30 },
    access: m.access ?? 'approval-required', projects: m.projects ?? {}, active_workers: m.active ?? 0,
    health: (m.state ?? 'up') === 'up' ? health(m.alias, m.cores ?? 10, m.active ?? 0) : undefined,
    policy: { placement: 'normal', pacing: 'automatic', max_workers: m.max ?? null }, folders: m.folders ?? {},
  }));
  const writable = () => specs.filter((m) => m.access !== 'read-only');
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const folderIds = new Set<number>();
    const ok = (id: number, body: unknown) => ws.send(JSON.stringify({ id, response: { Ok: body } }));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: Sent };
      const r = msg.request;
      if (r && ['machine_policy', 'remote', 'task', 'links', 'machine_status', 'machine_details'].includes(r.op)) sent.push(r);
      if (r?.op === 'machine_status' && !r.label) return ok(msg.id, { type: 'machines', machines: status(), local: { label: 'This Mac', active_workers: 5, max_workers: opts.localMax ?? null }, health: health('This Mac', 10, 5), fleet: { runs_on: 'this' }, totals: { writable_machines: 1 + writable().length, read_only_machines: specs.length - writable().length, active_workers: 5, capacity: 24 } });
      if (r?.op === 'machine_status') return ok(msg.id, { type: 'machines', machines: status().filter((m) => m.machine === r.label) });
      if (r?.op === 'machine_details') return ok(msg.id, { type: 'machine_details', machines: writable().map((m) => ({ machine: m.alias, host: m.alias, user: null, port: null, keys: [], fingerprint: null, channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2 }, access: m.access, projects: m.projects ?? {} })), local: { label: 'This Mac', active_workers: 5 } });
      if (r?.op === 'links') return ok(msg.id, { type: 'links', machine_id: '11111111-2222-4333-8444-555555555555', links: specs.map((m) => ({ from: '11111111-2222-4333-8444-555555555555', to: opts.reverse ? 'aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee' : m.alias, alias: m.alias, access: m.access ?? 'approval-required', transport: 'ssh', state: m.state === 'down' ? 'offline' : 'standby', editable: true })).concat(opts.reverse ? [{ from: 'aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee', to: '11111111-2222-4333-8444-555555555555', alias: 'macbook', access: 'read-only', transport: 'ssh', state: 'standby', editable: false }] : []) });
      if (r?.op === 'machine_aliases') return ok(msg.id, { type: 'machine_aliases', aliases: opts.aliases ?? [] });
      if (r?.op === 'machine_policy') return ok(msg.id, { type: 'ack' });
      if (r?.op === 'remote' && (r.request as Sent).op === 'health') return ok(msg.id, { type: 'health', health: health(String(r.machine), 16) });
      if (r?.op === 'remote' && (r.request as Sent).op === 'folder_probe') {
        const repos = (r.request as { repos: string[] }).repos;
        return ok(msg.id, { type: 'folder_probe', probe: { matches: Object.fromEntries(repos.filter((x) => opts.probe?.[x]).map((x) => [x, opts.probe![x]])), dirs_scanned: 12, truncated: false } });
      }
      if (r?.op === 'project_folders') folderIds.add(msg.id);
      server.send(raw);
    });
    // The real core's folder reply, with the projects' origins the test names (a temp project has no git remote).
    server.onMessage((raw) => {
      if ((!opts.origins && !opts.remote) || typeof raw !== 'string' || !raw.startsWith('{')) return ws.send(raw);
      const msg = JSON.parse(raw) as { id?: number; event?: string; sessions?: { label?: string; machine?: string }[]; response?: { Ok?: { origins?: Record<string, string> } } };
      if (msg.event === 'snapshot' && opts.remote) {
        for (const s of msg.sessions ?? []) if (s.label && opts.remote.includes(s.label)) s.machine = 'macbook';
        return ws.send(JSON.stringify(msg));
      }
      if (opts.origins && msg.id !== undefined && folderIds.has(msg.id) && msg.response?.Ok) {
        msg.response.Ok.origins = opts.origins;
        return ws.send(JSON.stringify(msg));
      }
      ws.send(raw);
    });
  });
  return sent;
}
const openMachines = async (app: Page) => {
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'machines');
  await expect(app.locator('.machines-page')).toBeVisible();
};
const page = (app: Page) => app.locator('.machines-page');
const detail = (app: Page, id: string) => app.locator(`[data-machine-detail="${id}"]`);
const openNode = (app: Page, id: string) => page(app).locator(`[data-machine-node="${id}"], [data-machine-item="${id}"]`).first().click();
const localProject = (core: Core) => {
  core.shell(core.project('demo'), 'alpha');
  return (core.cli('snapshot', '--json').sessions as { project: string }[])[0]!.project;
};
const TWO: Spec[] = [{ alias: 'macbook', access: 'auto' }];

test('one_mac_shows_one_card_and_no_balancing_word: one calm card, Link a machine, no map and no access word', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openMachines(app);
  await expect(page(app).locator('[data-machine-card="this-mac"]')).toHaveCount(1);
  await expect(page(app).locator('[data-machine-card="this-mac"]')).toContainText('This Mac');
  await expect(page(app).locator('[data-machine-card="this-mac"]')).toContainText(/workers · room for about \d+/);
  await expect(app.getByRole('button', { name: 'Link a machine' })).toBeVisible();
  await expect(page(app).locator('.mach-map, .mach-list')).toHaveCount(0);
  await expect(page(app).getByRole('group', { name: 'View' })).toHaveCount(0);
  for (const word of ['New work runs on', 'Any ready machine', 'balanc', 'Read only', 'Manual', 'Full access', 'Accept edits']) await expect(page(app)).not.toContainText(word);
  await expect(app.locator('.settings .phd')).not.toContainText(/\d+ machines/);
  // Opening the card marks it chosen (.mach-solo.on).
  const card = page(app).locator('[data-machine-card="this-mac"]');
  await expect(card).not.toHaveClass(/\bon\b/);
  await card.click();
  await expect(card).toHaveClass(/\bon\b/);
  await expect(card).toHaveAttribute('aria-expanded', 'true');
});

test('max_workers_has_no_presets: a number input with a stepper, empty = Automatic, no preset buttons', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const sent = await fleet(app, TWO);
  await openMachines(app);
  await openNode(app, 'this-mac');
  const cap = detail(app, 'this-mac').getByRole('region', { name: 'Capacity' });
  const input = cap.getByRole('spinbutton', { name: 'Max workers' });
  await expect(input).toHaveValue('');
  await expect(input).toHaveAttribute('placeholder', 'Automatic');
  await expect(cap.getByRole('button', { name: 'Lower Max workers' })).toBeVisible();
  await expect(cap.getByRole('button', { name: 'Raise Max workers' })).toBeVisible();
  // Zero presets: the only buttons are the stepper's two.
  await expect(cap.getByRole('button')).toHaveCount(2);
  await expect(cap.locator('select, [role="radio"]')).toHaveCount(0);
  await expect(cap).toContainText('Automatic. Room for about');
  await input.fill('3');
  await input.press('Enter');
  await expect.poll(() => sent.filter((r) => r.op === 'machine_policy').map((r) => r.action)).toContainEqual({ op: 'set', target: { kind: 'this_mac' }, max_workers: 3 });
});

test('start_pacing_row_gone: nothing slows a start, so Advanced has no pacing control; its other rows stay', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await fleet(app, TWO);
  await openMachines(app);
  await openNode(app, 'this-mac');
  const panel = detail(app, 'this-mac');
  await panel.getByRole('button', { name: /^Advanced/ }).click();
  await expect(panel.getByRole('spinbutton', { name: 'Heavy jobs at once' })).toBeVisible();
  await expect(panel.getByRole('spinbutton', { name: 'Low disk mark (GB)' })).toBeVisible();
  await expect(panel).not.toContainText(/pacing|very fast/i);
});

test('own_sessions_sentence_only_on_this_mac: a capped This Mac says it, a capped linked machine does not; neither shows a fixed project cap', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await fleet(app, [{ alias: 'macbook', access: 'auto', max: 3 }], { localMax: 2 });
  await openMachines(app);
  await openNode(app, 'this-mac');
  await expect(detail(app, 'this-mac')).toContainText('New workers above 2 are refused. Your own sessions are never refused.');
  await expect(detail(app, 'this-mac')).toContainText('Running workers stay open when the limit drops.');
  await openNode(app, 'macbook');
  await expect(detail(app, 'macbook')).toBeVisible();
  await expect(detail(app, 'macbook')).toContainText('New workers above 3 are refused.');
  await expect(detail(app, 'macbook')).not.toContainText('Your own sessions are never refused.');
  await expect(detail(app, 'macbook')).toContainText('Running workers stay open when the limit drops.');
});

test('own_sessions_sentence_only_with_a_cap: an Automatic This Mac has no such sentence (the capped help says it)', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await fleet(app, TWO);
  await openMachines(app);
  await openNode(app, 'this-mac');
  await expect(detail(app, 'this-mac')).toContainText('Automatic. Room for about');
  await expect(detail(app, 'this-mac')).not.toContainText('Your own sessions are never refused.');
});

test('machine_detail_opens_inline_below_cards_on_desktop: no drawer, the panel sits under the machines in the page', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [{ alias: 'macbook', access: 'auto' }, { alias: 'studio', state: 'down' }]);
  await openMachines(app);
  // 2-8 machines: the Map is the default view.
  await expect(page(app).getByRole('group', { name: 'View' }).getByRole('button', { name: 'Map' })).toHaveAttribute('aria-pressed', 'true');
  await expect(page(app).locator('.mach-map')).toBeVisible();
  await openNode(app, 'macbook');
  const panel = detail(app, 'macbook');
  await expect(panel).toBeVisible();
  // The Settings window is itself a dialog; inside its body there is no drawer and no second dialog.
  await expect(page(app).locator('.mach-drawer, [role="dialog"]')).toHaveCount(0);
  expect(await panel.evaluate((el) => getComputedStyle(el).position)).not.toBe('fixed');
  const map = await page(app).locator('.mach-map').boundingBox();
  const box = await panel.boundingBox();
  expect(box!.y).toBeGreaterThanOrEqual(map!.y + map!.height - 1);
  expect(Math.abs(box!.x - map!.x)).toBeLessThan(2);
  // Another machine replaces it in the same place; one panel at a time.
  await openNode(app, 'this-mac');
  await expect(detail(app, 'this-mac')).toBeVisible();
  await expect(page(app).locator('[data-machine-detail]')).toHaveCount(1);
});

test('link_modal_previews_folders_before_link: Machine + 5-level Access, the check lists found folders, one click links', async ({ app, core }) => {
  const project = localProject(core);
  const sent = await fleet(app, TWO, { aliases: [{ name: 'studio', host: 'studio.local' }], origins: { [project]: 'github.com/acme/demo' }, probe: { 'github.com/acme/demo': ['/Users/k/Projects/demo'] } });
  await openMachines(app);
  await app.getByRole('button', { name: 'Link a machine' }).click();
  const modal = app.getByRole('dialog', { name: /^Link This Mac to/ });
  await expect(modal).toBeVisible();
  const vp = app.viewportSize()!;
  const scrim = (await modal.locator('..').boundingBox())!;
  const mb = (await modal.boundingBox())!;
  expect(Math.abs((mb.x + mb.width / 2) - (scrim.x + scrim.width / 2)), 'Link modal horizontally centered in scrim').toBeLessThanOrEqual(2);
  expect(Math.abs((mb.y + mb.height / 2) - (scrim.y + scrim.height / 2)), 'Link modal vertically centered in scrim').toBeLessThanOrEqual(2);
  expect(Math.abs((mb.x + mb.width / 2) - vp.width / 2), 'Link modal horizontally centered in viewport').toBeLessThanOrEqual(10);
  expect(Math.abs((mb.y + mb.height / 2) - vp.height / 2), 'Link modal vertically centered in viewport').toBeLessThanOrEqual(10);
  const access = modal.getByRole('radiogroup', { name: 'Access' });
  await expect(access.getByRole('radio')).toHaveText(['Read only', 'Manual', 'Accept edits', 'Auto', 'Full access']);
  await expect(access.getByRole('radio', { name: 'Manual' })).toHaveAttribute('aria-checked', 'true');
  await expect(modal).toContainText('Start sessions there. Every edit and command asks you first.');
  await modal.getByRole('combobox', { name: 'Machine' }).selectOption('cand:studio');
  await expect(app.getByRole('dialog', { name: 'Link This Mac to studio' })).toBeVisible();
  const check = modal.locator('.mach-check');
  await expect(check).toContainText('Folders found:');
  await expect(check).toContainText('demo');
  await expect(check).toContainText('/Users/k/Projects/demo');
  await expect(check).toContainText('16 cores');
  // Nothing is saved before the click, and there is no hold button.
  expect(sent.filter((r) => r.op === 'machine_policy')).toEqual([]);
  await expect(modal.locator('[data-hold]')).toHaveCount(0);
  await modal.getByRole('button', { name: 'Link', exact: true }).click();
  await expect.poll(() => sent.filter((r) => r.op === 'machine_policy').map((r) => r.action)).toContainEqual({ op: 'link', to: 'studio', host: 'studio.local', access: 'approval-required', preview_folders: { [project]: ['/Users/k/Projects/demo'] } });
  await expect(modal).toHaveCount(0);
});

test('link_modal_names_a_renamed_project: the found folder stands behind the name, not the folder of this Mac', async ({ app, core }) => {
  const project = localProject(core);
  seedTree(core, { op: 'project_name', project, name: 'Docs site' });
  await fleet(app, TWO, { aliases: [{ name: 'studio', host: 'studio.local' }], origins: { [project]: 'github.com/acme/demo' }, probe: { 'github.com/acme/demo': ['/srv/found'] } });
  await openMachines(app);
  await app.getByRole('button', { name: 'Link a machine' }).click();
  await app.getByRole('dialog', { name: /^Link This Mac to/ }).getByRole('combobox', { name: 'Machine' }).selectOption('cand:studio');
  await expect(app.locator('.mach-check')).toContainText('/srv/found');
  await expect(app.locator('.mach-check b')).toHaveText(['Docs site']);
});

test('link_modal_sends_every_checked_folder: 0 and 2+ matches go too, so the core saves Not found and Several notes', async ({ app, core }) => {
  const project = localProject(core);
  core.shell(core.project('other'), 'beta');
  core.shell(core.project('third'), 'gamma');
  const all = (core.cli('snapshot', '--json').sessions as { project: string }[]).map((x) => x.project);
  const [other, third] = all.filter((p) => p !== project);
  const origins = { [project]: 'github.com/acme/demo', [other!]: 'github.com/acme/other', [third!]: 'github.com/acme/third' };
  const probe = { 'github.com/acme/demo': ['/srv/demo'], 'github.com/acme/third': ['/srv/a', '/srv/b'] };
  const sent = await fleet(app, TWO, { aliases: [{ name: 'studio' }], origins, probe });
  await openMachines(app);
  await app.getByRole('button', { name: 'Link a machine' }).click();
  const modal = app.getByRole('dialog', { name: /^Link This Mac to/ });
  await modal.getByRole('combobox', { name: 'Machine' }).selectOption('cand:studio');
  await expect(modal.locator('.mach-check')).toContainText('/srv/a, /srv/b');
  await modal.getByRole('button', { name: 'Link', exact: true }).click();
  await expect.poll(() => sent.filter((r) => r.op === 'machine_policy').map((r) => r.action)).toContainEqual({ op: 'link', to: 'studio', access: 'approval-required', preview_folders: { [project]: ['/srv/demo'], [other!]: [], [third!]: ['/srv/a', '/srv/b'] } });
});

test('link_modal_read_only_maps_no_folder: no auto-map hint, and the link sends no folders', async ({ app, core }) => {
  const project = localProject(core);
  const sent = await fleet(app, TWO, { aliases: [{ name: 'studio' }], origins: { [project]: 'github.com/acme/demo' }, probe: { 'github.com/acme/demo': ['/srv/demo'] } });
  await openMachines(app);
  await app.getByRole('button', { name: 'Link a machine' }).click();
  const modal = app.getByRole('dialog', { name: /^Link This Mac to/ });
  await modal.getByRole('combobox', { name: 'Machine' }).selectOption('cand:studio');
  const hint = modal.getByText('This check saves nothing.', { exact: false });
  await expect(hint).toBeVisible();
  await modal.getByRole('radio', { name: 'Read only' }).click();
  await expect(hint).toHaveCount(0);
  await modal.getByRole('button', { name: 'Link', exact: true }).click();
  await expect.poll(() => sent.filter((r) => r.op === 'machine_policy').map((r) => r.action)).toContainEqual({ op: 'link', to: 'studio', access: 'read-only' });
});

test('read_only_machine_has_no_policy_controls: Now, Links and Connection only', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await fleet(app, [{ alias: 'macbook', access: 'auto' }, { alias: 'vps', access: 'read-only' }]);
  await openMachines(app);
  await openNode(app, 'vps');
  const panel = detail(app, 'vps');
  await expect(panel.getByRole('region', { name: 'Now' })).toBeVisible();
  await expect(panel.getByRole('button', { name: /^Links/ })).toBeVisible();
  await expect(panel.getByRole('button', { name: /^Connection/ })).toBeVisible();
  for (const name of ['Capacity', 'Use for new work']) await expect(panel.getByRole('region', { name })).toHaveCount(0);
  for (const name of [/^Adjust when/, /^Advanced/]) await expect(panel.getByRole('button', { name })).toHaveCount(0);
  await expect(panel.getByRole('spinbutton')).toHaveCount(0);
  await expect(panel.getByRole('button', { name: 'New session here' })).toHaveCount(0);
});

test('projects_is_the_only_folder_editor: Machines shows a count and Open Projects; the folder of each machine is on Projects', async ({ app, core }) => {
  const project = localProject(core);
  await fleet(app, [{ alias: 'macbook', access: 'auto', projects: { [project]: '/srv/demo' } }]);
  await openMachines(app);
  await openNode(app, 'macbook');
  const panel = detail(app, 'macbook');
  await panel.getByRole('button', { name: /^Connection/ }).click();
  await expect(panel).toContainText('Projects: 1 of 1 have a folder here');
  // No folder field anywhere on Machines.
  await expect(page(app).locator('input[aria-label*="older"], select[aria-label*="older"]')).toHaveCount(0);
  await panel.getByRole('button', { name: 'Open Projects' }).click();
  await expect(app.locator('.settings > nav button[data-page="projects"]')).toHaveAttribute('aria-current', 'page');
  await app.locator('.settings').getByRole('button', { name: /^demo/ }).first().click();
  const machines = app.locator('.pj-one').getByRole('region', { name: 'Machines', exact: true });
  await expect(machines.locator('.srow .snm > span:first-child')).toHaveText(['Runs on', 'This Mac', 'macbook', 'Needs']);
  await expect(machines.locator('[data-row="projects.folder.home"] .sds')).toHaveText(project.replace(/^\/(Users|home)\/[^/]+/, '~'));
  await expect(machines.locator('[data-row="projects.folder.macbook"] .sds')).toHaveText('/srv/demo Rules and accounts for this folder are set on macbook.');
  await expect(machines.getByRole('button', { name: 'Find folders' })).toBeVisible();
});

test('no_folder_warning_names_the_reason: the amber sentence, and a disabled Runs on row', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await fleet(app, [{ alias: 'macbook', access: 'auto' }]);
  await openMachines(app);
  await goPage(app, 'projects');
  await app.locator('.settings').getByRole('button', { name: /^demo/ }).first().click();
  await expect(app.locator('[data-row="projects.folder.macbook"] .mach-warn')).toHaveText('No folder. Workers cannot start here.');
  const runsOn = app.getByRole('combobox', { name: 'Runs on' });
  await expect(runsOn.locator('option[value="macbook"]')).toHaveJSProperty('disabled', true);
  await expect(runsOn.locator('option[value="macbook"]')).toContainText('No folder on macbook');
  await expect(runsOn.locator('option').first()).toHaveText('Use default (This Mac)');
});

const fm = (id: string, o: Partial<FleetMachine> = {}): FleetMachine => ({ id, alias: id, local: false, name: id, online: true, readOnly: false, access: 'auto', updating: false, folders: {}, projects: {}, active: 0, ...o });

test('machine_order_is_shared: This Mac, online, Read only, offline, then alias; Projects uses the same order', async ({ app, core }) => {
  const list = [fm('zeta', { online: false }), fm('vps', { readOnly: true, access: 'read-only' }), fm('beta'), fm('this-mac', { local: true, alias: null, name: 'This Mac' }), fm('alpha'), fm('old', { online: false, readOnly: true, access: 'read-only' })];
  expect(machineOrder(list).map((m) => m.id)).toEqual(['this-mac', 'alpha', 'beta', 'vps', 'old', 'zeta']);
  core.shell(core.project('demo'), 'alpha');
  await fleet(app, [{ alias: 'zeta', state: 'down' }, { alias: 'vps', access: 'read-only' }, { alias: 'beta', access: 'auto' }, { alias: 'alpha', access: 'auto' }]);
  await openMachines(app);
  await goPage(app, 'projects');
  const across = app.getByRole('combobox', { name: 'across' });
  await expect(across.locator('option')).toHaveText(['All machines (5)', 'This Mac', 'alpha', 'beta', 'vps', 'zeta']);
});

test('decision_card_names_machine_and_path: On <machine> · <path> on the card when 2 or more machines are linked', async ({ app, core }) => {
  // The rule, shared: no sign with This Mac alone.
  const s = { cwd: '/w/app', project: '/w/app' };
  expect(decisionSign({ ...s }, [fm('this-mac', { local: true })])).toBeNull();
  expect(decisionSign({ ...s }, [fm('this-mac', { local: true }), fm('macbook')])).toEqual({ machine: 'This Mac', path: '/w/app' });
  expect(decisionSign({ ...s, machine: 'macbook' }, [fm('this-mac', { local: true }), fm('macbook')])).toEqual({ machine: 'macbook', path: '/w/app' });
  fakes(core);
  const p = gitRepo(core, 'repo');
  const a = core.agent(p, 'wt-a', 'go-a', true);
  await fleet(app, TWO);
  await openWindow(app);
  show(a.cwd, 'go-a', PERMISSION('touch out-a'));
  await expect(asking(app, a.id)).toBeVisible({ timeout: 8000 });
  await icon(app, 'right', 'Decisions').click();
  const card = sidebar(app, 'right').locator('.deccard');
  await expect(card.locator('.dc-on')).toHaveText(`On This Mac · ${a.cwd}`);
});

test('capacity_meter_lights_filled_cells: the List 10-cell meter marks active/scale cells .on, and .on is drawn in the ok colour', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  // 12 active of a suggested 24: 5 of 10 cells.
  await fleet(app, [{ alias: 'macbook', access: 'auto', active: 12 }]);
  await openMachines(app);
  // The map card stays calm: no cell meter, only its status line.
  await expect(page(app).locator('[data-machine-node="macbook"] .mach-cells')).toHaveCount(0);
  await expect(page(app).locator('[data-machine-node="macbook"]')).toContainText('In use · 12');
  await page(app).getByRole('group', { name: 'View' }).getByRole('button', { name: 'List', exact: true }).click();
  const cells = page(app).locator('[data-machine-item="macbook"] .mach-cells i');
  await expect(cells).toHaveCount(10);
  await expect(cells.and(app.locator('.on'))).toHaveCount(5);
  const [on, off] = await Promise.all([cells.nth(0), cells.nth(9)].map((c) => c.evaluate((el) => getComputedStyle(el).backgroundColor)));
  const ok = await app.evaluate(() => {
    const probe = document.createElement('i');
    probe.style.background = 'var(--ok)';
    document.querySelector('.machines-page')!.appendChild(probe);
    const c = getComputedStyle(probe).backgroundColor;
    probe.remove();
    return c;
  });
  expect(on).toBe(ok);
  expect(off).not.toBe(ok);
});

test('chat_header_pill_renders_in_session_header: a session on macbook shows the pill in .shead; a This Mac session shows none', async ({ app, core }) => {
  const project = core.project('demo');
  const here = core.shell(project, 'here');
  const there = core.shell(project, 'there');
  await fleet(app, TWO, { remote: ['there'] });
  await openWindow(app);
  await app.locator(`.tab[data-tab="${there.id}"]`).click();
  const pill = app.locator('.centre .shead [data-machine-pill="macbook"]');
  await expect(pill).toBeVisible();
  await expect(pill).toHaveAttribute('aria-label', 'Runs on macbook');
  await expect(pill.locator('.mach-dot')).toHaveCount(1);
  await expect(app.locator('.centre .shead [data-machine-pill]')).toHaveCount(1);
  await app.locator(`.tab[data-tab="${here.id}"]`).click();
  await expect(app.locator('.centre .shead')).toContainText('here');
  await expect(app.locator('.centre .shead [data-machine-pill]')).toHaveCount(0);
});

test('one_machine_install_has_no_pill_and_no_folder_count: with This Mac alone, no header pill and no Folders column', async ({ app, core }) => {
  const project = core.project('demo');
  const there = core.shell(project, 'there');
  await fleet(app, [], { remote: ['there'] });
  await openWindow(app);
  await app.locator(`.tab[data-tab="${there.id}"]`).click();
  await expect(app.locator('.centre .shead')).toContainText('there');
  await expect(app.locator('[data-machine-pill]')).toHaveCount(0);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'projects');
  await expect(app.locator('.pj-row')).toHaveCount(1);
  await expect(app.locator('[data-folders-count]')).toHaveCount(0);
});

test('all_projects_shows_folders_n_of_m: a muted Folders N of M per project, amber only when a folder blocks a machine', async ({ app, core }) => {
  const project = localProject(core);
  core.shell(core.project('other'), 'beta');
  const other = (core.cli('snapshot', '--json').sessions as { project: string }[]).find((x) => x.project !== project)!.project;
  await fleet(app, [
    { alias: 'macbook', access: 'auto', projects: { [project]: '/srv/demo' } },
    { alias: 'studio', access: 'auto', folders: { [other]: { state: 'several' } } },
    { alias: 'vps', access: 'read-only' },
  ]);
  await openMachines(app);
  await goPage(app, 'projects');
  // This Mac + macbook have a folder for demo, of the 3 machines that can hold one (a Read only link holds none).
  const demo = app.locator(`[data-folders-count="${project}"]`);
  await expect(demo).toHaveText('Folders 2 of 3');
  await expect(demo).not.toHaveClass(/\bwarn\b/);
  // studio found several folders for other and waits for the owner: that blocks it, so the count turns amber.
  const blocked = app.locator(`[data-folders-count="${other}"]`);
  await expect(blocked).toHaveText('Folders 1 of 3');
  await expect(blocked).toHaveClass(/\bwarn\b/);
});

test('chat_header_pill_only_off_this_mac: the pill names a linked machine; a This Mac session has none', async () => {
  const two = [fm('this-mac', { local: true }), fm('macbook')];
  expect(chatPill({ machine: 'macbook' }, two)).toBe('macbook');
  expect(chatPill({}, two)).toBeNull();
  expect(chatPill({ machine: 'macbook' }, [fm('this-mac', { local: true })])).toBeNull();
});

test('start_picker_lists_read_only_disabled_with_reason: shared rows, Home marker, the Read only reason', async ({ app, core }) => {
  const rows = startTargets(machineOrder([fm('studio', { online: false, access: 'approval-required' }), fm('vps', { readOnly: true, access: 'read-only' }), fm('macbook')]), (k, a) => `${k}${a ? JSON.stringify(a) : ''}`);
  expect(rows.map((r) => [r.value, r.disabled])).toEqual([['', false], ['macbook', false], ['vps', true], ['studio', true]]);
  core.shell(core.project('local'), 'alpha');
  const local = (core.cli('snapshot', '--json').sessions as { project: string }[])[0]!.project;
  await fleet(app, [{ alias: 'studio', state: 'down' }, { alias: 'vps', access: 'read-only' }, { alias: 'macbook', access: 'auto' }]);
  await openWindow(app);
  await app.evaluate((project) => window.dispatchEvent(new CustomEvent('nunchiro:session.new', { detail: { project } })), local);
  const runOn = app.getByRole('dialog', { name: 'New tab', exact: true }).getByRole('combobox', { name: 'Run on', exact: true });
  await expect(runOn.locator('option')).toHaveText(['★ This Mac (Home)', 'macbook · Auto', 'vps · Read only link. Change it in Settings > Machines.', 'studio · Manual (not connected)']);
  await expect(runOn.locator('option[value="vps"]')).toHaveJSProperty('disabled', true);
  await expect(runOn.locator('option[value="macbook"]')).toHaveJSProperty('disabled', false);
});

test('machine_detail_header_actions: header shows New session here, Test, and overflow menu without opening Connection', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [{ alias: 'macbook', access: 'auto', active: 3 }]);
  await openMachines(app);
  await openNode(app, 'macbook');
  const panel = detail(app, 'macbook');
  const header = panel.locator('.mach-dh');
  await expect(panel.getByRole('button', { name: /^Connection/ })).toHaveAttribute('aria-expanded', 'false');
  await expect(header.getByRole('button', { name: 'New session here', exact: true })).toBeVisible();
  await expect(header.getByRole('button', { name: 'Test', exact: true })).toBeVisible();
  const more = header.getByRole('button', { name: 'More', exact: true });
  await expect(more).toBeVisible();
  await expect(more).toHaveAttribute('aria-expanded', 'false');

  // Overflow menu houses secondary connection actions and Remove, all native buttons.
  await more.click();
  await expect(more).toHaveAttribute('aria-expanded', 'true');
  for (const name of ['Reconnect', 'Diagnostics', 'Open terminal', 'Edit address', 'Remove']) {
    await expect(panel.getByRole('button', { name, exact: true })).toBeVisible();
  }
  await app.keyboard.press('Escape');
  await expect(more).toHaveAttribute('aria-expanded', 'false');
  await expect(more).toBeFocused();
  await expect(panel).toBeVisible();

  // Menu action closes the menu and restores focus to More.
  await more.click();
  await panel.getByRole('button', { name: 'Reconnect', exact: true }).click();
  await expect(more).toHaveAttribute('aria-expanded', 'false');
  await expect(more).toBeFocused();

  // No horizontal overflow at desktop or narrow widths.
  for (const width of [1440, 728]) {
    await app.setViewportSize({ width, height: 900 });
    const overflow = await panel.evaluate((el) => el.scrollWidth - el.clientWidth);
    expect(overflow, `header overflow at ${width}px`).toBeLessThanOrEqual(1);
  }

  // This Mac shows New session here, but no Test or overflow menu.
  await app.setViewportSize({ width: 1440, height: 900 });
  await openNode(app, 'this-mac');
  const localHeader = detail(app, 'this-mac').locator('.mach-dh');
  await expect(localHeader.getByRole('button', { name: 'New session here', exact: true })).toBeVisible();
  await expect(localHeader.getByRole('button', { name: 'Test', exact: true })).toHaveCount(0);
  await expect(localHeader.getByRole('button', { name: 'More', exact: true })).toHaveCount(0);
});

test('role_note_input_and_list_meter_gap_and_light_empty_cells: role note fits placeholder, list meter has gap, empty decorative cells separate from hovered light card', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.emulateMedia({ colorScheme: 'light' });
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [{ alias: 'macbook', access: 'auto', active: 3 }, { alias: 'studio', access: 'approval-required', active: 1, max: 4 }]);
  await openMachines(app);

  // 1. Empty decorative (aria-hidden) meter cells stay visually distinct from the hovered light List row (RGB delta >= 20).
  //    The map card has no cell meter any more, so the List row is where the cells live.
  await page(app).locator('[data-machine-node="macbook"]').click();
  await page(app).getByRole('group', { name: 'View' }).getByRole('button', { name: 'List', exact: true }).click();
  const node = page(app).locator('[data-machine-item="macbook"]');
  await node.hover();
  const contrast = await node.evaluate((el) => {
    const parse = (c: string) => {
      const m = c.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?\)/);
      return m ? [Number(m[1]), Number(m[2]), Number(m[3]), m[4] === undefined ? 1 : Number(m[4])] : [255, 255, 255, 1];
    };
    const over = (fg: number[], bg: number[]) => [
      fg[0] * fg[3] + bg[0] * (1 - fg[3]),
      fg[1] * fg[3] + bg[1] * (1 - fg[3]),
      fg[2] * fg[3] + bg[2] * (1 - fg[3]),
      1,
    ];
    // The row's own fill is see-through: lay each ancestor's fill over the first opaque one below it.
    const fills: number[][] = [];
    for (let cur: Element | null = el; cur; cur = cur.parentElement) {
      const f = parse(getComputedStyle(cur).backgroundColor);
      if (getComputedStyle(cur).backgroundColor === 'rgba(0, 0, 0, 0)') continue;
      fills.push(f);
      if (f[3] === 1) break;
    }
    const cardEffective = fills.reduceRight((bg, fg) => over(fg, bg), [255, 255, 255, 1]);
    const cell = el.querySelector('.mach-cells i:not(.on)')!;
    const cellRaw = getComputedStyle(cell).backgroundColor;
    const cellEffective = over(parse(cellRaw), cardEffective);
    return {
      cardBg: getComputedStyle(el).backgroundColor,
      cellBg: cellRaw,
      delta: Math.hypot(cellEffective[0] - cardEffective[0], cellEffective[1] - cardEffective[1], cellEffective[2] - cardEffective[2]),
    };
  });
  expect(contrast.cellBg).not.toBe(contrast.cardBg);
  expect(contrast.delta, `light empty cell delta too low: ${JSON.stringify(contrast)}`).toBeGreaterThanOrEqual(20);

  // 2. Role note input fits its full placeholder without clipping.
  const roleInput = detail(app, 'macbook').getByRole('textbox', { name: 'Role note' });
  const roleBox = (await roleInput.boundingBox())!;
  expect(roleBox.width).toBeGreaterThanOrEqual(280);

  // 3. List view has >= 6px gap between .mach-cells and .mach-num.
  const row = page(app).locator('[data-machine-item="macbook"]');
  const cellsBox = (await row.locator('.mach-cells').boundingBox())!;
  const numBox = (await row.locator('.mach-num').boundingBox())!;
  expect(numBox.x - (cellsBox.x + cellsBox.width)).toBeGreaterThanOrEqual(6);
});

test('bidirectional map and read-only incoming detail', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await fleet(app, TWO, { reverse: true });
  await openMachines(app);
  await expect(page(app).locator('[data-edge="macbook"] .mach-edge-arrow')).toHaveCount(2);
  await openNode(app, 'macbook');
  const peer = detail(app, 'macbook');
  await peer.getByText('1 set here · 1 set on the other machine').click();
  await expect(peer.locator('.mach-links li')).toHaveCount(2);
  await expect(peer.locator('.mach-links li').last()).toContainText('MacBook → This Mac · Read only · set on MacBook');
  await expect(peer.locator('.mach-links button')).toContainText('This Mac → MacBook');
  expect(await app.locator('body').innerText()).not.toMatch(/[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}/i);
  await expect(peer.locator('.mach-links button')).toHaveCount(1);
});

test('incoming arrow uses its own access', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await fleet(app, TWO, { reverse: true });
  await openMachines(app);
  await expect(app.locator('.settings .ssum')).toContainText('Links 1');
  const arrows = page(app).locator('[data-edge="macbook"] .mach-edge-arrow');
  await expect(arrows).toHaveCount(2);
  const fills = await arrows.evaluateAll(nodes => nodes.map(n => getComputedStyle(n).fill));
  expect(fills[1]).not.toBe(fills[0]);
});
