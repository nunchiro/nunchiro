// Interactive Machines Map: dot-grid canvas, zoom/pan -/+/Fit and auto-fit, status legend,
// curved link lines with transport/access chips, This Mac link count and + quick-link button,
// and shared Find a machine search across Map and List.
import type { Locator, Page } from '@playwright/test';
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
      if (r?.op === 'machine_policy') {
        // An unlink drops that machine's link (and its chip) from the next read.
        const act = (r as unknown as { action?: { op?: string; to?: string } }).action;
        if (act?.op === 'unlink') { const i = specs.findIndex((m) => m.alias === act.to); if (i >= 0) specs.splice(i, 1); }
        return ok(msg.id, { type: 'ack' });
      }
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

type Box = { x: number; y: number; width: number; height: number };
const overlaps = (a: Box, b: Box) =>
  a.x < b.x + b.width - 1 && a.x + a.width > b.x + 1 && a.y < b.y + b.height - 1 && a.y + a.height > b.y + 1;

async function expectAllNodesInsideMap(map: Locator, ids: string[], label: string) {
  const mapBox = (await map.boundingBox())!;
  const legendBox = (await map.locator('.mach-legend').boundingBox())!;
  const zoomBox = (await map.locator('.mach-zoom').boundingBox())!;
  for (const id of ids) {
    const nb = (await map.locator(`[data-machine-node="${id}"]`).boundingBox())!;
    expect(nb.x, `${label}: ${id} left inside map`).toBeGreaterThanOrEqual(mapBox.x - 1);
    expect(nb.y, `${label}: ${id} top inside map`).toBeGreaterThanOrEqual(mapBox.y - 1);
    expect(nb.x + nb.width, `${label}: ${id} right inside map`).toBeLessThanOrEqual(mapBox.x + mapBox.width + 1);
    expect(nb.y + nb.height, `${label}: ${id} bottom inside map`).toBeLessThanOrEqual(mapBox.y + mapBox.height + 1);
    expect(overlaps(nb, legendBox), `${label}: ${id} does not overlap legend`).toBe(false);
    expect(overlaps(nb, zoomBox), `${label}: ${id} does not overlap zoom`).toBe(false);
  }
}

test('zoom_controls_pan_and_fit_reset: dot-grid canvas, bounded -/+/Fit buttons, proportional wheel, and drag-pan', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [
    { alias: 'macbook', access: 'auto', active: 2 },
    { alias: 'studio', access: 'approval-required', active: 0 },
  ]);
  await openMachines(app);

  const map = page(app).locator('.mach-map');
  const stage = map.locator('.mach-stage');
  await expect(map).toBeVisible();
  const bgImage = await map.evaluate((el) => getComputedStyle(el).backgroundImage);
  expect(bgImage).toContain('radial-gradient');
  await expect(map).toHaveAttribute('data-zoom', '100');
  const fittedTransform = await stage.evaluate((el) => getComputedStyle(el).transform);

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

  // Drag-pan on empty canvas background shifts stage transform, and Fit restores the fitted transform.
  const box = (await map.boundingBox())!;
  const startX = box.x + box.width - 24;
  const startY = box.y + 24;
  await app.mouse.move(startX, startY);
  await app.mouse.down();
  await app.mouse.move(startX - 48, startY + 28, { steps: 4 });
  await app.mouse.up();
  const panned = await stage.evaluate((el) => getComputedStyle(el).transform);
  expect(panned).not.toBe(fittedTransform);

  await fit.click();
  await expect(stage).toHaveCSS('transform', fittedTransform);
  await expect(map).toHaveAttribute('data-zoom', '100');

  // Ctrl+wheel scales proportionally to deltaY (smooth trackpad pinch + responsive discrete tick) while plain wheel is ignored.
  await map.dispatchEvent('wheel', { deltaY: -120, ctrlKey: false, metaKey: false });
  await expect(map).toHaveAttribute('data-zoom', '100');
  await map.dispatchEvent('wheel', { deltaY: -12, ctrlKey: true });
  await expect(map).toHaveAttribute('data-zoom', '103');
  await map.dispatchEvent('wheel', { deltaY: -120, ctrlKey: true });
  await expect(map).toHaveAttribute('data-zoom', '118');
  await fit.click();
  await expect(map).toHaveAttribute('data-zoom', '100');
});

test('six_peers_fit_visibly_inside_map_on_render_and_after_pan_zoom_fit', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  const peers: Spec[] = [
    { alias: 'peer-1', access: 'auto', active: 2 },
    { alias: 'peer-2', access: 'auto', active: 1 },
    { alias: 'peer-3', access: 'approval-required', active: 0 },
    { alias: 'peer-4', access: 'full-access', active: 0 },
    { alias: 'peer-5', access: 'read-only', active: 0 },
    { alias: 'peer-6', state: 'down', access: 'approval-required', active: 0 },
  ];
  const allIds = ['this-mac', ...peers.map((p) => p.alias)];
  await fleet(app, peers);
  await openMachines(app);

  const map = page(app).locator('.mach-map');
  await expect(map).toBeVisible();
  // Six peers stay at full size: fit never shrinks the map's text below 11px.
  await expect(map).toHaveAttribute('data-zoom', '100');
  await expectAllNodesInsideMap(map, allIds, 'initial render (6 peers)');

  // Pan and zoom away, then click Fit: every node sits visibly inside .mach-map again and scroll resets to 0.
  const zoomGroup = map.getByRole('group', { name: 'Map zoom' });
  await zoomGroup.getByRole('button', { name: 'Zoom in' }).click();
  await zoomGroup.getByRole('button', { name: 'Zoom in' }).click();
  const box = (await map.boundingBox())!;
  await app.mouse.move(box.x + 12, box.y + 12);
  await app.mouse.down();
  await app.mouse.move(box.x + 120, box.y + 80, { steps: 4 });
  await app.mouse.up();
  await map.evaluate((el) => {
    el.scrollLeft = 40;
    el.scrollTop = 20;
    const vp = el.querySelector('.mach-viewport');
    if (vp) {
      vp.scrollLeft = 40;
      vp.scrollTop = 20;
    }
  });

  await zoomGroup.getByRole('button', { name: 'Fit' }).click();
  await expectAllNodesInsideMap(map, allIds, 'after pan+zoom+Fit (6 peers)');
  const scrollPos = await map.evaluate((el) => {
    const vp = el.querySelector('.mach-viewport');
    return { left: el.scrollLeft, top: el.scrollTop, vpLeft: vp?.scrollLeft ?? 0, vpTop: vp?.scrollTop ?? 0 };
  });
  expect(scrollPos).toEqual({ left: 0, top: 0, vpLeft: 0, vpTop: 0 });

  // Narrow viewport: legend and zoom controls never overlap each other or any node.
  await app.setViewportSize({ width: 560, height: 900 });
  const legendBox = (await map.locator('.mach-legend').boundingBox())!;
  const zoomBox = (await map.locator('.mach-zoom').boundingBox())!;
  expect(overlaps(legendBox, zoomBox), 'legend does not overlap zoom at 560px').toBe(false);
  for (const id of allIds) {
    const nb = (await map.locator(`[data-machine-node="${id}"]`).boundingBox())!;
    expect(overlaps(nb, legendBox), `${id} does not overlap legend at 560px`).toBe(false);
    expect(overlaps(nb, zoomBox), `${id} does not overlap zoom at 560px`).toBe(false);
  }
});

test('drag_releases_cleanly_on_zero_buttons_or_window_blur', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [
    { alias: 'macbook', access: 'auto', active: 2 },
    { alias: 'studio', access: 'approval-required', active: 0 },
  ]);
  await openMachines(app);

  const map = page(app).locator('.mach-map');
  const stage = map.locator('.mach-stage');
  const box = (await map.boundingBox())!;
  const sx = box.x + box.width - 20;
  const sy = box.y + 20;

  // 1. pointermove with buttons: 0 releases drag cleanly.
  await map.dispatchEvent('pointerdown', { pointerId: 1, button: 0, buttons: 1, clientX: sx, clientY: sy });
  await expect(map).toHaveClass(/\bdragging\b/);
  const beforeZero = await stage.evaluate((el) => el.style.transform);
  await map.dispatchEvent('pointermove', { pointerId: 1, button: 0, buttons: 0, clientX: sx - 50, clientY: sy + 30 });
  await expect(map).not.toHaveClass(/\bdragging\b/);
  expect(await stage.evaluate((el) => el.style.transform)).toBe(beforeZero);

  // 2. window blur releases an active drag cleanly.
  await app.mouse.move(sx, sy);
  await app.mouse.down();
  await expect(map).toHaveClass(/\bdragging\b/);
  await app.evaluate(() => window.dispatchEvent(new Event('blur')));
  await expect(map).not.toHaveClass(/\bdragging\b/);
  const afterBlur = await stage.evaluate((el) => el.style.transform);
  await app.mouse.move(sx - 60, sy + 40, { steps: 3 });
  expect(await stage.evaluate((el) => el.style.transform)).toBe(afterBlur);
  await app.mouse.up();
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
    { alias: 'studio', host: '192.168.1.42', transport: 'ssh', access: 'full-access', active: 0 },
    { alias: 'vps', host: '100.88.12.34', state: 'down', access: 'read-only', active: 0 },
    { alias: 'mini', host: 'mini.local', state: 'up', access: 'approval-required', active: 0, updating: true },
  ]);
  await openMachines(app);

  const map = page(app).locator('.mach-map');
  const legend = map.locator('.mach-legend');
  await expect(legend).toBeVisible();
  for (const label of ['Connected', 'Reconnecting', 'Offline', 'Link']) {
    await expect(legend).toContainText(label);
  }

  // Curved SVG bezier edges for each peer.
  for (const [alias, stateClass] of [
    ['macbook', 'connected'],
    ['studio', 'connected'],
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

  // Connected is green solid, offline is dashed.
  const connectedStroke = await map.locator('[data-edge="macbook"] path.mach-edge-path').evaluate((el) => getComputedStyle(el).stroke);
  const okColor = await app.evaluate(() => {
    const probe = document.createElement('span');
    probe.style.color = 'var(--ok)';
    document.querySelector('.machines-page')!.appendChild(probe);
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  });
  expect(connectedStroke).toBe(okColor);

  const offlineDash = await map.locator('[data-edge="vps"] path.mach-edge-path').evaluate((el) => getComputedStyle(el).strokeDasharray);
  expect(offlineDash).not.toBe('none');

  // Transport cues map .ts.net to Tailscale and never print raw LAN IPs; an offline or updating link names its state.
  await expect(map.locator('[data-edge="macbook"] .mach-edge-transport')).toHaveText('Tailscale · 25ms');
  await expect(map.locator('[data-edge="studio"] .mach-edge-transport')).toHaveText('SSH · 25ms');
  await expect(map.locator('[data-edge="vps"] .mach-edge-transport')).toHaveText('Offline');
  await expect(map.locator('[data-edge="mini"] .mach-edge-transport')).toHaveText('Updating…');
  await expect(map).not.toContainText('192.168.1.42');

  const roEdge = map.locator('[data-edge="vps"]');
  await expect(roEdge).toHaveClass(/\bread\b/);
  await expect(roEdge.locator('.mach-achip')).toContainText('Read only');
  await expect(roEdge.locator('.mach-achip svg')).toHaveCount(1);
  await expect(map.locator('[data-edge="mini"] .mach-achip')).toHaveText('Updating access');
});

test('this_mac_quick_link_and_links_out_without_false_peer_claims', async ({ app, core }) => {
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

  // This Mac shows its real outgoing link count; peers never claim "No links out" or duplicate the + quick-link button.
  await expect(page(app).locator('[data-machine-node="this-mac"]')).toContainText('2 links out');
  await expect(page(app).locator('[data-machine-node="macbook"]')).not.toContainText('No links out');
  await expect(page(app).locator('[data-machine-node="studio"]')).not.toContainText('No links out');
  await expect(page(app).locator('[data-machine-node="macbook"] .mach-node-links')).toHaveCount(0);
  await expect(page(app).locator('[data-machine-node="this-mac"] .mach-dot')).toHaveCount(1);
  await expect(page(app).locator('[data-machine-node="macbook"] .mach-dot')).toHaveCount(1);
  await expect(page(app).locator('[data-quick-link="macbook"]')).toHaveCount(0);
  await expect(page(app).locator('[data-quick-link="studio"]')).toHaveCount(0);

  // Clicking + on This Mac opens LinkModal for a new link without opening inline detail.
  const homeAdd = page(app).locator('[data-quick-link="this-mac"]');
  await expect(homeAdd).toBeVisible();
  await homeAdd.click();
  const newModal = app.getByRole('dialog', { name: /^Link This Mac to/ });
  await expect(newModal).toBeVisible();
  await expect(page(app).locator('[data-machine-detail]')).toHaveCount(0);
  await newModal.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(newModal).toHaveCount(0);

  // Clicking This Mac toggles its inline detail panel below the map.
  await page(app).locator('[data-machine-node="this-mac"]').click();
  await expect(page(app).locator('[data-machine-detail="this-mac"]')).toBeVisible();
  await page(app).locator('[data-machine-node="this-mac"]').click();
  await expect(page(app).locator('[data-machine-detail]')).toHaveCount(0);

  // Clicking a peer's access chip opens LinkModal for that peer, and clicking the peer opens its detail panel.
  await page(app).locator('[data-edge="macbook"] .mach-achip').click();
  const editModal = app.getByRole('dialog', { name: 'Link This Mac to macbook' });
  await expect(editModal).toBeVisible();
  await editModal.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(editModal).toHaveCount(0);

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

  // Filter by role note in Map view: matching node stays crisp, non-matching dim legibly (>= 0.55 on cards, 0.35 on edges).
  await search.fill('GPU');
  await expect(page(app).locator('[data-machine-node="studio"]')).toHaveAttribute('data-match', 'true');
  await expect(page(app).locator('[data-machine-node="macbook"]')).toHaveAttribute('data-match', 'false');
  await expect(page(app).locator('[data-machine-node="vps"]')).toHaveAttribute('data-match', 'false');
  await expect(page(app).locator('[data-machine-node="this-mac"]')).toBeVisible();
  const studioLane = page(app).locator('.mach-lane', { has: app.locator('[data-machine-node="studio"]') });
  const macbookLane = page(app).locator('.mach-lane', { has: app.locator('[data-machine-node="macbook"]') });
  await expect(studioLane).not.toHaveClass(/\bdimmed\b/);
  await expect(macbookLane).toHaveClass(/\bdimmed\b/);
  await expect(studioLane.locator('.mach-node-wrap')).toHaveCSS('opacity', '1');
  await expect(macbookLane.locator('.mach-node-wrap')).toHaveCSS('opacity', '0.55');
  await expect(macbookLane.locator('.mach-edge')).toHaveCSS('opacity', '0.35');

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
  await expect(macbookLane.locator('.mach-node-wrap')).toHaveCSS('opacity', '1');

  // Non-matching search shows status feedback while keeping This Mac oriented.
  await search.fill('no-such-machine-xyz');
  await expect(page(app).locator('.mach-map-empty')).toContainText('No machine matches.');
  await expect(page(app).locator('[data-machine-node="this-mac"]')).toBeVisible();
});

test('calm_cards_device_icons_pills_and_fleet_summary', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [
    { alias: 'macbook-air', access: 'auto', active: 2 },
    { alias: 'studio', access: 'full-access', active: 0 },
    { alias: 'build-box', state: 'down', access: 'read-only', active: 0 },
  ]);
  await openMachines(app);
  const map = page(app).locator('.mach-map');

  // Calm cards: no cell meter; one status line with its dot; no repeated Offline chip on an offline card.
  await expect(map.locator('.mach-cells')).toHaveCount(0);
  await expect(map.locator('[data-machine-node="macbook-air"] .mach-node-meta')).toHaveText('In use · 2');
  await expect(map.locator('[data-machine-node="studio"] .mach-node-meta')).toHaveText('Standby');
  await expect(map.locator('[data-machine-node="build-box"] .mach-node-meta')).toHaveText('Offline');
  await expect(map.locator('[data-machine-node="build-box"] .mach-chip')).toHaveCount(0);
  await expect(map.locator('[data-machine-node="this-mac"] .mach-node-meta')).toHaveText('3 links out');

  // Device icons: the owner's name first (Air = laptop, Studio = desktop), then the reported form (the fixture says laptop).
  const icon = (id: string) => map.locator(`[data-machine-node="${id}"] .mach-node-ico path`).first().getAttribute('d');
  expect(await icon('macbook-air')).toBe(await icon('this-mac'));
  expect(await icon('studio')).not.toBe(await icon('macbook-air'));

  // The access pill always carries one glyph (bars, or the eye for Read only) and sits on a filled surface.
  for (const id of ['macbook-air', 'studio', 'build-box']) await expect(map.locator(`[data-edge="${id}"] .mach-achip svg`)).toHaveCount(1);
  const pillBg = await map.locator('[data-edge="studio"] .mach-achip').evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(pillBg).not.toBe('rgba(0, 0, 0, 0)');

  // This Mac's + is an accent circle beside the card, clear of its border and text.
  const add = page(app).locator('[data-quick-link="this-mac"]');
  const run = await app.evaluate(() => {
    const probe = document.createElement('span');
    probe.style.color = 'var(--run)';
    document.querySelector('.machines-page')!.appendChild(probe);
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  });
  await expect(add).toHaveCSS('background-color', run);
  const [addBox, homeBox] = [(await add.boundingBox())!, (await map.locator('[data-machine-node="this-mac"]').boundingBox())!];
  const gap = addBox.x - (homeBox.x + homeBox.width);
  expect(gap).toBeGreaterThan(0);
  expect(gap).toBeLessThanOrEqual(12);
  expect(Math.abs(addBox.y + addBox.height / 2 - (homeBox.y + homeBox.height / 2))).toBeLessThanOrEqual(2);

  // Fit is an icon button with its name and hint; the fleet summary sits right under the map.
  const fit = map.getByRole('group', { name: 'Map zoom' }).getByRole('button', { name: 'Fit' });
  await expect(fit.locator('svg')).toHaveCount(1);
  await expect(fit).toHaveAttribute('title', 'Fit all machines in view');
  const sum = page(app).locator('.mach-map + .mach-map-sum');
  await expect(sum).toHaveText('4 machines, 3 links');
});

test('link_modal_keeps_tab_inside_returns_focus_to_its_opener_and_a_node_is_described_by_its_status', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [{ alias: 'macbook', access: 'auto', active: 2 }, { alias: 'studio', access: 'approval-required' }]);
  await openMachines(app);

  // The node's name replaces its text for a screen reader, so its status line is its description; each card has its own id.
  const nodes = page(app).locator('[data-machine-node]');
  const described = await nodes.evaluateAll((els) =>
    els.map((el) => ({ ids: (el.getAttribute('aria-describedby') ?? '').split(' ').filter(Boolean), meta: el.querySelector('.mach-node-meta')?.textContent?.trim() ?? '' })),
  );
  expect(described).toHaveLength(3);
  for (const d of described) expect(d.ids.length).toBeGreaterThan(0);
  const idsOf = await nodes.evaluateAll((els) => els.map((el) => (el.getAttribute('aria-describedby') ?? '').split(' ')[0]));
  expect(new Set(idsOf).size).toBe(3);
  const spoken = await nodes.nth(1).evaluate((el) => (el.getAttribute('aria-describedby') ?? '').split(' ').map((id) => document.getElementById(id)?.textContent ?? '').join(' '));
  expect(spoken).toContain(described[1].meta);

  // Tab wraps at both ends of the dialog and never reaches the page behind it.
  const chip = page(app).locator('[data-edge="macbook"] .mach-achip');
  await chip.focus();
  await app.keyboard.press('Enter');
  const modal = app.getByRole('dialog', { name: 'Link This Mac to macbook' });
  await expect(modal).toBeVisible();
  const controls = modal.locator('button:not(:disabled), select:not(:disabled)');
  await controls.last().focus();
  await app.keyboard.press('Tab');
  await expect(controls.first()).toBeFocused();
  await app.keyboard.press('Shift+Tab');
  await expect(controls.last()).toBeFocused();

  // Escape returns focus to the control that opened the dialog, not to the Add button.
  await app.keyboard.press('Escape');
  await expect(modal).toHaveCount(0);
  await expect(chip).toBeFocused();

  // So does a saved change.
  await chip.focus();
  await app.keyboard.press('Enter');
  await expect(modal).toBeVisible();
  await modal.getByRole('radio', { name: 'Read only' }).click();
  await modal.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(modal).toHaveCount(0);
  await expect(chip).toBeFocused();
});

test('link_modal_returns_focus_to_the_clicked_chip_not_an_older_control_and_to_Add_after_an_unlink', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.setViewportSize({ width: 1440, height: 900 });
  await fleet(app, [{ alias: 'macbook', access: 'auto' }, { alias: 'studio', access: 'approval-required' }]);
  await openMachines(app);

  // WebKit does not move focus to a clicked button: focus the search box, then click the chip without focusing it.
  const search = page(app).getByRole('searchbox', { name: 'Find a machine' });
  const chip = page(app).locator('[data-edge="macbook"] .mach-achip');
  await search.focus();
  await chip.dispatchEvent('click');
  const modal = app.getByRole('dialog', { name: 'Link This Mac to macbook' });
  await expect(modal).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(modal).toHaveCount(0);
  await expect(chip).toBeFocused();

  // An unlink removes the chip that opened the dialog: focus goes to the Add button, not the page body.
  await search.focus();
  await chip.dispatchEvent('click');
  await expect(modal).toBeVisible();
  await modal.getByRole('button', { name: 'Unlink', exact: true }).click();
  await modal.getByRole('button', { name: 'Unlink', exact: true }).click();
  await expect(modal).toHaveCount(0);
  await expect(chip).toHaveCount(0);
  await expect(app.getByRole('button', { name: 'Link a machine' })).toBeFocused();
});
