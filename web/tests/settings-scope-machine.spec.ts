// SET-2 PR 2C: Machine Scope Bar (M-6), Remote Failure Modes & Isolation (M-7), Rail/Viewport Budget (M-8/M-9).
import type { Page } from '@playwright/test';
import { CoreClient, CoreRefusal, ScopeCancelledError, ScopedClientError } from '../src/api';
import { createMachineCore, isMutatingSettingsRequest } from '../src/settings/shell/machineCore';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { closeSettings, openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test.beforeEach(({ core }) => stripOnTop(core));

const scopeBar = (app: Page) => app.locator('.settings .sbar[role="group"][aria-label="Scope"]');
const machineTrigger = (app: Page) => scopeBar(app).locator('[data-machine-trigger]');

async function pickMachine(app: Page, name: string) {
  await machineTrigger(app).click();
  const list = scopeBar(app).getByRole('listbox', { name: 'Machine' });
  await expect(list).toBeVisible();
  await list.getByRole('option', { name: new RegExp(`^${name}`) }).click();
  await expect(list).toHaveCount(0);
}

const DEFAULT_MACHINES = [
  {
    machine: 'macbook',
    host: 'macbook.local',
    user: 'me',
    port: 22,
    keys: [],
    fingerprint: null,
    role_note: 'Heavy Rust builds',
    max_workers: 4,
    active_workers: 1,
    channel: { state: 'up', since_ms: 1_700_000_000_000, remote_version: '0.1.101', remote_protocol: 2, local_protocol: 2 },
  },
  {
    machine: 'studio',
    host: 'studio.local',
    user: 'me',
    port: 22,
    keys: [],
    fingerprint: null,
    role_note: 'Legacy Mac',
    max_workers: 2,
    active_workers: 0,
    channel: { state: 'version_mismatch', since_ms: 1_700_000_000_000, remote_version: '0.1.1', remote_protocol: 1, local_protocol: 2, error: 'version mismatch' },
  },
  {
    machine: 'offline-mac',
    host: 'offline.local',
    user: 'me',
    port: 22,
    keys: [],
    fingerprint: null,
    role_note: null,
    max_workers: null,
    active_workers: 0,
    channel: { state: 'down', since_ms: 1_700_000_000_000, error: 'SSH unavailable' },
  },
];

const LOCAL_INFO = { label: 'This Mac', role_note: 'Coordinator', max_workers: 2, active_workers: 0 };

test('M-6 M-8 M-9: scope bar visibility, 4 scoped pages, remote write isolation, ephemeral reset, rail budget at 1440x900', async ({ app, core }) => {
  await app.setViewportSize({ width: 1440, height: 900 });
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');

  const remoteState: Record<string, { lifetime: string; start_at_login: boolean; disable_hook_injection: boolean; keep_history: boolean; mask_history: boolean; keep_awake: boolean; worktrees_dir: string; features: Record<string, unknown> }> = {
    macbook: {
      lifetime: 'end_with_app',
      start_at_login: true,
      disable_hook_injection: false,
      keep_history: true,
      mask_history: false,
      keep_awake: true,
      worktrees_dir: '/srv/macbook/worktrees',
      features: { 'git.auto_clean_worktrees': true },
    },
  };
  const localWrites: unknown[] = [];
  const remoteWrites: { machine: string; inner: unknown }[] = [];

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const req = msg.request;
      if (req?.op === 'machine_details') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machine_details', local: LOCAL_INFO, machines: DEFAULT_MACHINES } } }));
        return;
      }
      if (req?.op === 'quit_settings' && req.patch) {
        localWrites.push(req.patch);
      }
      if (req?.op === 'machine_settings') {
        const m = remoteState[req.machine];
        const inner = req.inner;
        if (!m) {
          ws.send(JSON.stringify({ id: msg.id, response: { Err: `offline: ${req.machine} is unreachable` } }));
          return;
        }
        if (inner?.op === 'quit_settings') {
          if (inner.patch) {
            remoteWrites.push({ machine: req.machine, inner });
            if (inner.patch.keep_awake !== undefined) m.keep_awake = inner.patch.keep_awake;
            if (inner.patch.lifetime !== undefined) m.lifetime = inner.patch.lifetime;
            if (inner.patch.worktrees_dir !== undefined) m.worktrees_dir = inner.patch.worktrees_dir;
          }
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'quit_settings', settings: m } } }));
          return;
        }
        if (inner?.op === 'feature_get') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'feature', key: inner.key, value: m.features[inner.key] ?? null } } }));
          return;
        }
        if (inner?.op === 'account_list') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'accounts', accounts: [], defaults: {} } } }));
          return;
        }
        if (inner?.op === 'account_usage') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'account_usage', rows: [] } } }));
          return;
        }
        if (inner?.op === 'acp_agents') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'acp_agents', terminal: [], acp: [], file: '' } } }));
          return;
        }
        if (inner?.op === 'agent_update_state') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'agent_update_state', rows: [], checked: true } } }));
          return;
        }
        if (inner?.op === 'agent_command_status') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'agent_command_status', view: { agent: inner.agent, state: 'default', command: null, args: [], env: [], found_path: null } } } }));
          return;
        }
        if (inner?.op === 'snapshot') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'snapshot', sessions: [], pending: [] } } }));
          return;
        }
        if (inner?.op === 'agent_permission_get') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'agent_permission', claude: 'ask', codex: 'ask' } } }));
          return;
        }
        if (inner?.op === 'git_providers') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'git_providers', providers: [] } } }));
          return;
        }
        if (inner?.op === 'pr_live') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'pr_live', on: false, offered: false, front: false, entries: [], state: 'off' } } }));
          return;
        }
        if (inner?.op === 'extensions_list') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'extensions', dir: '/srv/macbook/extensions', items: [], mcp: [], own: [], too_large: [] } } }));
          return;
        }
        if (inner?.op === 'widget_list') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'widgets', widgets: [] } } }));
          return;
        }
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'ack' } } }));
        return;
      }
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });

  await openWindow(app);
  await openSettings(app);

  // M-8 & M-9: rail item count <= 22 and zero rail scroll at 1440x900.
  const railStats = await app.locator('.settings nav[aria-label]').evaluate((nav) => ({
    items: nav.querySelectorAll('button, a').length,
    scrollHeight: nav.scrollHeight,
    clientHeight: nav.clientHeight,
  }));
  expect(railStats.items).toBeLessThanOrEqual(22);
  expect(railStats.scrollHeight).toBeLessThanOrEqual(railStats.clientHeight + 1);

  // Unscoped pages: Appearance, Terminal, Keyboard never show Scope Bar.
  for (const p of ['appearance', 'terminal', 'keys']) {
    await goPage(app, p);
    await expect(scopeBar(app)).toHaveCount(0);
  }
  // Project-only pages: Projects & Team show no Machine trigger.
  for (const p of ['projects', 'team']) {
    await goPage(app, p);
    await expect(machineTrigger(app)).toHaveCount(0);
  }

  // Scoped page General shows Machine trigger when >= 1 paired machine exists.
  await goPage(app, 'general');
  await expect(machineTrigger(app)).toContainText('This Mac');
  await expect(app.locator('[data-setting="keepAwake"]')).not.toBeChecked();

  // Switch to macbook: reads macbook's keep_awake=true, disables startAtLogin & confirmCloseRunning with "This Mac" badge.
  await pickMachine(app, 'macbook');
  await expect(scopeBar(app)).toHaveAttribute('data-machine-scope', 'macbook');
  await expect(app.locator('[data-setting="keepAwake"]')).toBeChecked();
  await expect(app.locator('[data-setting="startAtLogin"]')).toBeDisabled();
  await expect(app.locator('[data-setting="confirmCloseRunning"]')).toBeDisabled();

  // Toggle keepAwake on macbook -> writes via machine_settings to macbook only; zero local writes!
  await app.locator('[data-setting="keepAwake"]').click();
  await expect.poll(() => remoteWrites.length).toBe(1);
  expect(remoteWrites[0].machine).toBe('macbook');
  expect(localWrites).toEqual([]);

  // Git page under remote scope hides native macOS Browse button and shows macbook's worktrees_dir.
  await goPage(app, 'git');
  await expect(app.locator('[data-setting="worktreeRoot"]')).toHaveValue('/srv/macbook/worktrees');
  await expect(app.locator('.git-root').getByRole('button', { name: 'Browse' })).toHaveCount(0);

  // Providers page under remote scope marks window-store defaults as This Mac (disabled) and CodexResets as local-only.
  await goPage(app, 'providers');
  await expect(app.locator('[data-row="newDefaultAgent"] select')).toBeDisabled();
  await app.locator('.settings').getByRole('listbox', { name: 'Agents' }).getByRole('option', { name: 'Codex' }).click();
  await expect(app.locator('#s-codex-resets[data-remote-local-only]')).toBeVisible();

  // Close & reopen Settings: machine scope resets to This Mac!
  await closeSettings(app);
  await openSettings(app);
  await goPage(app, 'general');
  await expect(scopeBar(app)).toHaveAttribute('data-machine-scope', 'this-mac');
  await expect(machineTrigger(app)).toContainText('This Mac');
});

test('M-7: slow read Running pill, version_mismatch read-only, offline, stale reply drop, uncertain + Read again, removed', async ({ app }) => {
  let machines = [...DEFAULT_MACHINES];
  let delayMacbookMs = 1100;
  let failNextWrite = false;
  let macbookKeepAwake = true;
  let writeAttempts = 0;

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const req = msg.request;
      if (req?.op === 'machine_details') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machine_details', local: LOCAL_INFO, machines } } }));
        return;
      }
      if (req?.op === 'machine_settings') {
        const inner = req.inner;
        if (req.machine === 'macbook' && inner?.op === 'quit_settings') {
          if (inner.patch && Object.keys(inner.patch).length > 0) {
            writeAttempts += 1;
            if (failNextWrite) {
              failNextWrite = false;
              ws.send(JSON.stringify({ id: msg.id, response: { Err: 'offline: connection dropped after send' } }));
              return;
            }
            if (inner.patch.keep_awake !== undefined) macbookKeepAwake = inner.patch.keep_awake;
            ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'quit_settings', settings: { lifetime: 'keep_running', start_at_login: false, disable_hook_injection: false, keep_history: true, mask_history: false, keep_awake: macbookKeepAwake, worktrees_dir: '' } } } }));
            return;
          }
          setTimeout(() => {
            ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'quit_settings', settings: { lifetime: 'keep_running', start_at_login: false, disable_hook_injection: false, keep_history: true, mask_history: false, keep_awake: macbookKeepAwake, worktrees_dir: '' } } } }));
          }, delayMacbookMs);
          return;
        }
        if (req.machine === 'studio' && inner?.op === 'quit_settings') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'quit_settings', settings: { lifetime: 'keep_running', start_at_login: false, disable_hook_injection: false, keep_history: true, mask_history: false, keep_awake: false, worktrees_dir: '' } } } }));
          return;
        }
        if (req.machine === 'offline-mac') {
          ws.send(JSON.stringify({ id: msg.id, response: { Err: `offline: ${req.machine} unreachable` } }));
          return;
        }
        if (inner?.op === 'feature_get') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'feature', key: inner.key, value: null } } }));
          return;
        }
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'ack' } } }));
        return;
      }
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });

  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'general');

  // 1. Slow read (>400 ms) shows Running pill, then clears once reply settles.
  await pickMachine(app, 'macbook');
  await expect(scopeBar(app).locator('[data-scope-pill="running"]')).toBeVisible();
  await expect(app.locator('[data-setting="keepAwake"]')).toBeChecked();
  await expect(scopeBar(app).locator('[data-scope-pill="running"]')).toHaveCount(0);

  // 2. Post-send transport error -> uncertain pill + controls disabled + Read again stays uncertain until re-read finishes.
  delayMacbookMs = 0;
  failNextWrite = true;
  await app.locator('[data-setting="keepAwake"]').click();
  await expect(scopeBar(app).locator('[data-scope-pill="uncertain"]')).toBeVisible();
  await expect(app.locator('[data-setting="keepAwake"]')).toBeDisabled();
  // Local-only editor row on General is tagged This Mac and disabled under remote scope (no error).
  await expect(app.locator('[data-row="editorApp"] .sbar-local-tag')).toBeVisible();
  await expect(app.locator('[data-row="editorApp"] select')).toBeDisabled();
  const countBeforeBlocked = writeAttempts;
  // Delay re-read by 450 ms: Read again must keep uncertain active & controls disabled until re-read completes.
  delayMacbookMs = 450;
  await scopeBar(app).locator('[data-scope-reread]').click();
  await expect(scopeBar(app).locator('[data-scope-pill="uncertain"]')).toBeVisible();
  await expect(app.locator('[data-setting="keepAwake"]')).toBeDisabled();
  await expect(scopeBar(app).locator('[data-scope-pill="uncertain"]')).toHaveCount(0);
  await expect(app.locator('[data-setting="keepAwake"]')).toBeEnabled();
  expect(writeAttempts).toBe(countBeforeBlocked);

  // 3. Stale reply drop: trigger slow read on macbook (keep_awake=true), immediately switch to This Mac (keep_awake=false).
  delayMacbookMs = 600;
  await pickMachine(app, 'studio');
  await expect(scopeBar(app).locator('[data-scope-pill="version_mismatch"]')).toBeVisible();
  await expect(app.locator('[data-setting="keepAwake"]')).toBeDisabled();

  await pickMachine(app, 'macbook');
  await pickMachine(app, 'This Mac');
  // Wait longer than macbook's 600 ms delayed reply; This Mac must stay keep_awake=false.
  await app.waitForTimeout(750);
  await expect(scopeBar(app)).toHaveAttribute('data-machine-scope', 'this-mac');
  await expect(app.locator('[data-setting="keepAwake"]')).not.toBeChecked();

  // 4. Offline machine shows offline pill.
  await pickMachine(app, 'offline-mac');
  await expect(scopeBar(app).locator('[data-scope-pill="offline"]')).toBeVisible();

  // 5. Removed environment shows removed pill + Back to This Mac button.
  delayMacbookMs = 0;
  await pickMachine(app, 'macbook');
  machines = machines.filter((m) => m.machine !== 'macbook');
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:machines-changed')));
  await expect(scopeBar(app).locator('[data-scope-pill="removed"]')).toBeVisible();
  await scopeBar(app).getByRole('button', { name: 'Back to This Mac' }).click();
  await expect(scopeBar(app)).toHaveAttribute('data-machine-scope', 'this-mac');
});

test('M-7 unit: CoreClient.forRequests isolates accounts cache and throws ScopedClientError on direct socket ops', async () => {
  const callsA: string[] = [];
  const callsB: string[] = [];
  const clientA = CoreClient.forRequests(async (req) => {
    callsA.push(req.op);
    return { type: 'accounts', accounts: [{ id: 'a1', label: 'A', agent: 'claude', default: true, signed_in: 'yes' }], defaults: {} };
  });
  const clientB = CoreClient.forRequests(async (req) => {
    callsB.push(req.op);
    return { type: 'accounts', accounts: [{ id: 'b1', label: 'B', agent: 'claude', default: true, signed_in: 'yes' }], defaults: {} };
  });

  const [a, b] = await Promise.all([clientA.accounts(), clientB.accounts()]);
  expect(a.accounts[0].id).toBe('a1');
  expect(b.accounts[0].id).toBe('b1');
  expect(callsA).toEqual(['account_list']);
  expect(callsB).toEqual(['account_list']);

  await expect((clientA as unknown as { send: (m: unknown) => Promise<unknown> }).send({ type: 'noop' })).rejects.toThrow(ScopedClientError);
  expect(() => clientA.connect()).toThrow(ScopedClientError);
  expect(() => clientA.watch('s1', () => {})).toThrow(ScopedClientError);
  await expect(clientA.browserAccess('status' as never)).rejects.toThrow(ScopedClientError);
});

test('M-7 unit: createMachineCore AbortSignal drops stale replies, blocks uncertain writes asynchronously, and classifies empty patches as reads', async () => {
  // Empty patch / null fields / empty features object are reads, matching Rust check_quit_patch.
  expect(isMutatingSettingsRequest({ op: 'quit_settings', patch: {} })).toBe(false);
  expect(isMutatingSettingsRequest({ op: 'quit_settings', patch: { keep_awake: null, features: {} } })).toBe(false);
  expect(isMutatingSettingsRequest({ op: 'quit_settings', patch: { keep_awake: true } })).toBe(true);

  let wireCalls = 0;
  let releaseDelayed: () => void = () => {};
  let uncertain = false;
  let readOnly = false;

  const base = CoreClient.forRequests(async (req) => {
    wireCalls += 1;
    const inner = req.inner as { op: string; patch?: { keep_awake?: boolean } };
    if (inner.patch?.keep_awake === true) {
      throw new CoreRefusal('offline: connection dropped after send');
    }
    if (inner.patch?.keep_awake === false) {
      throw new CoreRefusal('offline: machine alias "ghost" is not paired');
    }
    await new Promise<void>((resolve) => {
      releaseDelayed = resolve;
    });
    return { type: 'quit_settings', settings: { keep_awake: true } };
  });

  // 1. AbortSignal drops stale reply independently of any React unmount.
  const ctrl = new AbortController();
  const mc = createMachineCore(base, 'macbook', ctrl.signal, {
    isReadOnly: () => readOnly,
    isUncertain: () => uncertain,
    onUncertain: () => {
      uncertain = true;
    },
  });
  const inflight = mc.request({ op: 'quit_settings', patch: {} });
  ctrl.abort();
  releaseDelayed();
  await expect(inflight).rejects.toThrow(ScopeCancelledError);

  // 2. Post-send drop enters uncertain; subsequent writes reject before wire even after async settle.
  const ctrl2 = new AbortController();
  const mc2 = createMachineCore(base, 'macbook', ctrl2.signal, {
    isReadOnly: () => readOnly,
    isUncertain: () => uncertain,
    onUncertain: () => {
      uncertain = true;
    },
  });
  // Pre-send refusal ("not paired") must NOT set uncertain.
  await expect(mc2.request({ op: 'quit_settings', patch: { keep_awake: false } })).rejects.toThrow(CoreRefusal);
  expect(uncertain).toBe(false);

  // Post-send drop sets uncertain.
  await expect(mc2.request({ op: 'quit_settings', patch: { keep_awake: true } })).rejects.toThrow(CoreRefusal);
  expect(uncertain).toBe(true);

  const callsWhenUncertain = wireCalls;
  await expect(mc2.request({ op: 'quit_settings', patch: { keep_awake: true } })).rejects.toThrow(CoreRefusal);
  await new Promise((r) => setTimeout(r, 20));
  expect(wireCalls).toBe(callsWhenUncertain);

  // Flipping readOnly getter dynamically blocks writes without recreating/aborting mc2.
  uncertain = false;
  readOnly = true;
  await expect(mc2.request({ op: 'quit_settings', patch: { keep_awake: true } })).rejects.toThrow(CoreRefusal);
  expect(wireCalls).toBe(callsWhenUncertain);
});
