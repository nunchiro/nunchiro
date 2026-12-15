// DF-05, DF-06, DF-07: Remote Settings scope isolation regressions (Providers, Extensions, Git, General).
import type { Page } from '@playwright/test';
import { CoreClient } from '../src/api';
import { checkOwn, getOwnChecks, LOCAL_SCOPE, resetOwnChecks } from '../src/settings/accounts/ownCheck';
import { createMachineCore } from '../src/settings/shell/machineCore';
import { expect, openWindow, stripOnTop, test } from './fixtures';
import { openSettings } from './settings-modal';
import { extTab, goPage } from './settings-nav';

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

const MACBOOK = {
  machine: 'macbook',
  host: 'macbook.local',
  user: 'me',
  port: 22,
  keys: [],
  fingerprint: null,
  role_note: 'Worker Mac',
  max_workers: 4,
  active_workers: 0,
  channel: { state: 'up', since_ms: 1_700_000_000_000, remote_version: '0.1.101', remote_protocol: 2, local_protocol: 2 },
};

const LOCAL_INFO = { label: 'This Mac', role_note: 'Coordinator', max_workers: 2, active_workers: 0 };

test('DF-05 unit: ownCheck isolates cached checks between This Mac and remote machine within 60 s', async () => {
  resetOwnChecks();
  let localCalls = 0;
  let remoteCalls = 0;

  const localCore = CoreClient.forRequests(async (req) => {
    if (req.op === 'account_check') {
      localCalls += 1;
      return {
        type: 'account_check',
        account: { id: 'default', label: 'Default', agent: 'claude', default: true, signed_in: 'yes', plan: 'max', folder: '/tmp/local/.claude' },
      };
    }
    if (req.op === 'machine_settings') {
      const inner = req.inner as { op: string };
      if (inner.op === 'account_check') {
        remoteCalls += 1;
        return {
          type: 'account_check',
          account: { id: 'default', label: 'Default', agent: 'claude', default: true, signed_in: 'no', folder: '/tmp/remote/.claude' },
        };
      }
    }
    return { type: 'ack' };
  });

  const ctrl = new AbortController();
  const remoteCore = createMachineCore(localCore, 'macbook', ctrl.signal);

  const localResult = await checkOwn(localCore, 'claude');
  expect(localResult?.signed_in).toBe('yes');
  expect(localCalls).toBe(1);

  // Within FRESH_MS (60 s), checking remote machine must NOT return This Mac's cached account.
  const remoteResult = await checkOwn(remoteCore, 'claude');
  expect(remoteCalls).toBe(1);
  expect(remoteResult?.signed_in).toBe('no');
  expect(remoteResult?.folder).toBe('/tmp/remote/.claude');
  expect(getOwnChecks(LOCAL_SCOPE).claude?.account?.signed_in).toBe('yes');
  expect(getOwnChecks('macbook').claude?.account?.signed_in).toBe('no');

  // Re-checking local within FRESH_MS must still return This Mac's 'yes', not remote's 'no'.
  const localAgain = await checkOwn(localCore, 'claude');
  expect(localAgain?.signed_in).toBe('yes');
  expect(localAgain?.plan).toBe('max');
  expect(localCalls).toBe(1);

  // A paired machine literally named 'local' must not collide with This Mac's cache.
  const namedLocalCore = createMachineCore(localCore, 'local', ctrl.signal);
  const namedLocalResult = await checkOwn(namedLocalCore, 'claude');
  expect(remoteCalls).toBe(2);
  expect(namedLocalResult?.signed_in).toBe('no');
  expect(getOwnChecks(LOCAL_SCOPE).claude?.account?.signed_in).toBe('yes');
  expect(getOwnChecks('local').claude?.account?.signed_in).toBe('no');
});

test('DF-05 unit: returning to a remote scope starts a fresh check instead of joining an aborted in-flight promise', async () => {
  resetOwnChecks();
  type Deferred = { resolve: (v: unknown) => void; promise: Promise<unknown> };
  const defer = (): Deferred => {
    let resolve!: (v: unknown) => void;
    const promise = new Promise<unknown>((r) => {
      resolve = r;
    });
    return { resolve, promise };
  };

  const pending: Deferred[] = [];
  const baseCore = CoreClient.forRequests((req) => {
    if (req.op === 'machine_settings' && (req.inner as { op?: string })?.op === 'account_check') {
      const d = defer();
      pending.push(d);
      return d.promise;
    }
    return Promise.resolve({ type: 'ack' });
  });

  // Order 1: core1 aborted mid-flight, core2 starts, core1 settles with ScopeCancelledError BEFORE core2 resolves.
  const ctrl1 = new AbortController();
  const core1 = createMachineCore(baseCore, 'macbook', ctrl1.signal);
  const p1 = checkOwn(core1, 'claude').catch((e) => e);
  expect(pending).toHaveLength(1);

  ctrl1.abort();

  const ctrl2 = new AbortController();
  const core2 = createMachineCore(baseCore, 'macbook', ctrl2.signal);
  const p2 = checkOwn(core2, 'claude');
  expect(pending).toHaveLength(2);

  // core1's WS reply lands first -> machineCore rejects with ScopeCancelledError; must NOT disturb core2's running state.
  pending[0].resolve({
    type: 'account_check',
    account: { id: 'default', label: 'Default', agent: 'claude', default: true, signed_in: 'no', folder: '/tmp/remote/.claude' },
  });
  await p1;
  expect(getOwnChecks('macbook').claude?.running).toBe(true);

  // core2 resolves with signed_in: 'yes'.
  pending[1].resolve({
    type: 'account_check',
    account: { id: 'default', label: 'Default', agent: 'claude', default: true, signed_in: 'yes', plan: 'max', folder: '/tmp/remote/.claude' },
  });
  const res2 = await p2;
  expect(res2?.signed_in).toBe('yes');
  expect(getOwnChecks('macbook').claude?.account?.signed_in).toBe('yes');
  expect(getOwnChecks('macbook').claude?.done).toBe(true);
  expect(getOwnChecks('macbook').claude?.running).toBe(false);

  // Order 2: core3 aborted mid-flight, core4 finishes FIRST, then core3 settles late; core4's result must NOT be overwritten.
  resetOwnChecks();
  pending.length = 0;
  const ctrl3 = new AbortController();
  const core3 = createMachineCore(baseCore, 'macbook', ctrl3.signal);
  const p3 = checkOwn(core3, 'claude').catch((e) => e);
  expect(pending).toHaveLength(1);

  ctrl3.abort();

  const ctrl4 = new AbortController();
  const core4 = createMachineCore(baseCore, 'macbook', ctrl4.signal);
  const p4 = checkOwn(core4, 'claude');
  expect(pending).toHaveLength(2);

  pending[1].resolve({
    type: 'account_check',
    account: { id: 'default', label: 'Default', agent: 'claude', default: true, signed_in: 'yes', plan: 'pro', folder: '/tmp/remote/.claude' },
  });
  const res4 = await p4;
  expect(res4?.signed_in).toBe('yes');

  pending[0].resolve({
    type: 'account_check',
    account: { id: 'default', label: 'Default', agent: 'claude', default: true, signed_in: 'no', folder: '/tmp/remote/.claude' },
  });
  await p3;

  expect(getOwnChecks('macbook').claude?.account?.signed_in).toBe('yes');
  expect(getOwnChecks('macbook').claude?.account?.plan).toBe('pro');
  expect(getOwnChecks('macbook').claude?.done).toBe(true);
  expect(getOwnChecks('macbook').claude?.running).toBe(false);
});

test('DF-05 UI: Providers isolates ownCheck cache and live sessions across This Mac -> macbook switch', async ({ app, core }) => {
  const alpha = core.project('alpha');
  let remoteAccountChecks = 0;

  const localAccount = { id: 'default', label: 'Default', agent: 'claude', default: true, signed_in: 'yes', plan: 'max', folder: '/tmp/local/.claude', session_default: true };
  const remoteAccount = { id: 'default', label: 'Default', agent: 'claude', default: true, signed_in: 'no', folder: '/tmp/remote/.claude', session_default: true };

  // Inject one live local Claude session with completed turn (provesSignedIn on This Mac, must NOT leak to macbook).
  const fakeLocalSession = {
    id: 'local-claude-1',
    kind: 'claude',
    project: alpha,
    cwd: alpha,
    label: 'Local Claude',
    state: 'running',
    agent_version: '1.0.0',
    untested: false,
    pid: 12345,
    attention: { working: false, waiting: false, stale: false, failed: false, last_activity: Date.now() },
    completion_seq: 2,
    pending: [],
  };

  const wsState: {
    injectSession: boolean;
    lastSnapshotFrame: { sessions: unknown[]; [k: string]: unknown } | null;
    clientWs: { send: (data: string) => void } | null;
  } = { injectSession: false, lastSnapshotFrame: null, clientWs: null };

  await app.routeWebSocket(/\/ws$/, (ws) => {
    wsState.clientWs = ws;
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const req = msg.request;
      if (req?.op === 'machine_details') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machine_details', local: LOCAL_INFO, machines: [MACBOOK] } } }));
        return;
      }
      if (req?.op === 'account_list') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'accounts', accounts: [localAccount], defaults: {} } } }));
        return;
      }
      if (req?.op === 'account_check') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'account_check', account: localAccount } } }));
        return;
      }
      if (req?.op === 'acp_agents') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: { Ok: { type: 'acp_agents', terminal: [{ agent: 'claude', found: true, version: '1.0.0', sessions: 1 }], acp: [], file: '' } },
          }),
        );
        return;
      }
      if (req?.op === 'machine_settings' && req.machine === 'macbook') {
        const inner = req.inner;
        if (inner?.op === 'account_list') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'accounts', accounts: [remoteAccount], defaults: {} } } }));
          return;
        }
        if (inner?.op === 'account_check') {
          remoteAccountChecks += 1;
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'account_check', account: remoteAccount } } }));
          return;
        }
        if (inner?.op === 'acp_agents') {
          ws.send(
            JSON.stringify({
              id: msg.id,
              response: { Ok: { type: 'acp_agents', terminal: [{ agent: 'claude', found: true, version: '1.0.0', sessions: 0 }], acp: [], file: '' } },
            }),
          );
          return;
        }
        if (inner?.op === 'agent_permission_get') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'agent_permission', claude: 'ask', codex: 'ask' } } }));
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
    server.onMessage((raw) => {
      if (typeof raw === 'string') {
        try {
          const frame = JSON.parse(raw);
          if (frame?.event === 'snapshot' && Array.isArray(frame.sessions)) {
            wsState.lastSnapshotFrame = frame;
            if (wsState.injectSession) {
              ws.send(JSON.stringify({ ...frame, sessions: [...frame.sessions, fakeLocalSession] }));
              return;
            }
          }
          if (wsState.injectSession && frame?.response?.Ok?.type === 'snapshot' && Array.isArray(frame.response.Ok.sessions)) {
            frame.response.Ok.sessions = [...frame.response.Ok.sessions, fakeLocalSession];
            ws.send(JSON.stringify(frame));
            return;
          }
        } catch {
          // forward non-JSON frames unchanged
        }
      }
      ws.send(raw);
    });
  });

  await openWindow(app);
  wsState.injectSession = true;
  if (wsState.lastSnapshotFrame && wsState.clientWs) {
    wsState.clientWs.send(
      JSON.stringify({ ...wsState.lastSnapshotFrame, sessions: [...wsState.lastSnapshotFrame.sessions, fakeLocalSession] }),
    );
  }
  await openSettings(app);
  await goPage(app, 'providers');

  const claudeRow = app.locator('.settings .acct-card[data-agent-name="Claude"][data-account="default"]');
  await expect(claudeRow).toBeVisible();
  await expect(claudeRow.locator('.acct-signed')).toHaveAttribute('data-signed', 'yes');
  await expect(claudeRow).toContainText('1 session');

  // Switch scope to macbook within 60 s: must probe macbook, show signed out and 0 sessions, no Max plan.
  await pickMachine(app, 'macbook');
  await expect.poll(() => remoteAccountChecks).toBeGreaterThanOrEqual(1);
  await expect(claudeRow.locator('.acct-signed')).toHaveAttribute('data-signed', 'no');
  await expect(claudeRow).toContainText('0 sessions');
  await expect(claudeRow).not.toContainText('Max');
});

test('DF-05 UI: viewing signed-in remote provider does not mutate local onboarding.provider_ready', async ({ app }) => {
  const localAccount = { id: 'default', label: 'Default', agent: 'claude', default: true, signed_in: 'no', folder: '/tmp/local/.claude', session_default: true };
  const remoteAccount = { id: 'default', label: 'Default', agent: 'claude', default: true, signed_in: 'yes', plan: 'max', folder: '/tmp/remote/.claude', session_default: true };

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const req = msg.request;
      if (req?.op === 'machine_details') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machine_details', local: LOCAL_INFO, machines: [MACBOOK] } } }));
        return;
      }
      if (req?.op === 'account_list') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'accounts', accounts: [localAccount], defaults: {} } } }));
        return;
      }
      if (req?.op === 'account_check') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'account_check', account: localAccount } } }));
        return;
      }
      if (req?.op === 'acp_agents') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'acp_agents', terminal: [{ agent: 'claude', found: true, version: '1.0.0', sessions: 0 }], acp: [], file: '' } } }));
        return;
      }
      if (req?.op === 'machine_settings' && req.machine === 'macbook') {
        const inner = req.inner;
        if (inner?.op === 'account_list') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'accounts', accounts: [remoteAccount], defaults: {} } } }));
          return;
        }
        if (inner?.op === 'account_check') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'account_check', account: remoteAccount } } }));
          return;
        }
        if (inner?.op === 'acp_agents') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'acp_agents', terminal: [{ agent: 'claude', found: true, version: '1.0.0', sessions: 0 }], acp: [], file: '' } } }));
          return;
        }
        if (inner?.op === 'agent_permission_get') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'agent_permission', claude: 'ask', codex: 'ask' } } }));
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
  await pickMachine(app, 'macbook');
  await goPage(app, 'providers');

  const claudeRow = app.locator('.settings .acct-card[data-agent-name="Claude"][data-account="default"]');
  await expect(claudeRow.locator('.acct-signed')).toHaveAttribute('data-signed', 'yes');

  const providerReady = await app.evaluate(() => {
    const raw = localStorage.getItem('nunchiro.settings.v1');
    if (!raw) return false;
    const parsed = JSON.parse(raw) as { features?: Record<string, unknown> };
    return parsed.features?.['onboarding.provider_ready'] === true;
  });
  expect(providerReady).toBe(false);
});

test('DF-06 UI: Extensions sends zero widget_list RPCs and disables/read-onlys local controls in remote scope', async ({ app }) => {
  const remoteOps: string[] = [];

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const req = msg.request;
      if (req?.op === 'machine_details') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machine_details', local: LOCAL_INFO, machines: [MACBOOK] } } }));
        return;
      }
      if (req?.op === 'extensions_list') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'extensions',
                dir: '/tmp/local/extensions',
                items: [
                  { id: 'nunchiro', name: 'Nunchiro', kind: 'skill', source: 'default', files: 1 },
                  { id: 'custom:my-skill', name: 'my-skill', kind: 'skill', source: 'custom', description: 'Local custom skill', files: 1 },
                ],
                mcp: [],
                own: [],
              },
            },
          }),
        );
        return;
      }
      if (req?.op === 'extensions_item_files') {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: { Ok: { type: 'extensions_item_files', id: req.id, editable: true, files: [{ path: 'SKILL.md', bytes: 18 }], more: false } },
          }),
        );
        return;
      }
      if (req?.op === 'extensions_item_read') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'extensions_item_read', text: '# Local skill\n' } } }));
        return;
      }
      if (req?.op === 'machine_settings' && req.machine === 'macbook') {
        const inner = req.inner;
        remoteOps.push(inner?.op ?? '');
        if (inner?.op === 'widget_list' || inner?.op === 'extensions_skill_new' || inner?.op === 'extensions_item_save') {
          ws.send(JSON.stringify({ id: msg.id, response: { Err: 'operation is local-only and cannot run through machine settings' } }));
          return;
        }
        if (inner?.op === 'quit_settings') {
          ws.send(
            JSON.stringify({
              id: msg.id,
              response: {
                Ok: {
                  type: 'quit_settings',
                  settings: { disable_hook_injection: false, orchestration: { enabled: true }, orchestration_override: '/srv/macbook/override' },
                },
              },
            }),
          );
          return;
        }
        if (inner?.op === 'feature_get') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'feature', key: inner.key, value: ['nunchiro'] } } }));
          return;
        }
        if (inner?.op === 'extensions_list') {
          ws.send(
            JSON.stringify({
              id: msg.id,
              response: {
                Ok: {
                  type: 'extensions',
                  dir: '/srv/macbook/extensions',
                  items: [
                    { id: 'nunchiro', name: 'Nunchiro', kind: 'skill', source: 'default', files: 1 },
                    { id: 'custom:my-skill', name: 'my-skill', kind: 'skill', source: 'custom', description: 'Remote custom skill', files: 1 },
                  ],
                  mcp: [],
                  own: [],
                },
              },
            }),
          );
          return;
        }
        if (inner?.op === 'extensions_item_files') {
          ws.send(
            JSON.stringify({
              id: msg.id,
              response: { Ok: { type: 'extensions_item_files', id: inner.id, editable: true, files: [{ path: 'SKILL.md', bytes: 20 }], more: false } },
            }),
          );
          return;
        }
        if (inner?.op === 'extensions_item_read') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'extensions_item_read', text: '# Remote skill\n' } } }));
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
  await goPage(app, 'extensions');

  // Seed a local unsaved draft in module-level `kept` for the same item id before switching to macbook.
  const skillsSection = app.locator('.settings section[aria-labelledby="h-ext-skills"]');
  const localRow = skillsSection.locator('[data-row="ext:custom:my-skill"]');
  await expect(localRow).toBeVisible();
  await localRow.getByRole('button', { name: 'Edit the files of my-skill' }).click();
  const localTextarea = skillsSection.locator('[data-files="custom:my-skill"] textarea');
  await expect(localTextarea).toHaveValue('# Local skill\n');
  await localTextarea.fill('# Local unsaved draft\n');
  await expect(localTextarea).toHaveValue('# Local unsaved draft\n');

  await pickMachine(app, 'macbook');

  await expect(skillsSection.locator('[data-row="ext:custom:my-skill"]')).toBeVisible();

  // Wait > 3x widget_list POLL_MS (500 ms) and assert ZERO widget_list RPCs went through scopedCore.
  await app.waitForTimeout(1600);
  expect(remoteOps.filter((op) => op === 'widget_list')).toEqual([]);

  // New skill, New hook, and Show folder buttons must be disabled in remote scope.
  await expect(skillsSection.getByRole('button', { name: 'New skill' })).toBeDisabled();
  await expect(skillsSection.getByRole('button', { name: 'Show the extensions folder' })).toBeDisabled();
  await extTab(app, 'Hooks');
  await expect(app.locator('.settings section[aria-labelledby="h-ext-hooks"]').getByRole('button', { name: 'New hook' })).toBeDisabled();
  await extTab(app, 'Skills');

  // Custom remote skill opens in read-only View mode with no Save button and readonly textarea.
  const customRow = skillsSection.locator('[data-row="ext:custom:my-skill"]');
  const viewBtn = customRow.getByRole('button', { name: 'View the files of my-skill' });
  await expect(viewBtn).toBeVisible();
  await expect(viewBtn).toHaveText('View');
  await viewBtn.click();

  const filesBox = skillsSection.locator('[data-files="custom:my-skill"]');
  const textarea = filesBox.locator('textarea');
  await expect(textarea).toHaveValue('# Remote skill\n');
  await expect(textarea).toHaveAttribute('readonly', '');
  await expect(filesBox.getByRole('button', { name: 'Save' })).toHaveCount(0);

  // Cmd+S / Ctrl+S inside textarea must not send extensions_item_save.
  await textarea.focus();
  await app.keyboard.press('Meta+s');
  await app.keyboard.press('Control+s');
  expect(remoteOps.filter((op) => op === 'extensions_item_save')).toEqual([]);
});

test('DF-07 UI: Git LivePrStatus omits Sign in, General Start at login reads localCore, and Language shows This Mac chip', async ({ app }) => {
  const remoteGitProviderCalls: unknown[] = [];

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      const req = msg.request;
      if (req?.op === 'machine_details') {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'machine_details', local: LOCAL_INFO, machines: [MACBOOK] } } }));
        return;
      }
      // Local This Mac has start_at_login: true, keep_awake: false.
      if (req?.op === 'quit_settings' && !req.patch) {
        ws.send(
          JSON.stringify({
            id: msg.id,
            response: {
              Ok: {
                type: 'quit_settings',
                settings: {
                  lifetime: 'keep_running',
                  start_at_login: true,
                  disable_hook_injection: false,
                  keep_history: true,
                  mask_history: false,
                  keep_awake: false,
                },
              },
            },
          }),
        );
        return;
      }
      if (req?.op === 'machine_settings' && req.machine === 'macbook') {
        const inner = req.inner;
        // Remote macbook has start_at_login: false, keep_awake: true.
        if (inner?.op === 'quit_settings') {
          ws.send(
            JSON.stringify({
              id: msg.id,
              response: {
                Ok: {
                  type: 'quit_settings',
                  settings: {
                    lifetime: 'end_with_app',
                    start_at_login: false,
                    disable_hook_injection: false,
                    keep_history: true,
                    mask_history: false,
                    keep_awake: true,
                    worktrees_dir: '/srv/macbook/worktrees',
                  },
                },
              },
            }),
          );
          return;
        }
        if (inner?.op === 'git_providers') {
          remoteGitProviderCalls.push(inner);
          if (inner.login || inner.logout) {
            ws.send(JSON.stringify({ id: msg.id, response: { Err: 'operation is local-only and cannot run through machine settings' } }));
            return;
          }
          ws.send(
            JSON.stringify({
              id: msg.id,
              response: {
                Ok: {
                  type: 'git_providers',
                  providers: [{ id: 'github', installed: true, version: '2.60.0', state: 'signed_out', account: null, hosts: [] }],
                },
              },
            }),
          );
          return;
        }
        if (inner?.op === 'pr_live') {
          ws.send(JSON.stringify({ id: msg.id, response: { Ok: { type: 'pr_live', on: false, offered: false, watched: false, live: null, hint: null } } }));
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
  await pickMachine(app, 'macbook');

  // General: keepAwake reflects remote (true), while Start at login (This Mac chip, disabled) reflects localCore (true, NOT remote's false).
  await expect(app.locator('[data-setting="keepAwake"]')).toBeChecked();
  const startAtLoginRow = app.locator('.settings .srow').filter({ has: app.locator('[data-setting="startAtLogin"]') });
  await expect(startAtLoginRow.locator('.sbar-local-tag')).toHaveText('This Mac');
  await expect(app.locator('[data-setting="startAtLogin"]')).toBeDisabled();
  await expect(app.locator('[data-setting="startAtLogin"]')).toBeChecked();

  // General: Language row shows This Mac chip while remaining enabled.
  const languageRow = app.locator('.settings .srow').filter({ has: app.locator('[data-setting="language"]') });
  await expect(languageRow.locator('.sbar-local-tag')).toHaveText('This Mac');
  await expect(app.locator('[data-setting="language"]')).toBeEnabled();

  // Git: Live PR status shows gh signed-out reason, with NO Sign in fix button.
  await goPage(app, 'git');
  const livePrRow = app.locator('.settings [data-row="livePrStatus"]');
  await expect(livePrRow.locator('#why-live-pr')).toBeVisible();
  await expect(livePrRow.locator('.swhy-fix')).toHaveCount(0);
  await expect(app.locator('.settings [data-provider="github"]').getByRole('button', { name: 'Sign in' })).toBeDisabled();
  expect(remoteGitProviderCalls.filter((c) => !!(c as { login?: string }).login)).toEqual([]);
});
