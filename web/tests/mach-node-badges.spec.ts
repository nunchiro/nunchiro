// The map card's name reads whole; its badges sit below it.
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';

const NAME = 'harbour-macbook-pro';

const health = (name: string, level: string) => ({
  v: 1,
  at_ms: Date.now(),
  machine: { id: name, name, form: 'laptop', os: 'macos', os_version: '15', arch: 'arm64', nunchiro: '0.1.101', protocol: 2 },
  hw: { cores: 10, ram_gb: 32 },
  capacity: { limit: 256, limit_reason: 'pty', owner_max: null, suggested: 24, active: 1, starting: 0, held: 0 },
  heavy: { slots: 2, source: 'auto', running: 0, waiting: 0 },
  health: {
    memory: { level: 'normal', free_pct: 40 },
    cpu: { load1: 1 },
    disk: [{ role: 'state', free_gb: level === 'normal' ? 212 : 3, total_gb: 500, level }],
    power: { source: 'ac' },
    signals: {},
  },
  provides: ['os:macos'],
  accepts: { new_workers: true, reasons: [] },
});

async function fleet(app: Page) {
  const peer = {
    machine: 'macbook',
    status: 'x',
    error: null,
    channel: { state: 'up', since_ms: 0, local_protocol: 2, latency_ms: 25 },
    access: 'approval-required',
    projects: {},
    active_workers: 0,
    health: health('macbook', 'normal'),
    policy: { placement: 'normal', pacing: 'automatic', max_workers: null, role_note: null },
    folders: {},
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const ok = (id: number, body: unknown) => ws.send(JSON.stringify({ id, response: { Ok: body } }));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: { op: string; label?: string } };
      const r = msg.request;
      if (r?.op === 'machine_status' && !r.label) {
        return ok(msg.id, {
          type: 'machines',
          machines: [peer],
          local: { label: 'This Mac', local_name: NAME, active_workers: 1, max_workers: null },
          health: health(NAME, 'low'),
          fleet: { runs_on: 'this' },
          totals: { writable_machines: 2, read_only_machines: 0, active_workers: 1, capacity: 24 },
        });
      }
      if (r?.op === 'machine_status') return ok(msg.id, { type: 'machines', machines: [peer] });
      if (r?.op === 'machine_details') {
        return ok(msg.id, {
          type: 'machine_details',
          machines: [{ machine: 'macbook', host: 'macbook', user: null, port: null, keys: [], fingerprint: null, channel: peer.channel, access: peer.access, projects: {} }],
          local: { label: 'This Mac', local_name: NAME, active_workers: 1 },
        });
      }
      if (r?.op === 'links') return ok(msg.id, { type: 'links', machine_id: 'this', links: [{ from: 'this', to: 'macbook', alias: 'macbook', access: peer.access, transport: 'ssh', state: 'standby', editable: true }] });
      if (r?.op === 'machine_aliases') return ok(msg.id, { type: 'machine_aliases', aliases: [] });
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
}

test('map card: This Mac and Disk low sit on their own row, so the name reads whole', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app);
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'machines');
  const node = app.locator('.machines-page [data-machine-node="this-mac"]');
  const name = node.locator('.mach-node-name');
  await expect(name).toHaveText(NAME);
  const badge = node.locator('[data-local-badge]');
  const low = node.locator('.mach-chip.warn');
  await expect(badge).toHaveText('This Mac');
  await expect(low).toHaveText('Disk low');
  expect(await name.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  const n = (await name.boundingBox())!;
  for (const chip of [badge, low]) {
    const c = (await chip.boundingBox())!;
    expect(c.y, 'a badge sits below the name').toBeGreaterThanOrEqual(n.y + n.height - 1);
  }
  const card = (await node.boundingBox())!;
  for (const chip of [badge, low]) {
    const c = (await chip.boundingBox())!;
    expect(c.x + c.width, 'a badge stays inside the card').toBeLessThanOrEqual(card.x + card.width);
  }
});
