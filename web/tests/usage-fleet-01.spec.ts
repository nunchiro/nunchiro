// Multi-machine Usage aggregation (All machines / This Mac / <peer>), offline last-known snapshot cache with
// honest freshness cues, and account-scoped Limits deduplication across Claude, Codex, and Antigravity.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import type { AgyLimits } from '../src/api';
import type { AccountUsage, Detail } from '../src/usage/UsageDetail';
import { expect, openWindow, test } from './fixtures';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

type MockPeer = {
  machine: string;
  online: boolean;
  access?: string;
  detail?: Detail | null;
  rows?: AccountUsage[];
  agyLimits?: AgyLimits | null;
  failUsage?: boolean;
  delayMs?: number;
};

function writeJsonl(file: string, lines: unknown[]) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, lines.map((l) => JSON.stringify(l)).join('\n') + '\n', { mode: 0o600 });
}

async function openUsage(app: Page) {
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'usage');
  const root = app.locator('#s-usage');
  await expect(root).toBeVisible();
  await root.locator('[data-mode="cost"]').click(); // the page opens on Limits
  return root;
}

function makeBucketSeries(todayDay: number, todayStart: number, cTok: number, cCost: number, xTok: number, xCost: number, aTok: number, aCost: number) {
  return [
    {
      start: todayStart - 86_400,
      span_secs: 86_400,
      day: todayDay - 1,
      span_days: 1,
      claude: { tokens: 0, cost_micro: 0 },
      codex: { tokens: 0, cost_micro: 0 },
      antigravity: { tokens: 0, cost_micro: 0 },
    },
    {
      start: todayStart,
      span_secs: 86_400,
      day: todayDay,
      span_days: 1,
      claude: { tokens: cTok, cost_micro: cCost },
      codex: { tokens: xTok, cost_micro: xCost },
      antigravity: { tokens: aTok, cost_micro: aCost },
    },
  ];
}

function makeAccountRow(overrides: Partial<AccountUsage>): AccountUsage {
  return {
    agent: 'claude',
    id: 'own',
    today: 10_000,
    week: 50_000,
    partial: false,
    last_24h: { tokens: 10_000, cost_micro: 100_000, unpriced: 0 },
    last_7d: { tokens: 50_000, cost_micro: 500_000, unpriced: 0 },
    ...overrides,
  };
}

async function routeFleetUsage(
  app: Page,
  peers: MockPeer[],
  localOverride?: {
    detail?: Detail;
    rows?: AccountUsage[];
    agyLimits?: AgyLimits | null;
  },
) {
  const remoteCalls: { machine: string; op: string; refresh?: boolean }[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const reply = (id: number, response: unknown) => ws.send(JSON.stringify({ id, response }));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as {
        id: number;
        request?: { op: string; machine?: string; request?: { op: string; refresh?: boolean } };
      };
      const r = msg.request;
      if (r?.op === 'machine_status') {
        reply(msg.id, {
          Ok: {
            type: 'machines',
            machines: peers.map((p) => ({
              machine: p.machine,
              status: p.online ? 'ready' : 'offline',
              channel: { state: p.online ? 'up' : 'down', since_ms: 0, local_protocol: 2 },
              access: p.access ?? 'auto',
              projects: {},
            })),
          },
        });
        return;
      }
      if (r?.op === 'usage_detail' && localOverride?.detail) {
        reply(msg.id, { Ok: { type: 'usage_detail', detail: localOverride.detail } });
        return;
      }
      if (r?.op === 'account_usage' && (localOverride?.rows || localOverride?.agyLimits !== undefined)) {
        reply(msg.id, {
          Ok: {
            type: 'account_usage',
            rows: localOverride.rows ?? [],
            ...(localOverride.agyLimits ? { agy_limits: localOverride.agyLimits } : {}),
          },
        });
        return;
      }
      if (r?.op === 'remote' && r.machine && r.request) {
        const peer = peers.find((p) => p.machine === r.machine);
        if (peer && (r.request.op === 'usage_detail' || r.request.op === 'account_usage')) {
          remoteCalls.push({ machine: r.machine, op: r.request.op, refresh: r.request.refresh });
          const sendReply = () => {
            if (!peer.online || peer.failUsage) {
              reply(msg.id, { Err: 'offline: machine unreachable' });
              return;
            }
            if (r.request!.op === 'usage_detail' && peer.detail) {
              reply(msg.id, { Ok: { type: 'usage_detail', detail: peer.detail } });
              return;
            }
            if (r.request!.op === 'account_usage') {
              reply(msg.id, {
                Ok: {
                  type: 'account_usage',
                  rows: peer.rows ?? [],
                  ...(peer.agyLimits ? { agy_limits: peer.agyLimits } : {}),
                },
              });
              return;
            }
          };
          if (peer.delayMs && peer.delayMs > 0) {
            setTimeout(sendReply, peer.delayMs);
            return;
          }
          sendReply();
          return;
        }
      }
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
  return remoteCalls;
}

test('solo_mac_shows_no_machine_selector', async ({ app, core }) => {
  const demo = core.project('solo-usage');
  const nowSec = Math.floor(Date.now() / 1000);
  writeJsonl(path.join(core.home, 'usage/acp.jsonl'), [
    {
      ts: nowSec - 600,
      provider: 'antigravity',
      model: 'gemini-2.5-pro',
      project: demo,
      session: 'solo-s1',
      input: 100_000,
      output: 20_000,
      cache_read: 0,
      cache_write: 0,
      thinking: 0,
    },
  ]);
  core.shell(demo, 'alpha');

  const root = await openUsage(app);
  await expect(root.locator('[data-spot="antigravity"] .u5-prov-num')).toContainText('$0.33');
  await expect(root.locator('[data-usage-machine-select]')).toHaveCount(0);
  await expect(root.locator('[data-fleet-freshness]')).toHaveCount(0);
});

test('multi_machine_merges_totals_providers_models_projects_and_switches_scopes_cleanly', async ({ app, core }) => {
  const demo = core.project('nunchiro');
  core.shell(demo, 'alpha');

  const todayDay = Math.floor(Date.now() / 86_400_000);
  const todayStart = todayDay * 86_400;

  const localDetail: Detail = {
    days: 30,
    total: { tokens: 150_000, parts: [80_000, 30_000, 10_000, 30_000], cost_micro: 2_000_000, cache_saved_micro: 200_000, unpriced: 0, turns: 10 },
    active_days: 1,
    first_day: todayDay - 1,
    daily: [0, 150_000],
    hours: [],
    series: makeBucketSeries(todayDay, todayStart, 100_000, 1_500_000, 0, 0, 50_000, 500_000),
    agents: [
      { key: 'claude', tokens: 100_000, parts: [50_000, 20_000, 10_000, 20_000], cost_micro: 1_500_000, cache_saved_micro: 150_000, unpriced: 0, turns: 6, sessions: 2 },
      { key: 'antigravity', tokens: 50_000, parts: [30_000, 10_000, 0, 10_000], cost_micro: 500_000, cache_saved_micro: 50_000, unpriced: 0, turns: 4, sessions: 1 },
    ],
    models: [
      { key: 'claude-opus-5-5', provider: 'claude', agent: 'claude', tokens: 100_000, parts: [50_000, 20_000, 10_000, 20_000], cost_micro: 1_500_000, unpriced: 0, turns: 6, sessions: 2 },
      { key: 'claude-opus-5-5', provider: 'antigravity', tokens: 50_000, parts: [30_000, 10_000, 0, 10_000], cost_micro: 500_000, unpriced: 0, turns: 4, sessions: 1 },
    ],
    folders: [
      {
        key: demo,
        tokens: 150_000,
        parts: [80_000, 30_000, 10_000, 30_000],
        cost_micro: 2_000_000,
        unpriced: 0,
        turns: 10,
        sessions: 3,
        by_provider: {
          claude: { tokens: 100_000, cost_micro: 1_500_000 },
          codex: { tokens: 0, cost_micro: 0 },
          antigravity: { tokens: 50_000, cost_micro: 500_000 },
        },
      },
    ],
    sessions: [],
    partial: false,
  };

  const macbookDetail: Detail = {
    days: 30,
    total: { tokens: 100_000, parts: [60_000, 20_000, 0, 20_000], cost_micro: 1_000_000, cache_saved_micro: 100_000, unpriced: 0, turns: 5 },
    active_days: 1,
    first_day: todayDay - 1,
    daily: [0, 100_000],
    hours: [],
    series: makeBucketSeries(todayDay, todayStart, 40_000, 600_000, 60_000, 400_000, 0, 0),
    agents: [
      { key: 'claude', tokens: 40_000, parts: [20_000, 10_000, 0, 10_000], cost_micro: 600_000, cache_saved_micro: 50_000, unpriced: 0, turns: 2, sessions: 1 },
      { key: 'codex', tokens: 60_000, parts: [40_000, 10_000, 0, 10_000], cost_micro: 400_000, cache_saved_micro: 50_000, unpriced: 0, turns: 3, sessions: 2 },
    ],
    models: [
      { key: 'claude-opus-5-5', provider: 'claude', agent: 'claude', tokens: 40_000, parts: [20_000, 10_000, 0, 10_000], cost_micro: 600_000, unpriced: 0, turns: 2, sessions: 1 },
      { key: 'gpt-5', provider: 'codex', agent: 'codex', tokens: 60_000, parts: [40_000, 10_000, 0, 10_000], cost_micro: 400_000, unpriced: 0, turns: 3, sessions: 2 },
    ],
    folders: [
      {
        key: '/Users/alice/nunchiro', // personal-data-ok
        tokens: 100_000,
        parts: [60_000, 20_000, 0, 20_000],
        cost_micro: 1_000_000,
        unpriced: 0,
        turns: 5,
        sessions: 3,
        by_provider: {
          claude: { tokens: 40_000, cost_micro: 600_000 },
          codex: { tokens: 60_000, cost_micro: 400_000 },
          antigravity: { tokens: 0, cost_micro: 0 },
        },
      },
    ],
    sessions: [],
    partial: false,
  };

  const vpsDetail: Detail = {
    days: 30,
    total: { tokens: 50_000, parts: [30_000, 10_000, 0, 10_000], cost_micro: 500_000, cache_saved_micro: 0, unpriced: 0, turns: 3 },
    active_days: 1,
    first_day: todayDay - 1,
    daily: [0, 50_000],
    hours: [],
    series: makeBucketSeries(todayDay, todayStart, 0, 0, 0, 0, 50_000, 500_000),
    agents: [
      { key: 'antigravity', tokens: 50_000, parts: [30_000, 10_000, 0, 10_000], cost_micro: 500_000, cache_saved_micro: 0, unpriced: 0, turns: 3, sessions: 1 },
    ],
    models: [
      { key: 'gpt-5', provider: 'antigravity', tokens: 50_000, parts: [30_000, 10_000, 0, 10_000], cost_micro: 500_000, unpriced: 0, turns: 3, sessions: 1 },
    ],
    folders: [
      {
        key: '/home/user/worker-api', // personal-data-ok
        tokens: 50_000,
        parts: [30_000, 10_000, 0, 10_000],
        cost_micro: 500_000,
        unpriced: 0,
        turns: 3,
        sessions: 1,
        by_provider: {
          claude: { tokens: 0, cost_micro: 0 },
          codex: { tokens: 0, cost_micro: 0 },
          antigravity: { tokens: 50_000, cost_micro: 500_000 },
        },
      },
    ],
    sessions: [],
    partial: false,
  };

  await routeFleetUsage(
    app,
    [
      { machine: 'macbook-pro', online: true, access: 'auto', detail: macbookDetail, rows: [makeAccountRow({ agent: 'claude', id: 'own' })] },
      { machine: 'build-vps', online: true, access: 'read-only', detail: vpsDetail, rows: [makeAccountRow({ agent: 'claude', id: 'own' })] },
    ],
    { detail: localDetail, rows: [makeAccountRow({ agent: 'claude', id: 'own' })] },
  );

  const root = await openUsage(app);

  // Selector appears and defaults to "All machines"
  const sel = root.locator('[data-usage-machine-select]');
  await expect(sel).toBeVisible();
  await expect(sel).toHaveValue('all');

  // Merged headline cost: $2.00 + $1.00 + $0.50 = $3.50; provider splits: Claude $2.10, Codex $0.40, Antigravity $1.00
  await expect(root.locator('.u5-headline-val')).toContainText('$3.50');
  await expect(root.locator('[data-spot="claude"] .u5-prov-num')).toContainText('$2.10');
  await expect(root.locator('[data-spot="codex"] .u5-prov-num')).toContainText('$0.40');
  await expect(root.locator('[data-spot="antigravity"] .u5-prov-num')).toContainText('$1.00');

  // Tokens tab: 150k + 100k + 50k = 300k
  await root.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await expect(root.locator('.u5-headline-val')).toContainText('300k');

  // Model breakdown keeps Antigravity-served claude-opus-5-5 and gpt-5 strictly separate from Claude & Codex
  await root.locator('[data-dim="model"]').click();
  await expect(root.locator('table.u5-bt tbody tr[data-model-provider="claude"]', { hasText: 'claude-opus-5-5' })).toContainText('140k');
  await expect(root.locator('table.u5-bt tbody tr[data-model-provider="antigravity"]', { hasText: 'claude-opus-5-5' })).toContainText('50k');
  await expect(root.locator('table.u5-bt tbody tr[data-model-provider="codex"]', { hasText: 'gpt-5' })).toContainText('60k');
  await expect(root.locator('table.u5-bt tbody tr[data-model-provider="antigravity"]', { hasText: 'gpt-5' })).toContainText('50k');

  // Project breakdown disambiguates same basename ("nunchiro") across This Mac and macbook-pro, plus shows build-vps worker-api
  await root.locator('[data-dim="project"]').click();
  await expect(root.locator('table.u5-bt tbody tr[data-project-machine="this-mac"]', { hasText: 'nunchiro' })).toContainText('This Mac');
  await expect(root.locator('table.u5-bt tbody tr[data-project-machine="macbook-pro"]', { hasText: 'nunchiro' })).toContainText('macbook-pro');
  await expect(root.locator('table.u5-bt tbody tr[data-project-machine="build-vps"]', { hasText: 'worker-api' })).toContainText('build-vps');

  // Switch back to Cost and filter to This Mac -> $2.00; filter to macbook-pro -> $1.00; filter to build-vps -> $0.50
  await root.locator('[data-usage-modes] [role="tab"][data-mode="cost"]').click();
  await sel.selectOption('this-mac');
  await expect(root.locator('.u5-headline-val')).toContainText('$2.00');
  await expect(root.locator('[data-spot="codex"] .u5-prov-num')).toHaveText('No records');

  await sel.selectOption('macbook-pro');
  await expect(root.locator('.u5-headline-val')).toContainText('$1.00');
  await expect(root.locator('[data-spot="codex"] .u5-prov-num')).toContainText('$0.40');

  await sel.selectOption('build-vps');
  await expect(root.locator('.u5-headline-val')).toContainText('$0.50');
  await expect(root.locator('[data-spot="antigravity"] .u5-prov-num')).toContainText('$0.50');
});

test('offline_peer_uses_cached_snapshot_with_honest_cue_and_uncached_offline_degrades_cleanly', async ({ app, core }) => {
  const demo = core.project('offline-demo');
  core.shell(demo, 'alpha');

  const todayDay = Math.floor(Date.now() / 86_400_000);
  const todayStart = todayDay * 86_400;

  const localDetail: Detail = {
    days: 30,
    total: { tokens: 100_000, parts: [80_000, 20_000, 0, 0], cost_micro: 1_000_000, unpriced: 0, turns: 4 },
    active_days: 1,
    first_day: todayDay - 1,
    daily: [0, 100_000],
    hours: [],
    series: makeBucketSeries(todayDay, todayStart, 100_000, 1_000_000, 0, 0, 0, 0),
    agents: [
      { key: 'claude', tokens: 100_000, parts: [80_000, 20_000, 0, 0], cost_micro: 1_000_000, unpriced: 0, turns: 4, sessions: 2 },
    ],
    models: [
      { key: 'claude-opus-5-5', provider: 'claude', agent: 'claude', tokens: 100_000, parts: [80_000, 20_000, 0, 0], cost_micro: 1_000_000, unpriced: 0, turns: 4, sessions: 2 },
    ],
    folders: [{ key: demo, tokens: 100_000, parts: [80_000, 20_000, 0, 0], cost_micro: 1_000_000, unpriced: 0, turns: 4, sessions: 2 }],
    sessions: [],
    partial: false,
  };

  const cachedMacbookDetail: Detail = {
    days: 30,
    total: { tokens: 50_000, parts: [40_000, 10_000, 0, 0], cost_micro: 2_500_000, unpriced: 0, turns: 3 },
    active_days: 1,
    first_day: todayDay - 1,
    daily: [0, 50_000],
    hours: [],
    series: makeBucketSeries(todayDay, todayStart, 50_000, 2_500_000, 0, 0, 0, 0),
    agents: [
      { key: 'claude', tokens: 50_000, parts: [40_000, 10_000, 0, 0], cost_micro: 2_500_000, unpriced: 0, turns: 3, sessions: 1 },
    ],
    models: [
      { key: 'claude-opus-5-5', provider: 'claude', agent: 'claude', tokens: 50_000, parts: [40_000, 10_000, 0, 0], cost_micro: 2_500_000, unpriced: 0, turns: 3, sessions: 1 },
    ],
    folders: [{ key: '/Users/alice/cached-repo', tokens: 50_000, parts: [40_000, 10_000, 0, 0], cost_micro: 2_500_000, unpriced: 0, turns: 3, sessions: 1 }], // personal-data-ok
    sessions: [],
    partial: false,
  };

  // Pre-seed bounded offline cache for macbook-pro (cached 2 hours ago); never-synced-box has NO cache!
  const twoHoursAgo = Date.now() - 2 * 3600 * 1000;
  await app.addInitScript(
    ({ payload }) => {
      localStorage.setItem('nunchiro.usage.fleetCache.v1', JSON.stringify(payload));
    },
    {
      payload: {
        v: 1,
        details: [
          {
            key: 'macbook-pro|30|mac|',
            cachedAt: twoHoursAgo,
            detail: cachedMacbookDetail,
          },
        ],
        accounts: [],
      },
    },
  );

  await routeFleetUsage(
    app,
    [
      { machine: 'macbook-pro', online: false, access: 'auto' },
      { machine: 'never-synced-box', online: false, access: 'read-only' },
    ],
    { detail: localDetail, rows: [makeAccountRow({ agent: 'claude', id: 'own' })] },
  );

  const root = await openUsage(app);

  // All machines includes cached macbook-pro ($1.00 + $2.50 = $3.50) without dropping to $0,
  // and shows honest freshness cues for BOTH cached macbook-pro and uncached offline never-synced-box.
  await expect(root.locator('.u5-headline-val')).toContainText('$3.50');
  const cachedCue = root.locator('[data-machine-cue="macbook-pro"]');
  await expect(cachedCue).toBeVisible();
  await expect(cachedCue).toContainText('macbook-pro · cached 2h ago');
  const offlineCue = root.locator('[data-machine-cue="never-synced-box"]');
  await expect(offlineCue).toBeVisible();
  await expect(offlineCue).toContainText('never-synced-box · offline · no cached data');

  // Selecting macbook-pro displays its cached $2.50 with cached badge
  const sel = root.locator('[data-usage-machine-select]');
  await sel.selectOption('macbook-pro');
  await expect(root.locator('.u5-headline-val')).toContainText('$2.50');
  await expect(root.locator('[data-machine-cue="macbook-pro"]')).toContainText('cached · 2h ago');

  // Selecting never-synced-box shows honest Offline · no cached data and "—" (never $0)
  await sel.selectOption('never-synced-box');
  await expect(root.locator('.u5-headline-val')).toHaveText('—');
  await expect(root.locator('[data-machine-cue="never-synced-box"]')).toContainText('Offline · no cached data');
});

test('limits_keeps_per_machine_cards_with_chips_for_real_core_payloads', async ({ app, core }) => {
  const demo = core.project('limits-fleet');
  core.shell(demo, 'alpha');

  const nowSec = Math.floor(Date.now() / 1000);
  const reset5h = nowSec + 3 * 3600;
  const reset7d = nowSec + 4 * 86_400;

  // Real core-shaped Row payloads (no email/account_id/label):
  // This Mac: 20% used (80% left); macbook-pro: 95% used (5% left).
  const localRows = [
    makeAccountRow({
      agent: 'claude',
      id: 'own',
      limits_at: nowSec - 10,
      session: { left_pct: 80, resets_at: reset5h },
      weekly: { left_pct: 80, resets_at: reset7d },
    }),
  ];

  const macbookRows = [
    makeAccountRow({
      agent: 'claude',
      id: 'own',
      limits_at: nowSec - 60,
      // Distinct reset times (> 120s apart) prove a separate subscription account on macbook-pro.
      session: { left_pct: 5, resets_at: reset5h + 1800 },
      weekly: { left_pct: 5, resets_at: reset7d + 3600 },
    }),
  ];

  // Real core-shaped AgyLimits payloads with distinct reset times on two machines
  const localAgy: AgyLimits = {
    updated_at: nowSec - 30,
    groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 85, resets_at: reset5h }] }],
  };
  const macbookAgy: AgyLimits = {
    updated_at: nowSec - 90,
    groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 25, resets_at: reset5h + 1800 }] }],
  };

  await routeFleetUsage(
    app,
    [{ machine: 'macbook-pro', online: true, access: 'auto', rows: macbookRows, agyLimits: macbookAgy }],
    { rows: localRows, agyLimits: localAgy },
  );

  const root = await openUsage(app);
  await root.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();

  // Claude: BOTH machines' distinct `own` accounts render with machine chips (neither hides the 95% account, never summed)
  const claudeCards = root.locator('[data-limit^="claude:"]');
  await expect(claudeCards).toHaveCount(2);
  const localClaude = root.locator('[data-limit^="claude:"][data-limit-source="this-mac"]');
  const peerClaude = root.locator('[data-limit^="claude:"][data-limit-source="macbook-pro"]');
  await expect(localClaude).toContainText('20% used');
  await expect(localClaude).toContainText('80% left');
  await expect(localClaude.locator('[data-limit-source-chip]')).toContainText('from This Mac');
  await expect(peerClaude).toContainText('95% used');
  await expect(peerClaude).toContainText('5% left');
  await expect(peerClaude.locator('[data-limit-source-chip]')).toContainText('from macbook-pro');

  // Antigravity: BOTH machines' distinct limits render separately with machine chips
  const agyCards = root.locator('[data-limit^="antigravity:"]');
  await expect(agyCards).toHaveCount(2);
  const agyFrom = (id: string) => root.locator(`[data-limit^="antigravity:"][data-limit-source="${id}"]`);
  await expect(agyFrom('this-mac')).toContainText('15% used');
  await expect(agyFrom('this-mac')).toContainText('85% left');
  await expect(agyFrom('macbook-pro')).toContainText('75% used');
  await expect(agyFrom('macbook-pro')).toContainText('25% left');
});

test('limits_deduplicates_same_account_across_machines_and_updates_account_count', async ({ app, core }) => {
  const demo = core.project('limits-dedup');
  core.shell(demo, 'alpha');

  const nowSec = Math.floor(Date.now() / 1000);
  const reset5h = nowSec + 3 * 3600;
  const reset7d = nowSec + 4 * 86_400;

  // Same subscription account reported on both This Mac and macbook-pro (matching resets_at within ±120s)
  const localRows = [
    makeAccountRow({
      agent: 'claude',
      id: 'own',
      limits_at: nowSec - 10,
      weekly: { left_pct: 92, resets_at: reset7d },
    }),
    makeAccountRow({
      agent: 'codex',
      id: 'own',
    }),
  ];
  const macbookRows = [
    makeAccountRow({
      agent: 'claude',
      id: 'own',
      limits_at: nowSec - 60,
      weekly: { left_pct: 93, resets_at: reset7d + 30 },
    }),
    makeAccountRow({
      agent: 'codex',
      id: 'own',
    }),
  ];
  const localAgy: AgyLimits = {
    updated_at: nowSec - 90,
    groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 80, resets_at: reset5h }] }],
  };
  const macbookAgy: AgyLimits = {
    updated_at: nowSec - 10,
    groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 76, resets_at: reset5h - 20 }] }],
  };

  await routeFleetUsage(
    app,
    [{ machine: 'macbook-pro', online: true, access: 'auto', rows: macbookRows, agyLimits: macbookAgy }],
    { rows: localRows, agyLimits: localAgy },
  );

  const root = await openUsage(app);
  await root.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();

  // Deduplicated summary counter shows 2 accounts (Claude + Codex), not 4
  await expect(app.locator('.settings .ssum')).toContainText('Accounts 2');

  // Claude, Codex, and Antigravity each render ONCE under All machines with calm "All machines" chip
  const claudeCards = root.locator('[data-limit^="claude:"]');
  await expect(claudeCards).toHaveCount(1);
  await expect(claudeCards).toContainText('8% used');
  await expect(claudeCards).toContainText('92% left');
  await expect(claudeCards.locator('[data-limit-source-chip]')).toHaveText('All machines');

  const codexCards = root.locator('[data-limit^="codex:"]');
  await expect(codexCards).toHaveCount(1);
  await expect(codexCards.locator('[data-limit-source-chip]')).toHaveText('All machines');

  const agyCards = root.locator('[data-limit^="antigravity:"]');
  await expect(agyCards).toHaveCount(1);
  // Fresher macbook-pro live snapshot wins (24% used, 76% left)
  await expect(agyCards).toContainText('24% used');
  await expect(agyCards).toContainText('76% left');
  await expect(agyCards.locator('[data-limit-source-chip]')).toHaveText('All machines');

  // Filtering to a single machine still shows that machine's card accurately
  await root.locator('[data-usage-machine-select]').selectOption('macbook-pro');
  await expect(root.locator('[data-limit^="claude:"]')).toHaveCount(1);
  await expect(root.locator('[data-limit^="claude:"]')).toContainText('7% used');
  await expect(root.locator('[data-limit^="claude:"]')).toContainText('93% left');
  await expect(root.locator('[data-limit^="claude:"] [data-limit-source-chip]')).toHaveCount(0);
});

test('S2: online_peer_shows_explicit_loading_and_error_cues_never_mislabeled_offline', async ({ app, core }) => {
  const demo = core.project('s2-cues');
  core.shell(demo, 'alpha');

  const todayDay = Math.floor(Date.now() / 86_400_000);
  const todayStart = todayDay * 86_400;
  const localDetail: Detail = {
    days: 30,
    total: { tokens: 10_000, parts: [10_000, 0, 0, 0], cost_micro: 100_000, unpriced: 0, turns: 1 },
    active_days: 1,
    first_day: todayDay - 1,
    daily: [0, 10_000],
    hours: [],
    series: makeBucketSeries(todayDay, todayStart, 10_000, 100_000, 0, 0, 0, 0),
    agents: [{ key: 'claude', tokens: 10_000, parts: [10_000, 0, 0, 0], cost_micro: 100_000, unpriced: 0, turns: 1, sessions: 1 }],
    models: [],
    folders: [],
    sessions: [],
    partial: false,
  };

  await routeFleetUsage(
    app,
    [
      { machine: 'slow-peer', online: true, access: 'auto', delayMs: 2500, detail: localDetail, rows: [] },
      { machine: 'flaky-peer', online: true, access: 'auto', failUsage: true },
    ],
    { detail: localDetail, rows: [makeAccountRow({ agent: 'claude', id: 'own' })] },
  );

  const root = await openUsage(app);

  // In-flight online peer with no cache shows explicit loading cue (never silently omitted)
  const slowCue = root.locator('[data-machine-cue="slow-peer"]');
  await expect(slowCue).toBeVisible();
  await expect(slowCue).toHaveAttribute('data-freshness', 'loading');

  // Failed online peer with no cache shows explicit error/unavailable cue (NEVER mislabeled "offline")
  const flakyCue = root.locator('[data-machine-cue="flaky-peer"]');
  await expect(flakyCue).toBeVisible();
  await expect(flakyCue).toHaveAttribute('data-freshness', 'error');
  await expect(flakyCue).not.toContainText(/offline/i);

  // Switching to flaky-peer shows error cue, NOT "Offline · no cached data"
  await root.locator('[data-usage-machine-select]').selectOption('flaky-peer');
  await expect(root.locator('[data-machine-cue="flaky-peer"]')).toHaveAttribute('data-freshness', 'error');
  await expect(root.locator('.u5-headline-sub')).not.toContainText(/offline/i);
});

test('S5: unlinking_peer_evicts_cached_snapshots_immediately', async ({ app, core }) => {
  const demo = core.project('s5-evict');
  core.shell(demo, 'alpha');

  const todayDay = Math.floor(Date.now() / 86_400_000);
  const todayStart = todayDay * 86_400;
  const sampleDetail: Detail = {
    days: 30,
    total: { tokens: 10_000, parts: [10_000, 0, 0, 0], cost_micro: 100_000, unpriced: 0, turns: 1 },
    active_days: 1,
    first_day: todayDay - 1,
    daily: [0, 10_000],
    hours: [],
    series: makeBucketSeries(todayDay, todayStart, 10_000, 100_000, 0, 0, 0, 0),
    agents: [{ key: 'claude', tokens: 10_000, parts: [10_000, 0, 0, 0], cost_micro: 100_000, unpriced: 0, turns: 1, sessions: 1 }],
    models: [],
    folders: [],
    sessions: [],
    partial: false,
  };

  const peers: MockPeer[] = [
    { machine: 'old-box', online: true, access: 'auto', detail: sampleDetail, rows: [makeAccountRow({ agent: 'claude', id: 'own' })] },
    { machine: 'keep-box', online: true, access: 'auto', detail: sampleDetail, rows: [makeAccountRow({ agent: 'claude', id: 'own' })] },
  ];

  await routeFleetUsage(app, peers, { detail: sampleDetail, rows: [makeAccountRow({ agent: 'claude', id: 'own' })] });

  const root = await openUsage(app);
  await expect(root.locator('[data-usage-machine-select]')).toBeVisible();
  // Wait for both peers to populate localStorage cache
  await expect.poll(async () => app.evaluate(() => localStorage.getItem('nunchiro.usage.fleetCache.v1') ?? '')).toContain('old-box');

  // Unlink old-box and fire MACHINES_CHANGED_EVENT
  peers.splice(0, 1);
  await app.evaluate(() => window.dispatchEvent(new Event('nunchiro:machines-changed')));

  // old-box must be evicted from localStorage immediately while keep-box stays
  await expect.poll(async () => app.evaluate(() => localStorage.getItem('nunchiro.usage.fleetCache.v1') ?? '')).not.toContain('old-box');
  const afterRaw = await app.evaluate(() => localStorage.getItem('nunchiro.usage.fleetCache.v1') ?? '');
  expect(afterRaw).toContain('keep-box');
});

test('S4: refresh_sends_single_remote_usage_detail_per_online_peer', async ({ app, core }) => {
  const demo = core.project('s4-refresh');
  core.shell(demo, 'alpha');

  const todayDay = Math.floor(Date.now() / 86_400_000);
  const todayStart = todayDay * 86_400;
  const sampleDetail: Detail = {
    days: 30,
    total: { tokens: 10_000, parts: [10_000, 0, 0, 0], cost_micro: 100_000, unpriced: 0, turns: 1 },
    active_days: 1,
    first_day: todayDay - 1,
    daily: [0, 10_000],
    hours: [],
    series: makeBucketSeries(todayDay, todayStart, 10_000, 100_000, 0, 0, 0, 0),
    agents: [{ key: 'claude', tokens: 10_000, parts: [10_000, 0, 0, 0], cost_micro: 100_000, unpriced: 0, turns: 1, sessions: 1 }],
    models: [],
    folders: [],
    sessions: [],
    partial: false,
  };

  const remoteCalls = await routeFleetUsage(
    app,
    [{ machine: 'macbook-pro', online: true, access: 'auto', detail: sampleDetail, rows: [makeAccountRow({ agent: 'claude', id: 'own' })] }],
    { detail: sampleDetail, rows: [makeAccountRow({ agent: 'claude', id: 'own' })] },
  );

  const root = await openUsage(app);
  await expect(root.locator('.u5-headline-val')).toContainText('$0.20');

  const beforeCount = remoteCalls.filter((c) => c.machine === 'macbook-pro' && c.op === 'usage_detail').length;
  await root.locator('.u5-refresh button').click();
  await app.waitForTimeout(400);
  const afterCount = remoteCalls.filter((c) => c.machine === 'macbook-pro' && c.op === 'usage_detail').length;
  expect(afterCount - beforeCount).toBe(1);

  // M2: focus / 60s tick also refreshes online peer account_usage limits
  const beforeAcct = remoteCalls.filter((c) => c.machine === 'macbook-pro' && c.op === 'account_usage').length;
  await app.evaluate(() => window.dispatchEvent(new Event('focus')));
  await expect.poll(() => remoteCalls.filter((c) => c.machine === 'macbook-pro' && c.op === 'account_usage').length).toBeGreaterThan(beforeAcct);
});

test('fleet_antigravity_spotlight_prefers_local_and_attributes_stale_peer_in_all_machines', async ({ app, core }) => {
  const demo = core.project('fleet-agy-spotlight');
  core.shell(demo, 'alpha');

  const nowSec = Math.floor(Date.now() / 1000);
  const reset5h = nowSec + 3 * 3600;
  const reset7d = nowSec + 5 * 86_400;

  const localAgy: AgyLimits = {
    updated_at: nowSec - 20,
    groups: [
      {
        name: 'Gemini Models',
        buckets: [
          { id: 'g5', window: '5h', left_pct: 84, resets_at: reset5h },
          { id: 'g7', window: 'weekly', left_pct: 71, resets_at: reset7d },
        ],
      },
    ],
  };
  const stalePeerAgy: AgyLimits = {
    updated_at: nowSec - 900,
    groups: [
      {
        name: 'Gemini Models',
        buckets: [{ id: 'g5', window: '5h', left_pct: 19, resets_at: reset5h }],
      },
    ],
  };

  let localOverrideAgy: AgyLimits | null = localAgy;
  const peers: MockPeer[] = [
    { machine: 'macbook-pro', online: true, access: 'auto', rows: [], agyLimits: stalePeerAgy },
  ];

  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const reply = (id: number, response: unknown) => ws.send(JSON.stringify({ id, response }));
    ws.onMessage((raw) => {
      const msg = JSON.parse(String(raw)) as {
        id: number;
        request?: { op: string; machine?: string; request?: { op: string } };
      };
      const r = msg.request;
      if (r?.op === 'machine_status') {
        reply(msg.id, {
          Ok: {
            type: 'machines',
            machines: peers.map((p) => ({
              machine: p.machine,
              status: p.online ? 'ready' : 'offline',
              channel: { state: p.online ? 'up' : 'down', since_ms: 0, local_protocol: 2 },
              access: p.access ?? 'auto',
              projects: {},
            })),
          },
        });
        return;
      }
      if (r?.op === 'account_usage') {
        reply(msg.id, {
          Ok: {
            type: 'account_usage',
            rows: [],
            ...(localOverrideAgy ? { agy_limits: localOverrideAgy } : {}),
          },
        });
        return;
      }
      if (r?.op === 'remote' && r.machine && r.request?.op === 'account_usage') {
        const peer = peers.find((p) => p.machine === r.machine);
        reply(msg.id, {
          Ok: {
            type: 'account_usage',
            rows: peer?.rows ?? [],
            ...(peer?.agyLimits ? { agy_limits: peer.agyLimits } : {}),
          },
        });
        return;
      }
      server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });

  const root = await openUsage(app);
  const quota = root.locator('[data-agy-quota]');

  // In All machines scope, local (home) card is preferred and fresh.
  await expect(quota).toHaveAttribute('data-agy-quota-source', 'this-mac');
  await expect(quota).toHaveAttribute('data-agy-quota-stale', 'false');
  await expect(quota.locator('[data-agy-quota-group="Gemini"]')).toHaveText('Gemini: 5h 16% used · 7d 29% used');

  // Switching to the peer shows that peer's snapshot and marks it stale because updated_at is 15m old.
  await root.locator('[data-usage-machine-select]').selectOption('macbook-pro');
  await expect(quota).toHaveAttribute('data-agy-quota-source', 'macbook-pro');
  await expect(quota).toHaveAttribute('data-agy-quota-stale', 'true');
  await expect(quota).toHaveClass(/is-stale/);
  await expect(quota.locator('[data-agy-quota-group="Gemini"]')).toHaveText('Gemini: 5h 81% used');
  await expect(quota.locator('[data-agy-quota-meta]')).toContainText('cached');

  // When local has no Antigravity limits, All machines falls back to the peer WITH explicit machine attribution + stale cue.
  localOverrideAgy = null;
  await root.locator('[data-usage-machine-select]').selectOption('all');
  await root.locator('.u5-refresh button').click();
  await expect(quota).toHaveAttribute('data-agy-quota-source', 'macbook-pro');
  await expect(quota).toHaveAttribute('data-agy-quota-stale', 'true');
  await expect(quota).toHaveClass(/is-stale/);
  await expect(quota.locator('[data-agy-quota-meta]')).toContainText('macbook-pro');
  await expect(quota.locator('[data-agy-quota-meta]')).toContainText('cached');
});
