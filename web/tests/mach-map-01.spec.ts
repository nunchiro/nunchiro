// SP2g-EXPRESS MACH-MAP-01: Interactive Machines Map (dot-grid canvas, zoom/pan -/+/Fit,
// bottom-left status legend, curved SVG bezier links with transport/access chips, node link-out
// subtitle and + quick-link button, and shared Find a machine search across Map and List).
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';

type Spec = {
  alias: string;
  host?: string;
  state?: string;
  access?: string;
  transport?: string;
  active?: number;
  max?: number;
  roleNote?: string;
  updating?: boolean;
};

const health = (name: string, active = 0) => ({
  v: 1,
  at_ms: Date.now(),
  machine: { id: name, name, form: 'laptop', os: 'macos', os_version: '15', arch: 'arm64', nunchiro: '0.1.101', protocol: 2 },
  hw: { cores: 10, ram_gb: 32 },
  capacity: { limit: 256, limit_reason: 'pty', owner_max: null, suggested: 24, active, starting: 0, held: 0 },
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

async function fleet(app: Page, specs: Spec[], aliases: { name: string; host?: string }[] = []) {
  const status = () =>
    specs.map((m) => ({
      machine: m.alias,
      status: 'x',
      error: null,
      channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2, latency_ms: 25 },
      access: m.access ?? 'approval-required',
      projects: {},
      active_workers: m.active ?? 0,
      updating_access: !!m.updating,
      health: (m.state ?? 'up') === 'up' ? health(m.alias, m.active ?? 0) : undefined,
      policy: { placement: 'normal', pacing: 'automatic', max_workers: m.max ?? null, role_note: m.roleNote ?? null },
      folders: {},
    }));
  const writable = () => specs.filter((m) => m.access !== 'read-only');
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
          health: health('This Mac', 2),
          fleet: { runs_on: 'this' },
          totals: { writable_machines: 1 + writable().length, read_only_machines: specs.length - writable().length, active_workers: 2, capacity: 24 },
        });
      }
      if (r?.op === 'machine_status') return ok(msg.id, { type: 'machines', machines: status().filter((m) => m.machine === r.label) });
      if (r?.op === 'machine_details') {
        return ok(msg.id, {
          type: 'machine_details',
          machines: specs.map((m) => ({
            machine: m.alias,
            host: m.host ?? m.alias,
            user: null,
            port: null,
            keys: [],
            fingerprint: null,
            channel: { state: m.state ?? 'up', since_ms: 0, local_protocol: 2 },
            access: m.access ?? 'approval-required',
            projects: {},
          })),
          local: { label: 'This Mac', active_workers: 2 },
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
            access: m.access ?? 'approval-required',
            transport: m.transport ?? 'ssh',
            state: m.state === 'down' ? 'offline' : (m.active ?? 0) > 0 ? 'inuse' : 'standby',
            editable: true,
          })),
        });
      }
      if (r?.op === 'machine_aliases') return ok(msg.id, { type: 'machine_aliases', aliases });
      if (r?.op === 'machine_policy') return ok(msg.id, { type: 'ack' });
      if (r?.op === 'remote' && r.request?.op === 'health') return ok(msg.id, { type: 'health', health: health(String(r.machine), 0) });
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
}

async function openMachines(app: Page) {
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'machines');
  await expect(app.locator('.machines-page')).toBeVisible();
}

const page = (app: Page) => app.locator('.machines-page');

test('zoom_controls_pan_and_fit_reset: dot-grid canvas, bounded -/+/Fit buttons, and drag-pan', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [
    { alias: 'macbook', access: 'auto', active: 2 },
    { alias: 'studio', access: 'approval-required', active: 0 },
  ]);
  await openMachines(app);

  const map = page(app).locator('.mach-map');
  await expect(map).toBeVisible();
  const bgImage = await map.evaluate((el) => getComputedStyle(el).backgroundImage);
  expect(bgImage).toContain('radial-gradient');
  await expect(map).toHaveAttribute('data-zoom', '100');

  const zoomGroup = map.getByRole('group', { name: 'Map zoom' });
  const zoomOut = zoomGroup.getByRole('button', { name: 'Zoom out' });
  const zoomIn = zoomGroup.getByRole('button', { name: 'Zoom in' });
  const fit = zoomGroup.getByRole('button', { name: 'Fit' });
  await expect(zoomOut).toBeVisible();
  await expect(zoomIn).toBeVisible();
  await expect(fit).toBeVisible();

  // Zoom in to max 175%.
  await zoomIn.click();
  await expect(map).toHaveAttribute('data-zoom', '125');
  await zoomIn.click();
  await expect(map).toHaveAttribute('data-zoom', '150');
  await zoomIn.click();
  await expect(map).toHaveAttribute('data-zoom', '175');
  await expect(zoomIn).toBeDisabled();

  // Fit resets zoom to 100%.
  await fit.click();
  await expect(map).toHaveAttribute('data-zoom', '100');

  // Zoom out to min 50%.
  await zoomOut.click();
  await expect(map).toHaveAttribute('data-zoom', '75');
  await zoomOut.click();
  await expect(map).toHaveAttribute('data-zoom', '50');
  await expect(zoomOut).toBeDisabled();

  // Fit resets zoom to 100%.
  await fit.click();
  await expect(map).toHaveAttribute('data-zoom', '100');

  // Drag-pan on empty canvas background shifts stage transform, and Fit resets it.
  const stage = map.locator('.mach-stage');
  const box = (await map.boundingBox())!;
  const startX = box.x + box.width - 24;
  const startY = box.y + 24;
  await app.mouse.move(startX, startY);
  await app.mouse.down();
  await app.mouse.move(startX - 48, startY + 28, { steps: 4 });
  await app.mouse.up();
  const panned = await stage.evaluate((el) => el.style.transform);
  expect(panned).not.toBe('translate(0px, 0px) scale(1)');

  await fit.click();
  await expect(stage).toHaveCSS('transform', 'matrix(1, 0, 0, 1, 0, 0)');
  await expect(map).toHaveAttribute('data-zoom', '100');

  // Ctrl+wheel zooms smoothly within bounds while plain wheel does not change zoom.
  await map.dispatchEvent('wheel', { deltaY: -120, ctrlKey: false, metaKey: false });
  await expect(map).toHaveAttribute('data-zoom', '100');
  await map.dispatchEvent('wheel', { deltaY: -120, ctrlKey: true });
  await expect(map).toHaveAttribute('data-zoom', '110');
  await fit.click();
  await expect(map).toHaveAttribute('data-zoom', '100');
});

test('legend_renders_for_fleet_and_stays_hidden_on_one_mac', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await fleet(app, []);
  await openMachines(app);

  // 1 Mac: calm card only, no map/legend/zoom/search.
  await expect(page(app).locator('[data-machine-card="this-mac"]')).toBeVisible();
  await expect(page(app).locator('.mach-map, .mach-legend, .mach-zoom')).toHaveCount(0);
  await expect(page(app).getByRole('searchbox', { name: 'Find a machine' })).toHaveCount(0);
});

test('legend_and_curved_svg_edges_reflect_states_transport_and_readonly_eye', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [
    { alias: 'macbook', host: 'macbook.ts.net', transport: 'tailscale', access: 'auto', active: 3 },
    { alias: 'studio', host: 'studio.local', transport: 'ssh', access: 'full-access', active: 0 },
    { alias: 'vps', state: 'down', access: 'read-only', active: 0 },
    { alias: 'mini', state: 'up', access: 'approval-required', active: 0, updating: true },
  ]);
  await openMachines(app);

  const map = page(app).locator('.mach-map');
  const legend = map.locator('.mach-legend');
  await expect(legend).toBeVisible();
  for (const label of ['In use', 'Standby', 'Offline', 'Link']) {
    await expect(legend).toContainText(label);
  }

  // Curved SVG bezier edges for each peer.
  for (const [alias, stateClass] of [
    ['macbook', 'inuse'],
    ['studio', 'standby'],
    ['vps', 'offline'],
  ] as const) {
    const edge = map.locator(`[data-edge="${alias}"]`);
    await expect(edge).toHaveClass(new RegExp(`\\b${stateClass}\\b`));
    const path = edge.locator('svg.mach-edge-svg path.mach-edge-path');
    await expect(path).toHaveCount(1);
    const d = (await path.getAttribute('d')) ?? '';
    expect(d, `${alias} edge uses cubic bezier C`).toMatch(/^M[\d., -]+C/);
    await expect(edge.locator('svg.mach-edge-svg path.mach-edge-arrow')).toHaveCount(1);
  }

  // In use is green solid, offline is dashed.
  const inuseStroke = await map.locator('[data-edge="macbook"] path.mach-edge-path').evaluate((el) => getComputedStyle(el).stroke);
  const okColor = await app.evaluate(() => {
    const probe = document.createElement('span');
    probe.style.color = 'var(--ok)';
    document.querySelector('.machines-page')!.appendChild(probe);
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  });
  expect(inuseStroke).toBe(okColor);

  const offlineDash = await map.locator('[data-edge="vps"] path.mach-edge-path').evaluate((el) => getComputedStyle(el).strokeDasharray);
  expect(offlineDash).not.toBe('none');

  // Transport cues and Read only eye glyph + hollow arrowhead + Updating access.
  await expect(map.locator('[data-edge="macbook"] .mach-edge-transport')).toHaveText('Tailscale');
  await expect(map.locator('[data-edge="studio"] .mach-edge-transport')).toHaveText('studio.local');
  const roEdge = map.locator('[data-edge="vps"]');
  await expect(roEdge).toHaveClass(/\bread\b/);
  await expect(roEdge.locator('.mach-achip')).toContainText('Read only');
  await expect(roEdge.locator('.mach-achip svg')).toHaveCount(1);
  await expect(map.locator('[data-edge="mini"] .mach-achip')).toHaveText('Updating access');
});

test('node_quick_link_opens_modal_while_node_click_opens_detail', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(
    app,
    [
      { alias: 'macbook', access: 'auto', active: 2 },
      { alias: 'studio', access: 'approval-required', active: 0 },
    ],
    [{ name: 'mini', host: 'mini.local' }],
  );
  await openMachines(app);

  // Link-out counts and status dots on nodes.
  await expect(page(app).locator('[data-machine-node="this-mac"]')).toContainText('2 links out');
  await expect(page(app).locator('[data-machine-node="macbook"]')).toContainText('No links out');
  await expect(page(app).locator('[data-machine-node="this-mac"] .mach-dot')).toHaveCount(1);
  await expect(page(app).locator('[data-machine-node="macbook"] .mach-dot')).toHaveCount(1);

  // Clicking + on a peer node opens LinkModal pre-seeded for that peer without opening detail.
  const peerAdd = page(app).locator('[data-quick-link="macbook"]');
  await expect(peerAdd).toBeVisible();
  await peerAdd.click();
  const editModal = app.getByRole('dialog', { name: 'Link This Mac to macbook' });
  await expect(editModal).toBeVisible();
  await expect(page(app).locator('[data-machine-detail]')).toHaveCount(0);
  await editModal.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(editModal).toHaveCount(0);

  // Clicking + on This Mac opens LinkModal for a new link.
  await page(app).locator('[data-quick-link="this-mac"]').click();
  const newModal = app.getByRole('dialog', { name: /^Link This Mac to/ });
  await expect(newModal).toBeVisible();
  await newModal.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(newModal).toHaveCount(0);

  // Clicking the node itself opens the inline detail panel below the map.
  await page(app).locator('[data-machine-node="macbook"]').click();
  await expect(page(app).locator('[data-machine-detail="macbook"]')).toBeVisible();
});

test('find_a_machine_filters_and_highlights_across_map_and_list', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [
    { alias: 'macbook', access: 'auto', active: 1, roleNote: 'iOS builds' },
    { alias: 'studio', access: 'auto', active: 2, roleNote: 'GPU training' },
    { alias: 'vps', state: 'down', access: 'read-only', roleNote: 'staging box' },
  ]);
  await openMachines(app);

  const search = page(app).getByRole('searchbox', { name: 'Find a machine' });
  await expect(search).toBeVisible();

  // Filter by role note in Map view: matching node stays crisp, non-matching dim, This Mac stays visible.
  await search.fill('GPU');
  await expect(page(app).locator('[data-machine-node="studio"]')).toHaveAttribute('data-match', 'true');
  await expect(page(app).locator('[data-machine-node="macbook"]')).toHaveAttribute('data-match', 'false');
  await expect(page(app).locator('[data-machine-node="vps"]')).toHaveAttribute('data-match', 'false');
  await expect(page(app).locator('[data-machine-node="this-mac"]')).toBeVisible();
  const studioLane = page(app).locator('.mach-lane', { has: app.locator('[data-machine-node="studio"]') });
  const macbookLane = page(app).locator('.mach-lane', { has: app.locator('[data-machine-node="macbook"]') });
  await expect(studioLane).not.toHaveClass(/\bdimmed\b/);
  await expect(macbookLane).toHaveClass(/\bdimmed\b/);
  await expect(studioLane).toHaveCSS('opacity', '1');
  await expect(macbookLane).toHaveCSS('opacity', '0.28');

  // Switching to List preserves the search query and filters rows cleanly.
  await page(app).getByRole('group', { name: 'View' }).getByRole('button', { name: 'List', exact: true }).click();
  await expect(search).toHaveValue('GPU');
  await expect(page(app).locator('[data-machine-item="studio"]')).toBeVisible();
  await expect(page(app).locator('[data-machine-item="macbook"]')).toHaveCount(0);

  // Clearing restores all machines in List and Map.
  await search.fill('');
  await expect(page(app).locator('[data-machine-item="macbook"]')).toBeVisible();
  await expect(page(app).locator('[data-machine-item="studio"]')).toBeVisible();
  await page(app).getByRole('group', { name: 'View' }).getByRole('button', { name: 'Map', exact: true }).click();
  await expect(macbookLane).not.toHaveClass(/\bdimmed\b/);
  await expect(macbookLane).toHaveCSS('opacity', '1');

  // Non-matching search shows status feedback while keeping This Mac oriented.
  await search.fill('no-such-machine-xyz');
  await expect(page(app).locator('.mach-map-empty')).toContainText('No machine matches.');
  await expect(page(app).locator('[data-machine-node="this-mac"]')).toBeVisible();
});
