// Core-backed machine display name rename across This Mac and linked peers:
// Map/List/Detail rendering, canonical alias preservation, overflow menu Rename,
// whitespace trim, Escape cancel, empty reset, inline server refusal, and live core persistence.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';

type Spec = { alias: string; state?: string; access?: string; active?: number; cores?: number; max?: number };
type Sent = { op: string; [k: string]: unknown };

const health = (name: string, cores = 10, active = 0) => ({
  v: 1,
  at_ms: Date.now(),
  machine: { id: name, name, form: 'laptop', os: 'macos', os_version: '15', arch: 'arm64', nunchiro: '0.1.101', protocol: 2 },
  hw: { cores, ram_gb: 32 },
  capacity: { limit: 256, limit_reason: 'pty', owner_max: null, suggested: 24, active, starting: 0, held: 0 },
  heavy: { slots: 2, source: 'auto', running: 0, waiting: 0 },
  health: { memory: { level: 'normal', free_pct: 40 }, cpu: { load1: 1 }, disk: [{ role: 'state', free_gb: 212, total_gb: 500, level: 'normal' }], power: { source: 'ac' }, signals: {} },
  provides: ['os:macos'],
  accepts: { new_workers: true, reasons: [] },
});

async function statefulFleet(app: Page, specs: Spec[], onSetRefuse?: () => string | null) {
  const sent: Sent[] = [];
  const names: Record<string, string | null> = {};

  const statusRows = () =>
    specs.map((m) => ({
      machine: m.alias,
      display_name: names[m.alias] ?? undefined,
      status: 'reachable',
      error: null,
      channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2, latency_ms: 30 },
      access: m.access ?? 'auto',
      projects: {},
      active_workers: m.active ?? 0,
      health: health(m.alias, m.cores ?? 10, m.active ?? 0),
      policy: {
        ...(names[m.alias] ? { display_name: names[m.alias] } : {}),
        placement: 'normal',
        pacing: 'automatic',
        max_workers: m.max ?? null,
      },
      folders: {},
    }));

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const ok = (id: number, body: unknown) => ws.send(JSON.stringify({ id, response: { Ok: body } }));
    const err = (id: number, message: string) => ws.send(JSON.stringify({ id, response: { Err: message } }));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: Sent };
      const r = msg.request;
      if (r && ['machine_policy', 'machine_status', 'machine_details', 'links'].includes(r.op)) sent.push(r);
      if (r?.op === 'machine_status' && !r.label) {
        return ok(msg.id, {
          type: 'machines',
          machines: statusRows(),
          local: {
            label: 'This Mac',
            ...(names['this-mac'] ? { display_name: names['this-mac'] } : {}),
            active_workers: 1,
            max_workers: null,
          },
          health: health('This Mac', 10, 1),
          fleet: { runs_on: 'this' },
          totals: { writable_machines: 1 + specs.length, read_only_machines: 0, active_workers: 1, capacity: 24 },
        });
      }
      if (r?.op === 'machine_status') {
        return ok(msg.id, { type: 'machines', machines: statusRows().filter((m) => m.machine === r.label) });
      }
      if (r?.op === 'machine_details') {
        return ok(msg.id, {
          type: 'machine_details',
          machines: specs.map((m) => ({
            machine: m.alias,
            ...(names[m.alias] ? { display_name: names[m.alias] } : {}),
            host: m.alias,
            user: null,
            port: null,
            keys: [],
            fingerprint: null,
            channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2 },
            access: m.access ?? 'auto',
            projects: {},
          })),
          local: {
            label: 'This Mac',
            ...(names['this-mac'] ? { display_name: names['this-mac'] } : {}),
            active_workers: 1,
          },
        });
      }
      if (r?.op === 'links') {
        return ok(msg.id, {
          type: 'links',
          machine_id: 'this',
          links: specs.map((m) => ({
            from: 'this',
            to: m.alias,
            alias: m.alias,
            access: m.access ?? 'auto',
            transport: 'ssh',
            state: 'standby',
            editable: true,
          })),
        });
      }
      if (r?.op === 'machine_policy') {
        const action = r.action as { op?: string; target?: { kind?: string; alias?: string }; display_name?: string | null };
        if (action?.op === 'set' && 'display_name' in action) {
          const refused = onSetRefuse?.();
          if (refused) return err(msg.id, refused);
          const key = action.target?.kind === 'this_mac' ? 'this-mac' : action.target?.alias;
          if (key) {
            const trimmed = typeof action.display_name === 'string' ? action.display_name.trim() : '';
            names[key] = trimmed || null;
          }
        }
        return ok(msg.id, { type: 'ack' });
      }
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });

  return { sent, names };
}

const openMachines = async (app: Page) => {
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'machines');
  await expect(app.locator('.machines-page')).toBeVisible();
};

const page = (app: Page) => app.locator('.machines-page');
const reopenMachines = async (app: Page) => {
  await app.getByRole('button', { name: 'Close Settings', exact: true }).click();
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'machines');
  await expect(app.locator('.machines-page')).toBeVisible();
};
const detail = (app: Page, id: string) => app.locator(`[data-machine-detail="${id}"]`);
const openNode = (app: Page, id: string) => page(app).locator(`[data-machine-node="${id}"], [data-machine-item="${id}"]`).first().click();

test('peer_and_this_mac_rename_updates_map_list_detail_escapes_resets_and_shows_refusal', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  let nextRefusal: string | null = null;
  const state = await statefulFleet(
    app,
    [
      { alias: 'macbook', access: 'auto', active: 2 },
      { alias: 'studio', access: 'read-only' },
    ],
    () => nextRefusal,
  );
  await openMachines(app);

  // 1. Open peer via canonical alias, trigger Rename from overflow menu, trim whitespace and save via Enter.
  await openNode(app, 'macbook');
  const peerDetail = detail(app, 'macbook');
  await expect(peerDetail).toBeVisible();
  await peerDetail.locator('.mach-dh').getByRole('button', { name: 'More', exact: true }).click();
  await peerDetail.getByRole('button', { name: 'Rename', exact: true }).click();
  const peerInput = peerDetail.getByRole('textbox', { name: 'Display name', exact: true });
  await expect(peerInput).toBeFocused();
  await peerInput.fill('  Build Book  ');
  await peerInput.press('Enter');

  await expect.poll(() =>
    state.sent.filter((r) => r.op === 'machine_policy').map((r) => r.action),
  ).toContainEqual({ op: 'set', target: { kind: 'alias', alias: 'macbook' }, display_name: 'Build Book' });

  await expect(peerDetail.locator('.mach-dh h3')).toHaveText('Build Book');
  await expect(peerDetail.locator('.mach-dh')).toContainText('macbook');
  await expect(page(app).locator('[data-machine-node="macbook"] .mach-node-name')).toHaveText('Build Book');
  await expect(page(app).locator('[data-machine-node="macbook"] .mach-node-sub')).toHaveText('macOS 15');

  // List view shows renamed machine while keeping canonical data-machine-item id and alias.
  await page(app).getByRole('group', { name: 'View' }).getByRole('button', { name: 'List', exact: true }).click();
  await expect(page(app).locator('[data-machine-item="macbook"]')).toContainText('Build Book');
  await expect(page(app).locator('[data-machine-item="macbook"]')).toContainText('macbook');

  // 2. Escape cancels active draft without sending a request or closing the detail panel.
  const sentBeforeEsc = state.sent.length;
  await peerInput.fill('Aborted Name');
  await peerInput.press('Escape');
  await expect(peerDetail).toBeVisible();
  await expect(peerInput).toHaveValue('Build Book');
  expect(state.sent.length).toBe(sentBeforeEsc);

  // 3. Clearing to empty resets display name back to canonical alias.
  await peerInput.fill('   ');
  await peerDetail.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() =>
    state.sent.filter((r) => r.op === 'machine_policy').map((r) => r.action),
  ).toContainEqual({ op: 'set', target: { kind: 'alias', alias: 'macbook' }, display_name: null });
  await expect(peerDetail.locator('.mach-dh h3')).toHaveText('macbook');
  await expect(page(app).locator('[data-machine-item="macbook"] b')).toHaveText('macbook');

  // 4. Read-only peer can also be renamed locally without breaking read-only state.
  await openNode(app, 'studio');
  const roDetail = detail(app, 'studio');
  await roDetail.getByRole('textbox', { name: 'Display name', exact: true }).fill('Watcher');
  await roDetail.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(roDetail.locator('.mach-dh h3')).toHaveText('Watcher');
  await expect(page(app).locator('[data-machine-item="studio"]')).toContainText('studio');

  // 5. This Mac rename keeps header action lock (no Test / More), updates Map/List/Detail, shows inline error on refusal, and resets.
  await page(app).getByRole('group', { name: 'View' }).getByRole('button', { name: 'Map', exact: true }).click();
  await openNode(app, 'this-mac');
  const localDetail = detail(app, 'this-mac');
  await expect(localDetail.locator('.mach-dh').getByRole('button', { name: 'Test', exact: true })).toHaveCount(0);
  await expect(localDetail.locator('.mach-dh').getByRole('button', { name: 'More', exact: true })).toHaveCount(0);

  const localInput = localDetail.getByRole('textbox', { name: 'Display name', exact: true });
  await localInput.fill('  Home Mini  ');
  await localDetail.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() =>
    state.sent.filter((r) => r.op === 'machine_policy').map((r) => r.action),
  ).toContainEqual({ op: 'set', target: { kind: 'this_mac' }, display_name: 'Home Mini' });
  await expect(localDetail.locator('.mach-dh h3')).toHaveText('Home Mini');
  await expect(page(app).locator('[data-machine-node="this-mac"] .mach-node-name')).toHaveText('Home Mini');
  await expect(page(app).locator('[data-machine-node="this-mac"] .mach-node-sub')).toHaveText('macOS 15');

  // Server refusal shows inline validation alert without clobbering saved name.
  nextRefusal = 'display name cannot contain control or hidden characters';
  await localInput.fill('BadName');
  await localInput.press('Enter');
  await expect(localDetail.getByRole('alert')).toContainText('display name cannot contain control or hidden characters');
  await expect(localDetail.locator('.mach-dh h3')).toHaveText('Home Mini');
  nextRefusal = null;
  await localInput.press('Escape');

  // Reset back to default via Reset to default button.
  await localDetail.getByRole('button', { name: 'Reset to default', exact: true }).click();
  await expect(localDetail.locator('.mach-dh h3')).toHaveText('This Mac');
  // Also verify List view shows This Mac reset back.
  await page(app).getByRole('group', { name: 'View' }).getByRole('button', { name: 'List', exact: true }).click();
  await expect(page(app).locator('[data-machine-item="this-mac"] b')).toHaveText('This Mac');
});

test('live_core_persists_this_mac_rename_across_reload_and_refuses_corrupt_store', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openMachines(app);

  // Live core (1-Mac): open solo card, rename This Mac, verify persisted in machine-meta.v2.json across reload.
  await page(app).locator('[data-machine-card="this-mac"]').click();
  const localDetail = detail(app, 'this-mac');
  const input = localDetail.getByRole('textbox', { name: 'Display name', exact: true });
  await input.fill('  Living Room Mac  ');
  await input.press('Enter');

  await expect(localDetail.locator('.mach-dh h3')).toHaveText('Living Room Mac');
  const v2Path = path.join(core.home, 'machine-meta.v2.json');
  await expect.poll(() => {
    if (!fs.existsSync(v2Path)) return null;
    const v2 = JSON.parse(fs.readFileSync(v2Path, 'utf8')) as { this_machine?: { display_name?: string } };
    return v2.this_machine?.display_name ?? null;
  }).toBe('Living Room Mac');

  // Reload the window and reopen Machines: persisted display name loads from live core.
  await reopenMachines(app);
  await page(app).locator('[data-machine-card="this-mac"]').click();
  const detailAfterReload = detail(app, 'this-mac');
  await expect(detailAfterReload.locator('.mach-dh h3')).toHaveText('Living Room Mac');
  await expect(detailAfterReload.getByRole('textbox', { name: 'Display name', exact: true })).toHaveValue('Living Room Mac');

  // Live core fail-closed refusal: corrupt store returns error inline without crashing.
  const savedV2 = fs.readFileSync(v2Path);
  fs.writeFileSync(v2Path, '{not json');
  const inputAfterReload = detailAfterReload.getByRole('textbox', { name: 'Display name', exact: true });
  await inputAfterReload.fill('Should Refuse');
  await inputAfterReload.press('Enter');
  await expect(detailAfterReload.getByRole('alert')).toContainText('invalid machine metadata');
  fs.writeFileSync(v2Path, savedV2);
});
