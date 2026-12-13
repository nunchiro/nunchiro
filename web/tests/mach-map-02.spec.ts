// Machines Map: the link line and its capsule show the connection's health only; the card shows the
// machine's work only. A connected peer with no work keeps a green line.
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';

type Spec = {
  alias: string;
  host?: string;
  state?: string;
  latency?: number;
  transport?: string;
  active?: number;
  error?: string;
  updating?: boolean;
};

const health = (name: string) => ({
  v: 1,
  at_ms: Date.now(),
  machine: { id: name, name, form: 'laptop', os: 'macos', os_version: '15', arch: 'arm64', nunchiro: '0.1.101', protocol: 2 },
  hw: { cores: 10, ram_gb: 32 },
  capacity: { limit: 256, limit_reason: 'pty', owner_max: null, suggested: 24, active: 0, starting: 0, held: 0 },
  heavy: { slots: 2, source: 'auto', running: 0, waiting: 0 },
  health: {
    memory: { level: 'normal', free_pct: 40 },
    cpu: { load1: 1 },
    disk: [{ role: 'state', free_gb: 212, total_gb: 500, level: 'normal' }],
    power: { source: 'ac' },
    signals: {},
  },
  provides: ['os:macos'],
  accepts: { new_workers: true, reasons: [] },
});

async function fleet(app: Page, specs: Spec[]) {
  const status = () =>
    specs.map((m) => ({
      machine: m.alias,
      status: 'x',
      error: m.error ?? null,
      channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2, latency_ms: m.latency },
      access: 'auto',
      projects: {},
      active_workers: m.active ?? 0,
      updating_access: !!m.updating,
      health: (m.state ?? 'up') === 'up' ? health(m.alias) : undefined,
      policy: { placement: 'normal', pacing: 'automatic', max_workers: null, role_note: null },
      folders: {},
    }));
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const ok = (id: number, body: unknown) => ws.send(JSON.stringify({ id, response: { Ok: body } }));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as { id: number; request?: { op: string; label?: string; machine?: string; request?: { op: string } } };
      const r = msg.request;
      if (r?.op === 'machine_status' && !r.label) {
        return ok(msg.id, {
          type: 'machines',
          machines: status(),
          local: { label: 'This Mac', active_workers: 2, max_workers: null },
          health: health('This Mac'),
          fleet: { runs_on: 'this' },
          totals: { writable_machines: 1 + specs.length, read_only_machines: 0, active_workers: 2, capacity: 24 },
        });
      }
      if (r?.op === 'machine_status') return ok(msg.id, { type: 'machines', machines: status().filter((m) => m.machine === r.label) });
      if (r?.op === 'machine_details') {
        return ok(msg.id, {
          type: 'machine_details',
          machines: specs.map((m) => ({ machine: m.alias, host: m.host ?? m.alias, user: null, port: null, keys: [], fingerprint: null, channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2 }, access: 'auto', projects: {} })),
          local: { label: 'This Mac', active_workers: 2 },
        });
      }
      if (r?.op === 'links') {
        return ok(msg.id, {
          type: 'links',
          machine_id: 'this',
          links: specs.map((m) => ({ from: 'this', to: m.alias, alias: m.alias, access: 'auto', transport: m.transport ?? 'ssh', state: 'standby', editable: true })),
        });
      }
      if (r?.op === 'machine_aliases') return ok(msg.id, { type: 'machine_aliases', aliases: [] });
      if (r?.op === 'remote' && r.request?.op === 'health') return ok(msg.id, { type: 'health', health: health(String(r.machine)) });
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
}

async function openMap(app: Page, specs: Spec[]) {
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, specs);
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'machines');
  const map = app.locator('.machines-page .mach-map');
  await expect(map).toBeVisible();
  return map;
}

const tokenColor = (app: Page, token: string) =>
  app.evaluate((name) => {
    const probe = document.createElement('span');
    probe.style.color = `var(${name})`;
    document.querySelector('.machines-page')!.appendChild(probe);
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  }, token);

const edgeOf = (map: Locator, id: string) => map.locator(`[data-edge="${id}"]`);
const capsuleOf = (map: Locator, id: string) => edgeOf(map, id).locator('.mach-edge-transport');
const pathOf = (map: Locator, id: string) => edgeOf(map, id).locator('path.mach-edge-path');
const style = (el: Locator, prop: 'stroke' | 'strokeDasharray' | 'color') => el.evaluate((n, p) => getComputedStyle(n)[p], prop);

test('a connected standby peer keeps a green line with latency while its card says Standby', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const map = await openMap(app, [
    { alias: 'studio', transport: 'tailscale', latency: 14, active: 0 },
    { alias: 'worker', transport: 'ssh', active: 3 },
    { alias: 'tailnet', host: '100.88.12.34', latency: 9 },
  ]);
  const ok = await tokenColor(app, '--ok');

  await expect(edgeOf(map, 'studio')).toHaveClass(/\bconnected\b/);
  expect(await style(pathOf(map, 'studio'), 'stroke')).toBe(ok);
  expect(await style(pathOf(map, 'studio'), 'strokeDasharray')).toBe('none');
  await expect(capsuleOf(map, 'studio')).toHaveText('Tailscale · 14ms');
  expect(await style(capsuleOf(map, 'studio').locator('.mach-edge-lat'), 'color')).toBe(await style(capsuleOf(map, 'studio'), 'color'));
  await expect(map.locator('[data-machine-node="studio"] .mach-node-meta')).toHaveText('Standby');

  // A 100.64.0.0/10 address is Tailscale's, whatever the link says.
  await expect(capsuleOf(map, 'tailnet')).toHaveText('Tailscale · 9ms');

  // Work changes the card, never the line. A peer with no reported latency shows its transport alone.
  expect(await style(pathOf(map, 'worker'), 'stroke')).toBe(ok);
  await expect(capsuleOf(map, 'worker')).toHaveText('SSH');
  await expect(map.locator('[data-machine-node="worker"] .mach-node-meta')).toHaveText('In use · 3');
});

test('latency takes the warn colour from 250ms up', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const map = await openMap(app, [
    { alias: 'near', latency: 249 },
    { alias: 'edge', latency: 250 },
    { alias: 'far', latency: 420 },
  ]);
  const warn = await tokenColor(app, '--warn');

  await expect(capsuleOf(map, 'far')).toHaveText('SSH · 420ms');
  for (const id of ['edge', 'far']) expect(await style(capsuleOf(map, id).locator('.mach-edge-lat'), 'color'), id).toBe(warn);
  expect(await style(capsuleOf(map, 'near').locator('.mach-edge-lat'), 'color')).not.toBe(warn);
  // A slow link is still a connected one: the line stays green.
  expect(await style(pathOf(map, 'far'), 'stroke')).toBe(await tokenColor(app, '--ok'));
});

test('reconnecting, connecting and updating peers draw an amber dashed line', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const map = await openMap(app, [
    { alias: 'again', state: 'reconnecting', latency: 14 },
    { alias: 'first', state: 'connecting' },
    { alias: 'change', updating: true, latency: 14 },
  ]);
  const warn = await tokenColor(app, '--warn');

  for (const [id, word] of [['again', 'Reconnecting…'], ['first', 'Reconnecting…'], ['change', 'Updating…']] as const) {
    await expect(edgeOf(map, id), id).toHaveClass(/\breconnecting\b/);
    expect(await style(pathOf(map, id), 'stroke'), id).toBe(warn);
    expect(await style(pathOf(map, id), 'strokeDasharray'), id).not.toBe('none');
    await expect(capsuleOf(map, id), id).toHaveText(word);
    // The capsule sits above the access pill and never on it.
    const cap = (await capsuleOf(map, id).boundingBox())!;
    const pill = (await edgeOf(map, id).locator('.mach-achip').boundingBox())!;
    expect(cap.y + cap.height, id).toBeLessThanOrEqual(pill.y);
  }
});

test('an offline peer draws a dashed line, shows no raw address and keeps its access pill', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const map = await openMap(app, [
    { alias: 'quiet', state: 'down', host: '192.168.1.42', latency: 14 },
    { alias: 'broken', state: 'down', host: '10.0.0.7', error: 'connect to 10.0.0.7 port 22: refused' },
  ]);

  for (const [id, token] of [['quiet', '--muted'], ['broken', '--bad']] as const) {
    await expect(edgeOf(map, id), id).toHaveClass(/\boffline\b/);
    expect(await style(pathOf(map, id), 'stroke'), id).toBe(await tokenColor(app, token));
    expect(await style(pathOf(map, id), 'strokeDasharray'), id).not.toBe('none');
    await expect(capsuleOf(map, id), id).toHaveText('Offline');
    await expect(map.locator(`[data-machine-node="${id}"] .mach-node-meta`), id).toHaveText('Offline');
  }
  await expect(map).not.toContainText(/192\.168|10\.0\.0/);

  await edgeOf(map, 'quiet').locator('.mach-achip').click();
  await expect(app.getByRole('dialog', { name: 'Link This Mac to quiet' })).toBeVisible();
});

test('Mac Pro draws the desktop icon and MacBook Pro the laptop icon', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const map = await openMap(app, [{ alias: 'mac-pro' }, { alias: 'macbook-pro' }, { alias: 'studio' }]);
  const icon = (id: string) => map.locator(`[data-machine-node="${id}"] .mach-node-ico path`).first().getAttribute('d');

  expect(await icon('mac-pro')).toBe(await icon('studio'));
  expect(await icon('macbook-pro')).not.toBe(await icon('studio'));
});

test('the legend names the connection states and the link arrow', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const map = await openMap(app, [{ alias: 'studio' }]);

  await expect(map.locator('.mach-legend [role="listitem"]')).toHaveText(['Connected', 'Reconnecting', 'Offline', 'Link']);
  const stroke = (name: string) => style(map.locator(`.mach-leg-sw-${name}`), 'stroke');
  expect(await stroke('connected')).toBe(await tokenColor(app, '--ok'));
  expect(await stroke('reconnecting')).toBe(await tokenColor(app, '--warn'));
  expect(await stroke('offline')).toBe(await tokenColor(app, '--muted'));
});
