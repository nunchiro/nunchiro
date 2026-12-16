// Hands Control Pane E2E verification:
// - mounts cleanly inside the widget registry / side slot (zero new layout hosts)
// - renders active lease countdown clock + ops left, target window PNG + highlighted element ring,
//   AX outline tab, and step log with OK / Handoff / MAY_HAVE_RUN / Refused status pills
// - clicking the Stop kill-switch button invokes `hands_kill_switch` and clears active leases
// - CSS uses Design Book tokens only (0 hex colors, 0 raw px border-radius literals).
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, REPO, test } from './fixtures';

// Valid 1x1 PNG (base64) for deterministic target window witness rendering.
const ONE_PX_PNG_B64 =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
const SAMPLE_SHA = 'a'.repeat(64);

function handsZoneLayout(): string {
  return [
    'version = 1',
    'locked = false',
    '',
    '[root]',
    'id = "main"',
    'split = "row"',
    '',
    '[[root.children]]',
    'id = "term"',
    'widgets = ["terminal", "composer"]',
    '',
    '[[root.children]]',
    'id = "hands-slot"',
    'widgets = ["hands"]',
    '',
  ].join('\n');
}

test('hands_pane_displays_lease_witness_ring_outline_log_and_triggers_kill_switch', async ({ app, core }) => {
  fs.writeFileSync(path.join(core.home, 'layout.toml'), handsZoneLayout());

  let killed = false;
  let killCalls = 0;
  let witnessCalls = 0;
  const now = Date.now();

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const text = typeof raw === 'string' ? raw : raw.toString('utf8');
      let msg: { id?: number; request?: { op?: string; sha?: string; reason?: string } } | null = null;
      try {
        msg = JSON.parse(text);
      } catch {
        // pass through non-JSON
      }
      const op = msg?.request?.op;
      if (op === 'hands_pane_state' && typeof msg?.id === 'number') {
        const reply = killed
          ? {
              type: 'hands_pane_state',
              available: false,
              kill_switch_ready: false,
              hotkey: '⌃⌥⌘.',
              leases: [],
              ax_outline: null,
              latest_witness: null,
              log: [
                {
                  id: 5,
                  ts_ms: now + 4000,
                  session_id: null,
                  bundle_id: '*',
                  verb: 'KillSwitch',
                  status: 'may_have_run',
                  summary: 'kill_switch (pane_stop): leases_ended=1 jobs_aborted=1',
                  ring_png_id: null,
                  ring: null,
                },
              ],
            }
          : {
              type: 'hands_pane_state',
              available: true,
              kill_switch_ready: true,
              hotkey: '⌃⌥⌘.',
              leases: [
                {
                  lease_id: 'lease-1',
                  session_id: 'sess-1',
                  bundle_id: 'com.apple.TextEdit',
                  team_id: 'APPLE',
                  generation: 1,
                  ops_left: 19,
                  expires_at_ms: now + 5 * 60 * 1000,
                },
              ],
              ax_outline: {
                bundle_id: 'com.apple.TextEdit',
                window_title: 'Draft.txt',
                ts_ms: now,
                nodes: [
                  { index: 0, role: 'AXButton', label: 'Send' },
                  { index: 1, role: 'AXTextArea', label: 'Body' },
                ],
              },
              latest_witness: {
                png_sha256: SAMPLE_SHA,
                bundle_id: 'com.apple.TextEdit',
                window_title: 'Draft.txt',
                width: 800,
                height: 600,
                ring: { x: 100, y: 120, w: 160, h: 40, window_w: 800, window_h: 600 },
                ts_ms: now + 3500,
              },
              log: [
                {
                  id: 1,
                  ts_ms: now,
                  session_id: 'sess-1',
                  bundle_id: 'com.apple.TextEdit',
                  verb: 'Snapshot',
                  status: 'ok',
                  summary: 'Draft.txt (2 controls)',
                  ring_png_id: SAMPLE_SHA,
                  ring: { x: 100, y: 120, w: 160, h: 40, window_w: 800, window_h: 600 },
                },
                {
                  id: 2,
                  ts_ms: now + 1000,
                  session_id: 'sess-1',
                  bundle_id: 'com.apple.TextEdit',
                  verb: 'Screenshot',
                  status: 'handoff',
                  summary: 'hands_handoff: pixel_witness_unavailable',
                  ring_png_id: null,
                  ring: null,
                },
                {
                  id: 3,
                  ts_ms: now + 2000,
                  session_id: 'sess-1',
                  bundle_id: 'com.apple.TextEdit',
                  verb: 'Press',
                  status: 'may_have_run',
                  summary: 'hands_handoff: may_have_run',
                  ring_png_id: null,
                  ring: null,
                },
                {
                  id: 4,
                  ts_ms: now + 3000,
                  session_id: 'sess-1',
                  bundle_id: 'com.apple.TextEdit',
                  verb: 'Press',
                  status: 'refused',
                  summary: 'hands_ref_stale: frame changed',
                  ring_png_id: null,
                  ring: null,
                },
              ],
            };
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: reply } }));
        return;
      }
      if (op === 'hands_witness_shot' && typeof msg?.id === 'number') {
        witnessCalls += 1;
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'hands_witness_shot',
                sha: msg.request?.sha ?? SAMPLE_SHA,
                png_b64: ONE_PX_PNG_B64,
              },
            },
          }),
        );
        return;
      }
      if (op === 'hands_kill_switch' && typeof msg?.id === 'number') {
        killCalls += 1;
        killed = true;
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'hands_kill_switch',
                leases_ended: 1,
                jobs_aborted: 1,
                cards_retired: 1,
              },
            },
          }),
        );
        return;
      }
      server.send(raw);
    });
    server.onMessage((msg) => ws.send(msg));
  });

  await openWindow(app);

  const pane = app.locator('[data-hands-pane]');
  await expect(pane).toBeVisible();

  // Header shows kill-switch armed badge and hotkey.
  await expect(pane.locator('[data-kill-switch-ready="true"]')).toBeVisible();
  await expect(pane).toContainText('⌃⌥⌘.');

  // Active lease clock (`mm:ss`) and ops left render.
  const leaseRow = pane.locator('[data-lease-id="lease-1"]');
  await expect(leaseRow).toBeVisible();
  await expect(leaseRow).toContainText('com.apple.TextEdit');
  await expect(leaseRow.locator('[data-lease-clock]')).toHaveText(/^\d{2}:\d{2}$/);
  await expect(leaseRow.locator('[data-lease-ops]')).toContainText('19');

  // Target element-ring PNG witness renders with highlighted element ring overlay.
  await expect(pane.locator('[data-witness-stage] img.hp-shot')).toBeVisible();
  await expect(pane.locator('[data-element-ring]')).toBeVisible();
  expect(witnessCalls).toBeGreaterThan(0);

  // Step log renders OK, Handoff, MAY_HAVE_RUN, and Refused status pills.
  const log = pane.locator('[data-step-log]');
  await expect(log.locator('[data-status-pill="ok"]')).toHaveText('OK');
  await expect(log.locator('[data-status-pill="handoff"]')).toHaveText('Handoff');
  await expect(log.locator('[data-status-pill="may_have_run"]')).toHaveText('MAY_HAVE_RUN');
  await expect(log.locator('[data-status-pill="refused"]')).toHaveText('Refused');

  // Switch to AX Outline tab and verify indexed nodes.
  await pane.locator('[data-hp-tab="outline"]').click();
  const outline = pane.locator('[data-ax-outline]');
  await expect(outline).toBeVisible();
  await expect(outline.locator('[data-ax-index="0"]')).toContainText('[0]');
  await expect(outline.locator('[data-ax-index="0"]')).toContainText('AXButton');
  await expect(outline.locator('[data-ax-index="0"]')).toContainText('Send');

  // Click Stop kill-switch button -> invokes hands_kill_switch and clears leases.
  await pane.locator('[data-act="kill-switch"]').click();
  await expect.poll(() => killCalls).toBe(1);
  await expect(pane.locator('[data-leases-empty]')).toBeVisible();
  await expect(pane.locator('[data-kill-switch-ready="false"]')).toBeVisible();
});

test('hands_pane_clears_stale_png_on_newer_handoff_and_uses_distinct_icon', async ({ app, core }) => {
  fs.writeFileSync(path.join(core.home, 'layout.toml'), handsZoneLayout());

  let handoffArrived = false;
  const now = Date.now();

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const text = typeof raw === 'string' ? raw : raw.toString('utf8');
      let msg: { id?: number; request?: { op?: string; sha?: string } } | null = null;
      try {
        msg = JSON.parse(text);
      } catch {
        // pass through
      }
      const op = msg?.request?.op;
      if (op === 'hands_pane_state' && typeof msg?.id === 'number') {
        const reply = {
          type: 'hands_pane_state',
          available: true,
          kill_switch_ready: true,
          hotkey: '⌃⌥⌘.',
          leases: [],
          ax_outline: null,
          latest_witness: {
            png_sha256: SAMPLE_SHA,
            bundle_id: 'com.apple.TextEdit',
            window_title: 'Draft.txt',
            width: 800,
            height: 600,
            ring: { x: 750, y: 550, w: 300, h: 300, window_w: 800, window_h: 600 },
            ts_ms: now,
          },
          log: handoffArrived
            ? [
                {
                  id: 1,
                  ts_ms: now + 2000,
                  session_id: 'sess-1',
                  bundle_id: 'com.apple.TextEdit',
                  verb: 'screenshot',
                  status: 'handoff',
                  summary: 'handoff: pixel_witness_unavailable',
                },
                {
                  id: 2,
                  ts_ms: now + 3000,
                  session_id: 'sess-1',
                  bundle_id: 'com.apple.TextEdit',
                  verb: 'snapshot',
                  status: 'ok',
                  summary: 'snapshot Draft.txt',
                },
              ]
            : [],
        };
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: reply } }));
        return;
      }
      if (op === 'hands_witness_shot' && typeof msg?.id === 'number') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: { Ok: { type: 'hands_witness_shot', png_b64: ONE_PX_PNG_B64, content_type: 'image/png' } },
          }),
        );
        return;
      }
      server.send(raw);
    });
    server.onMessage((msg) => ws.send(msg));
  });

  await openWindow(app);
  const pane = app.locator('[data-hands-pane]');
  await expect(pane.locator('[data-witness-stage] img.hp-shot')).toBeVisible();
  // Clamped ring stays within 100% of window width/height (x=750, window_w=800 -> w clamped to 50 -> 6.25%).
  const ringStyle = await pane.locator('[data-element-ring]').getAttribute('style');
  expect(ringStyle).toContain('width: 6.25%');

  // Newer pixel_witness_unavailable handoff clears stale PNG and displays honest warning state.
  handoffArrived = true;
  await expect(pane.locator('[data-witness-empty][data-tone="warn"]')).toBeVisible({ timeout: 6000 });
  await expect(pane.locator('[data-witness-stage]')).toHaveCount(0);

  // Hands icon is distinct from Decisions icon.
  await app.locator('nav[data-bar="right"] .lay').click();
  const handsIcon = await app.locator('.lib .lcard[data-card="hands"] svg.oi').getAttribute('data-icon');
  const decisionsIcon = await app.locator('.lib .lcard[data-card="decisions"] svg.oi').getAttribute('data-icon');
  expect(handsIcon).toBe('hands-control');
  expect(decisionsIcon).toBe('hand');
  expect(handsIcon).not.toBe(decisionsIcon);
});

test('hands_pane_pick_window_button_invokes_witness_pick_and_renders_png', async ({ app, core }) => {
  fs.writeFileSync(path.join(core.home, 'layout.toml'), handsZoneLayout());

  let picked = false;
  let pickBundle = '';
  const now = Date.now();
  const PICKED_SHA = 'b'.repeat(64);

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const text = typeof raw === 'string' ? raw : raw.toString('utf8');
      let msg: { id?: number; request?: { op?: string; bundle_id?: string; sha?: string } } | null = null;
      try {
        msg = JSON.parse(text);
      } catch {
        // pass through
      }
      const op = msg?.request?.op;
      if (op === 'hands_pane_state' && typeof msg?.id === 'number') {
        const reply = {
          type: 'hands_pane_state',
          available: true,
          kill_switch_ready: true,
          hotkey: '⌃⌥⌘.',
          leases: [
            {
              lease_id: 'lease-pick-1',
              session_id: 'sess-1',
              bundle_id: 'com.apple.TextEdit',
              team_id: 'APPLE',
              generation: 1,
              ops_left: 20,
              expires_at_ms: now + 5 * 60 * 1000,
            },
          ],
          ax_outline: null,
          latest_witness: picked
            ? {
                png_sha256: PICKED_SHA,
                bundle_id: 'com.apple.TextEdit',
                window_title: 'Picked.txt',
                width: 800,
                height: 600,
                ring: null,
                ts_ms: now + 5000,
              }
            : null,
          log: picked
            ? [
                {
                  id: 1,
                  ts_ms: now + 5000,
                  session_id: null,
                  bundle_id: 'com.apple.TextEdit',
                  verb: 'witness_pick',
                  status: 'ok',
                  summary: 'witness_pick Picked.txt',
                  ring_png_id: PICKED_SHA,
                  ring: null,
                },
              ]
            : [],
        };
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: reply } }));
        return;
      }
      if (op === 'hands_witness_pick' && typeof msg?.id === 'number') {
        pickBundle = msg.request?.bundle_id ?? '';
        picked = true;
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'hands_witness_pick',
                bundle_id: pickBundle,
                window_title: 'Picked.txt',
                png_sha256: PICKED_SHA,
                png_b64: ONE_PX_PNG_B64,
                content_type: 'image/png',
                width: 800,
                height: 600,
              },
            },
          }),
        );
        return;
      }
      if (op === 'hands_witness_shot' && typeof msg?.id === 'number') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'hands_witness_shot',
                png_b64: ONE_PX_PNG_B64,
                content_type: 'image/png',
              },
            },
          }),
        );
        return;
      }
      server.send(raw);
    });
    server.onMessage((msg) => ws.send(msg));
  });

  await openWindow(app);
  const pane = app.locator('[data-hands-pane]');
  await expect(pane).toBeVisible();
  await expect(pane.locator('[data-witness-empty]')).toBeVisible();

  const pickBtn = pane.locator('[data-act="witness-pick"][data-bundle-id="com.apple.TextEdit"]');
  await expect(pickBtn).toBeVisible();
  await pickBtn.click();

  await expect.poll(() => pickBundle).toBe('com.apple.TextEdit');
  await expect(pane.locator('[data-witness-stage] img.hp-shot')).toBeVisible();
  await expect(pane.locator('[data-witness-stage]')).toContainText('Picked.txt');
});

test('hands_pane_live_view_toggle_renders_frame_bot_cursor_and_stops_on_unmount', async ({ app, core }) => {
  fs.writeFileSync(path.join(core.home, 'layout.toml'), handsZoneLayout());

  let picked = false;
  let liveActive = false;
  let startCalls = 0;
  let stopCalls = 0;
  const now = Date.now();
  const LIVE_SHA = 'c'.repeat(64);

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const text = typeof raw === 'string' ? raw : raw.toString('utf8');
      let msg: { id?: number; request?: { op?: string; bundle_id?: string } } | null = null;
      try {
        msg = JSON.parse(text);
      } catch {
        // pass through
      }
      const op = msg?.request?.op;
      if (op === 'hands_pane_state' && typeof msg?.id === 'number') {
        const reply = {
          type: 'hands_pane_state',
          available: true,
          kill_switch_ready: true,
          hotkey: '⌃⌥⌘.',
          leases: [
            {
              lease_id: 'lease-live-1',
              session_id: 'sess-live',
              bundle_id: 'com.apple.TextEdit',
              team_id: 'APPLE',
              generation: 1,
              ops_left: 18,
              expires_at_ms: now + 5 * 60 * 1000,
            },
          ],
          ax_outline: null,
          latest_witness: picked
            ? {
                png_sha256: SAMPLE_SHA,
                bundle_id: 'com.apple.TextEdit',
                window_title: 'LiveDoc.txt',
                width: 800,
                height: 600,
                ring: null,
                ts_ms: now + 1000,
              }
            : null,
          log: [],
        };
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: reply } }));
        return;
      }
      if (op === 'hands_witness_pick' && typeof msg?.id === 'number') {
        picked = true;
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'hands_witness_pick',
                bundle_id: 'com.apple.TextEdit',
                window_title: 'LiveDoc.txt',
                png_sha256: SAMPLE_SHA,
                png_b64: ONE_PX_PNG_B64,
                content_type: 'image/png',
                width: 800,
                height: 600,
              },
            },
          }),
        );
        return;
      }
      if (op === 'hands_witness_shot' && typeof msg?.id === 'number') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: { Ok: { type: 'hands_witness_shot', png_b64: ONE_PX_PNG_B64, content_type: 'image/png' } },
          }),
        );
        return;
      }
      if (op === 'hands_live_stream_start' && typeof msg?.id === 'number') {
        startCalls += 1;
        liveActive = true;
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'hands_live_stream_status',
                active: true,
                bundle_id: 'com.apple.TextEdit',
                window_title: 'LiveDoc.txt',
                fps: 3.0,
              },
            },
          }),
        );
        return;
      }
      if (op === 'hands_live_stream_stop' && typeof msg?.id === 'number') {
        stopCalls += 1;
        liveActive = false;
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'hands_live_stream_status',
                active: false,
                fps: 0.0,
              },
            },
          }),
        );
        return;
      }
      if (op === 'hands_live_frame' && typeof msg?.id === 'number') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'hands_live_frame',
                active: liveActive,
                bundle_id: 'com.apple.TextEdit',
                window_title: 'LiveDoc.txt',
                content_type: 'image/png',
                frame_b64: ONE_PX_PNG_B64,
                sha256: LIVE_SHA,
                width: 800,
                height: 600,
                seq: 4,
                ts_ms: Date.now(),
                fps: 2.9,
                cursor: {
                  bundle_id: 'com.apple.TextEdit',
                  x: 200,
                  y: 150,
                  window_w: 800,
                  window_h: 600,
                  label: 'Send',
                  verb: 'press',
                  accent_token: '--nav-tone-teal',
                  active: true,
                  seq: 3,
                  ts_ms: Date.now(),
                },
              },
            },
          }),
        );
        return;
      }
      server.send(raw);
    });
    server.onMessage((msg) => ws.send(msg));
  });

  await openWindow(app);
  const pane = app.locator('[data-hands-pane]');
  await expect(pane).toBeVisible();

  // Before picking a window, Live toggle is disabled with a clear hint.
  const liveToggle = pane.locator('[data-act="live-toggle"][data-bundle-id="com.apple.TextEdit"]');
  await expect(liveToggle).toBeDisabled();
  await expect(liveToggle).toHaveAttribute('title', /Pick a window first/i);

  // Pick window -> Live toggle becomes enabled.
  await pane.locator('[data-act="witness-pick"][data-bundle-id="com.apple.TextEdit"]').click();
  await expect(liveToggle).toBeEnabled();

  // Toggle Live ON -> renders live stream img, LIVE badge, fps pill, and synthetic Bot Cursor overlay.
  await liveToggle.click();
  await expect.poll(() => startCalls).toBe(1);
  await expect(liveToggle).toHaveAttribute('aria-pressed', 'true');
  await expect(pane.locator('[data-live-stage] img[data-live-stream="on"]')).toBeVisible();
  await expect(pane.locator('[data-live-badge]')).toContainText('LIVE');
  await expect(pane.locator('[data-live-fps]')).toContainText('2.9 fps');

  const cursor = pane.locator('[data-bot-cursor]');
  await expect(cursor).toBeVisible();
  await expect(cursor).toHaveAttribute('data-cursor-seq', '3');
  await expect(cursor).toHaveAttribute('data-cursor-accent', '--nav-tone-teal');
  const cursorStyle = await cursor.getAttribute('style');
  expect(cursorStyle).toContain('left: 25%');
  expect(cursorStyle).toContain('top: 25%');
  await expect(cursor.locator('[data-bot-cursor-tag]')).toContainText('press');
  await expect(cursor.locator('[data-bot-cursor-tag]')).toContainText('Send');

  // Toggle Live OFF -> sends hands_live_stream_stop and returns to Still witness view.
  await liveToggle.click();
  await expect.poll(() => stopCalls).toBe(1);
  await expect(pane.locator('[data-live-stage]')).toHaveCount(0);
  await expect(pane.locator('[data-witness-stage]')).toBeVisible();

  // Turn Live ON again, then reset layout to unmount the Hands pane cleanly -> auto-sends stop!
  await liveToggle.click();
  await expect.poll(() => startCalls).toBe(2);
  await expect(pane.locator('[data-live-stage]')).toBeVisible();
  await app.locator('nav[data-bar="right"] .lay').click();
  await expect(app.locator('.estrip')).toBeVisible();
  await app.locator('.estrip button.btn', { hasText: '↺' }).click();
  await expect(pane).toHaveCount(0);
  await expect.poll(() => stopCalls).toBe(2);
});

test('hands_pane_css_uses_design_tokens_only', () => {
  const css = fs.readFileSync(path.join(REPO, 'web/src/hands/hands-pane.css'), 'utf8');
  const stripped = css.replace(/\/\*[\s\S]*?\*\//g, '');
  // Zero hex color literals.
  expect(stripped).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
  // Zero raw px border-radius literals (only var(--r-*) or 50% allowed).
  const radii = [...stripped.matchAll(/border-radius\s*:\s*([^;]+);/g)].map((m) => m[1]!.trim());
  for (const r of radii) {
    expect(r).not.toMatch(/\d+px\b/);
  }
  // LiveView.tsx also uses zero hex literals.
  const liveTsx = fs.readFileSync(path.join(REPO, 'web/src/hands/LiveView.tsx'), 'utf8');
  expect(liveTsx).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
});

test('hands_pane_in_flight_live_start_sends_compensating_stop_on_kill_switch_and_unmount_and_clears_picked', async ({
  app,
  core,
}) => {
  fs.writeFileSync(path.join(core.home, 'layout.toml'), handsZoneLayout());

  let leaseActive = true;
  let leaseGen = 1;
  let pendingStartSend: (() => void) | null = null;
  const stopBundles: string[] = [];
  const now = Date.now();

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const text = typeof raw === 'string' ? raw : raw.toString('utf8');
      let msg: { id?: number; request?: { op?: string; bundle_id?: string } } | null = null;
      try {
        msg = JSON.parse(text);
      } catch {
        // pass through
      }
      const op = msg?.request?.op;
      if (op === 'hands_pane_state' && typeof msg?.id === 'number') {
        const reply = {
          type: 'hands_pane_state',
          available: true,
          kill_switch_ready: leaseActive,
          hotkey: '⌃⌥⌘.',
          leases: leaseActive
            ? [
                {
                  lease_id: `lease-race-${leaseGen}`,
                  session_id: 'sess-race',
                  bundle_id: 'com.apple.TextEdit',
                  team_id: 'APPLE',
                  generation: leaseGen,
                  ops_left: 20,
                  expires_at_ms: now + 5 * 60 * 1000,
                },
              ]
            : [],
          ax_outline: null,
          latest_witness: null,
          log: [],
        };
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: reply } }));
        return;
      }
      if (op === 'hands_witness_pick' && typeof msg?.id === 'number') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'hands_witness_pick',
                bundle_id: 'com.apple.TextEdit',
                window_title: 'Race.txt',
                png_sha256: SAMPLE_SHA,
                png_b64: ONE_PX_PNG_B64,
                content_type: 'image/png',
                width: 800,
                height: 600,
              },
            },
          }),
        );
        return;
      }
      if (op === 'hands_live_stream_start' && typeof msg?.id === 'number') {
        const startId = msg.id;
        pendingStartSend = () => {
          ws.send(
            JSON.stringify({
              id: startId,
              response: {
                Ok: {
                  type: 'hands_live_stream_status',
                  active: true,
                  bundle_id: 'com.apple.TextEdit',
                  window_title: 'Race.txt',
                  fps: 0.0,
                },
              },
            }),
          );
        };
        return;
      }
      if (op === 'hands_live_stream_stop' && typeof msg?.id === 'number') {
        stopBundles.push(msg.request?.bundle_id ?? '*');
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: { Ok: { type: 'hands_live_stream_status', active: false, fps: 0.0 } },
          }),
        );
        return;
      }
      if (op === 'hands_kill_switch' && typeof msg?.id === 'number') {
        leaseActive = false;
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: { Ok: { type: 'hands_kill_switch', leases_ended: 1, jobs_aborted: 1, cards_retired: 0 } },
          }),
        );
        return;
      }
      server.send(raw);
    });
    server.onMessage((msg) => ws.send(msg));
  });

  await openWindow(app);
  const pane = app.locator('[data-hands-pane]');
  await expect(pane).toBeVisible();

  // 1. Pick window -> Live button becomes enabled.
  const pickBtn = pane.locator('[data-act="witness-pick"][data-bundle-id="com.apple.TextEdit"]');
  const liveToggle = pane.locator('[data-act="live-toggle"][data-bundle-id="com.apple.TextEdit"]');
  await expect(liveToggle).toBeDisabled();
  await pickBtn.click();
  await expect(liveToggle).toBeEnabled();

  // 2. Click Live (start stays in flight), then click Kill-Switch BEFORE start resolves.
  await liveToggle.click();
  await expect.poll(() => pendingStartSend !== null).toBe(true);
  await pane.locator('[data-act="kill-switch"]').click();
  await expect(pane.locator('[data-leases-empty]')).toBeVisible();

  // Now resolve the delayed live_stream_start -> MUST send compensating stop & NOT re-enable LiveView.
  pendingStartSend!();
  pendingStartSend = null;
  await expect.poll(() => stopBundles.length).toBe(1);
  expect(stopBundles[0]).toBe('com.apple.TextEdit');
  await expect(pane.locator('[data-live-stage]')).toHaveCount(0);

  // 3. Re-grant a new lease -> pickedBundles was cleared on Kill-Switch, so Live button is disabled again!
  leaseGen = 2;
  leaseActive = true;
  await expect(liveToggle).toBeVisible({ timeout: 6000 });
  await expect(liveToggle).toBeDisabled();

  // 4. Pick again, then drop lease via poll (without Kill-Switch) and re-grant -> pickedBundles pruned!
  await pickBtn.click();
  await expect(liveToggle).toBeEnabled();
  leaseActive = false;
  await expect(pane.locator('[data-leases-empty]')).toBeVisible({ timeout: 6000 });
  leaseGen = 3;
  leaseActive = true;
  await expect(liveToggle).toBeVisible({ timeout: 6000 });
  await expect(liveToggle).toBeDisabled();

  // 5. Pick again, start Live (stays in flight), then unmount pane BEFORE start resolves -> compensating stop!
  await pickBtn.click();
  await expect(liveToggle).toBeEnabled();
  await liveToggle.click();
  await expect.poll(() => pendingStartSend !== null).toBe(true);
  await app.locator('nav[data-bar="right"] .lay').click();
  await expect(app.locator('.estrip')).toBeVisible();
  await app.locator('.estrip button.btn', { hasText: '↺' }).click();
  await expect(pane).toHaveCount(0);

  pendingStartSend!();
  pendingStartSend = null;
  await expect.poll(() => stopBundles.length).toBe(2);
  expect(stopBundles[1]).toBe('com.apple.TextEdit');
});

test('hands_pane_live_cursor_flips_near_edges_and_captions_keep_the_full_sha', async ({ app, core }) => {
  fs.writeFileSync(path.join(core.home, 'layout.toml'), handsZoneLayout());

  const bundle = 'com.kakao.KakaoTalkMac';
  const title = '카카오톡 — 프로젝트 디자인 최종 검토 회의록과 다음 분기 일정 정리 문서';
  const now = Date.now();
  let at = { x: 200, y: 150, seq: 1, label: '보내기' };

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const text = typeof raw === 'string' ? raw : raw.toString('utf8');
      let msg: { id?: number; request?: { op?: string } } | null = null;
      try {
        msg = JSON.parse(text);
      } catch {
        // pass through
      }
      const op = msg?.request?.op;
      const reply = (ok: unknown) => ws.send(JSON.stringify({ id: msg!.id, response: { Ok: ok } }));
      if (op === 'hands_pane_state') {
        reply({
          type: 'hands_pane_state',
          available: true,
          kill_switch_ready: true,
          hotkey: '⌃⌥⌘.',
          leases: [
            { lease_id: 'lease-edge', session_id: 's', bundle_id: bundle, team_id: 'T', generation: 1, ops_left: 3, expires_at_ms: now + 5 * 60 * 1000 },
          ],
          ax_outline: null,
          latest_witness: { png_sha256: SAMPLE_SHA, bundle_id: bundle, window_title: title, width: 800, height: 600, ring: null, ts_ms: now },
          log: [{ id: 1, ts_ms: now, session_id: 's', bundle_id: bundle, verb: 'Snapshot', status: 'ok', summary: '회의록 제목을 읽었어요' }],
        });
      } else if (op === 'hands_witness_shot') {
        reply({ type: 'hands_witness_shot', png_b64: ONE_PX_PNG_B64, content_type: 'image/png' });
      } else if (op === 'hands_live_stream_start' || op === 'hands_live_stream_stop') {
        reply({ type: 'hands_live_stream_status', active: op === 'hands_live_stream_start', bundle_id: bundle, window_title: title, fps: 3 });
      } else if (op === 'hands_live_frame') {
        reply({
          type: 'hands_live_frame',
          active: true,
          bundle_id: bundle,
          window_title: title,
          content_type: 'image/png',
          frame_b64: ONE_PX_PNG_B64,
          sha256: SAMPLE_SHA,
          width: 800,
          height: 600,
          seq: at.seq,
          ts_ms: Date.now(),
          fps: 3,
          cursor: { bundle_id: bundle, x: at.x, y: at.y, window_w: 800, window_h: 600, label: at.label, verb: 'press', accent_token: '--nav-tone-teal', active: true, seq: at.seq, ts_ms: Date.now() },
        });
      } else {
        server.send(raw);
      }
    });
    server.onMessage((msg) => ws.send(msg));
  });

  await app.emulateMedia({ reducedMotion: 'reduce' }); // no left/top transition: the boxes are read at rest
  await openWindow(app);
  const pane = app.locator('[data-hands-pane]');

  // Korean wraps at word spaces, not inside a word.
  await expect(pane.locator('.hp-log-summary')).toHaveCSS('word-break', 'keep-all');

  // The long window title gives way, never the 12-character frame fingerprint; the tooltip holds the whole title.
  const captionHolds = async (stage: string) => {
    const spans = pane.locator(`${stage} .hp-caption-mono`);
    await expect(spans.first()).toHaveAttribute('title', `${bundle} · ${title}`);
    await expect(spans.last()).toHaveText('a'.repeat(12));
    const clipped = (e: Element) => e.scrollWidth > e.clientWidth;
    expect(await spans.first().evaluate(clipped), `${stage}: the title is long enough to be cut`).toBe(true);
    expect(await spans.last().evaluate(clipped), `${stage}: the fingerprint is cut`).toBe(false);
  };
  await captionHolds('[data-witness-stage]');
  await pane.locator('[data-act="live-toggle"]').click();
  await captionHolds('[data-live-stage]');

  const cursor = pane.locator('[data-bot-cursor]');
  const spots = [
    { name: 'middle', x: 200, y: 150, flipX: false, flipY: false },
    { name: 'right edge', x: 790, y: 150, flipX: true, flipY: false },
    { name: 'bottom edge', x: 200, y: 590, flipX: false, flipY: true },
    { name: 'corner', x: 790, y: 590, flipX: true, flipY: true },
  ];
  for (const [i, spot] of spots.entries()) {
    at = { ...at, x: spot.x, y: spot.y, seq: i + 2 };
    await expect(cursor).toHaveAttribute('data-cursor-seq', String(at.seq));
    await expect(cursor, spot.name).toHaveJSProperty('dataset.flipX', spot.flipX ? '' : undefined);
    await expect(cursor, spot.name).toHaveJSProperty('dataset.flipY', spot.flipY ? '' : undefined);
    const m = await cursor.evaluate((el) => {
      const box = (e: Element) => e.getBoundingClientRect();
      const svg = el.querySelector('.hp-cursor-svg')!;
      const tag = el.querySelector<HTMLElement>('.hp-cursor-tag')!;
      // A dot on the arrow path's first point, so the tip is read through whatever mirrors the drawing.
      const dot = document.createElementNS('http://www.w3.org/2000/svg', 'circle');
      for (const [k, v] of Object.entries({ cx: '2', cy: '2', r: '0.5' })) dot.setAttribute(k, v);
      svg.appendChild(dot);
      const tip = box(dot);
      dot.remove();
      const canvas = box(el.closest('.hp-live-canvas')!);
      const point = { x: canvas.left + (parseFloat((el as HTMLElement).style.left) / 100) * canvas.width, y: canvas.top + (parseFloat((el as HTMLElement).style.top) / 100) * canvas.height };
      const pulse = box(el.querySelector('.hp-cursor-pulse')!);
      const outside = [tag, svg].filter((e) => {
        const r = box(e);
        return r.left < canvas.left - 0.5 || r.right > canvas.right + 0.5 || r.top < canvas.top - 0.5 || r.bottom > canvas.bottom + 0.5;
      }).length;
      return {
        outside,
        tagCut: tag.scrollWidth > tag.clientWidth,
        tipOff: Math.max(Math.abs(tip.left + tip.width / 2 - point.x), Math.abs(tip.top + tip.height / 2 - point.y)),
        pulseOff: Math.max(Math.abs(pulse.left + pulse.width / 2 - point.x), Math.abs(pulse.top + pulse.height / 2 - point.y)),
      };
    });
    expect(m.outside, `${spot.name}: arrow or label leaves the frame`).toBe(0);
    expect(m.tagCut, `${spot.name}: the label is cut`).toBe(false);
    expect(m.tipOff, `${spot.name}: the arrow tip is off the target`).toBeLessThanOrEqual(4);
    expect(m.pulseOff, `${spot.name}: the pulse is off the target`).toBeLessThanOrEqual(2);
  }

  // A long label left of the flip line in a narrow frame shortens to the room it has; the frame never cuts it.
  await app.setViewportSize({ width: 900, height: 900 });
  at = { x: 400, y: 150, seq: 9, label: '한글 긴 제목이 잘리지 않고 안전하게 줄바꿈되는지 확인하는 문서.pages' };
  await expect(cursor).toHaveAttribute('data-cursor-seq', '9');
  const spill = () =>
    cursor.evaluate((el) => el.querySelector('.hp-cursor-tag')!.getBoundingClientRect().right - el.closest('.hp-live-canvas')!.getBoundingClientRect().right);
  await expect.poll(spill, { message: 'the label leaves the frame' }).toBeLessThanOrEqual(0.5);
});

test('hands_pane_shows_the_stop_until_resume_hands_clears_it', async ({ app, core }) => {
  fs.writeFileSync(path.join(core.home, 'layout.toml'), handsZoneLayout());
  // The real core holds the stop: nothing is answered by the test.
  await openWindow(app);
  const pane = app.locator('[data-hands-pane]');
  await expect(pane).toBeVisible();
  await expect(pane.locator('[data-hands-stopped]')).toHaveCount(0);
  await pane.locator('[data-act="kill-switch"]').click();
  await expect(pane.locator('[data-hands-stopped]')).toContainText('You stopped Hands');
  await app.reload();
  await expect(pane.locator('[data-hands-stopped]')).toBeVisible();
  await pane.locator('[data-act="hands-resume"]').click();
  await expect(pane.locator('[data-hands-stopped]')).toHaveCount(0);
});
