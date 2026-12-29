// Pure unit tests for multi-machine usage aggregation, offline snapshot cache, and account-deduped limits.
import { expect, test } from '@playwright/test';
import type { AccountUsage, Detail } from '../src/usage/UsageDetail';
import {
  LIVE_STALE_AFTER_MS,
  dedupeFleetLimits,
  detailCacheKey,
  effectiveFreshness,
  mergeDetails,
  pruneUnlinkedMachines,
  readCachedAccounts,
  readCachedDetail,
  withTimeout,
  writeCachedAccounts,
  writeCachedDetail,
  type StorageLike,
} from '../src/usage/fleetMerge';

function makeDetail(partial: Partial<Detail> = {}): Detail {
  return {
    days: 30,
    total: { tokens: 0, parts: [0, 0, 0, 0], cost_micro: 0, cache_saved_micro: 0, unpriced: 0, turns: 0 },
    active_days: 0,
    first_day: 20_000,
    daily: [],
    hours: [],
    series: [],
    agents: [],
    models: [],
    folders: [],
    sessions: [],
    partial: false,
    ...partial,
  };
}

function makeMemoryStorage(): StorageLike & { raw: Map<string, string> } {
  const raw = new Map<string, string>();
  return {
    raw,
    getItem: (k) => raw.get(k) ?? null,
    setItem: (k, v) => {
      raw.set(k, v);
    },
  };
}

test('mergeDetails sums totals, provider splits, series buckets, models by (provider, model), and projects with machine attribution', () => {
  const mac = makeDetail({
    days: 7,
    total: { tokens: 160_000, parts: [80_000, 30_000, 10_000, 40_000], cost_micro: 1_500_000, cache_saved_micro: 200_000, unpriced: 0, turns: 12 },
    active_days: 2,
    series: [
      {
        start: 1_700_000_000,
        span_secs: 86_400,
        day: 20_100,
        span_days: 1,
        claude: { tokens: 100_000, cost_micro: 1_000_000 },
        codex: { tokens: 0, cost_micro: 0 },
        antigravity: { tokens: 60_000, cost_micro: 500_000 },
      },
      {
        start: 1_700_086_400,
        span_secs: 86_400,
        day: 20_101,
        span_days: 1,
        claude: { tokens: 0, cost_micro: 0 },
        codex: { tokens: 0, cost_micro: 0 },
        antigravity: { tokens: 0, cost_micro: 0 },
      },
    ],
    agents: [
      { key: 'claude', tokens: 100_000, parts: [50_000, 20_000, 10_000, 20_000], cost_micro: 1_000_000, cache_saved_micro: 150_000, unpriced: 0, turns: 8, sessions: 3 },
      { key: 'antigravity', tokens: 60_000, parts: [30_000, 10_000, 0, 20_000], cost_micro: 500_000, cache_saved_micro: 50_000, unpriced: 0, turns: 4, sessions: 2 },
    ],
    models: [
      { key: 'claude-opus-5-5', provider: 'claude', agent: 'claude', tokens: 100_000, parts: [50_000, 20_000, 10_000, 20_000], cost_micro: 1_000_000, unpriced: 0, turns: 8, sessions: 3 },
      { key: 'claude-opus-5-5', provider: 'antigravity', tokens: 60_000, parts: [30_000, 10_000, 0, 20_000], cost_micro: 500_000, unpriced: 0, turns: 4, sessions: 2 },
    ],
    folders: [
      {
        key: '/Users/alice/nunchiro', // personal-data-ok
        tokens: 160_000,
        parts: [80_000, 30_000, 10_000, 40_000],
        cost_micro: 1_500_000,
        unpriced: 0,
        turns: 12,
        sessions: 5,
        by_provider: {
          claude: { tokens: 100_000, cost_micro: 1_000_000 },
          codex: { tokens: 0, cost_micro: 0 },
          antigravity: { tokens: 60_000, cost_micro: 500_000 },
        },
      },
    ],
  });

  const vps = makeDetail({
    days: 7,
    total: { tokens: 90_000, parts: [50_000, 20_000, 0, 20_000], cost_micro: 900_000, cache_saved_micro: 80_000, unpriced: 0, turns: 7 },
    active_days: 1,
    series: [
      {
        start: 1_700_000_000,
        span_secs: 86_400,
        day: 20_100,
        span_days: 1,
        claude: { tokens: 20_000, cost_micro: 200_000 },
        codex: { tokens: 40_000, cost_micro: 400_000 },
        antigravity: { tokens: 0, cost_micro: 0 },
      },
      {
        start: 1_700_086_400,
        span_secs: 86_400,
        day: 20_101,
        span_days: 1,
        claude: { tokens: 0, cost_micro: 0 },
        codex: { tokens: 0, cost_micro: 0 },
        antigravity: { tokens: 30_000, cost_micro: 300_000 },
      },
    ],
    agents: [
      { key: 'claude', tokens: 20_000, parts: [10_000, 5_000, 0, 5_000], cost_micro: 200_000, cache_saved_micro: 20_000, unpriced: 0, turns: 2, sessions: 1 },
      { key: 'codex', tokens: 40_000, parts: [25_000, 10_000, 0, 5_000], cost_micro: 400_000, cache_saved_micro: 40_000, unpriced: 0, turns: 3, sessions: 2 },
      { key: 'antigravity', tokens: 30_000, parts: [15_000, 5_000, 0, 10_000], cost_micro: 300_000, cache_saved_micro: 20_000, unpriced: 0, turns: 2, sessions: 1 },
    ],
    models: [
      { key: 'claude-opus-5-5', provider: 'claude', agent: 'claude', tokens: 20_000, parts: [10_000, 5_000, 0, 5_000], cost_micro: 200_000, unpriced: 0, turns: 2, sessions: 1 },
      { key: 'gpt-5', provider: 'codex', agent: 'codex', tokens: 40_000, parts: [25_000, 10_000, 0, 5_000], cost_micro: 400_000, unpriced: 0, turns: 3, sessions: 2 },
      { key: 'gpt-5', provider: 'antigravity', tokens: 30_000, parts: [15_000, 5_000, 0, 10_000], cost_micro: 300_000, unpriced: 0, turns: 2, sessions: 1 },
    ],
    folders: [
      {
        key: '/home/user/nunchiro', // personal-data-ok
        tokens: 90_000,
        parts: [50_000, 20_000, 0, 20_000],
        cost_micro: 900_000,
        unpriced: 0,
        turns: 7,
        sessions: 4,
        by_provider: {
          claude: { tokens: 20_000, cost_micro: 200_000 },
          codex: { tokens: 40_000, cost_micro: 400_000 },
          antigravity: { tokens: 30_000, cost_micro: 300_000 },
        },
      },
    ],
  });

  const merged = mergeDetails([
    { machineId: 'this-mac', machineName: 'This Mac', local: true, detail: mac },
    { machineId: 'build-vps', machineName: 'build-vps', local: false, detail: vps },
  ])!;

  // Totals equal exact sum of provider splits
  expect(merged.total.tokens).toBe(250_000);
  expect(merged.total.cost_micro).toBe(2_400_000);
  expect(merged.total.cache_saved_micro).toBe(280_000);
  expect(merged.total.turns).toBe(19);
  const sumAgentsTokens = merged.agents.reduce((s, g) => s + g.tokens, 0);
  const sumAgentsCost = merged.agents.reduce((s, g) => s + g.cost_micro, 0);
  expect(sumAgentsTokens).toBe(merged.total.tokens);
  expect(sumAgentsCost).toBe(merged.total.cost_micro);

  // Provider splits
  expect(merged.agents.find((a) => a.key === 'claude')?.tokens).toBe(120_000);
  expect(merged.agents.find((a) => a.key === 'codex')?.tokens).toBe(40_000);
  expect(merged.agents.find((a) => a.key === 'antigravity')?.tokens).toBe(90_000);

  // Series aligned chronologically and summed
  expect(merged.series).toHaveLength(2);
  expect(merged.series![0]!.day).toBe(20_100);
  expect(merged.series![0]!.claude.tokens).toBe(120_000);
  expect(merged.series![0]!.codex.tokens).toBe(40_000);
  expect(merged.series![0]!.antigravity.tokens).toBe(60_000);
  expect(merged.series![1]!.day).toBe(20_101);
  expect(merged.series![1]!.antigravity.tokens).toBe(30_000);
  expect(merged.active_days).toBe(2);

  // Models merged strictly by (provider, model): Antigravity claude-opus-5-5 and gpt-5 stay separate!
  expect(merged.models).toHaveLength(4);
  expect(merged.models.find((m) => m.provider === 'claude' && m.key === 'claude-opus-5-5')?.tokens).toBe(120_000);
  expect(merged.models.find((m) => m.provider === 'antigravity' && m.key === 'claude-opus-5-5')?.tokens).toBe(60_000);
  expect(merged.models.find((m) => m.provider === 'codex' && m.key === 'gpt-5')?.tokens).toBe(40_000);
  expect(merged.models.find((m) => m.provider === 'antigravity' && m.key === 'gpt-5')?.tokens).toBe(30_000);

  // Projects keep machine attribution when two machines share the same folder basename ("nunchiro")
  expect(merged.folders).toHaveLength(2);
  expect(merged.folders.find((f) => f.machine_id === 'this-mac')?.key).toBe('/Users/alice/nunchiro'); // personal-data-ok
  expect(merged.folders.find((f) => f.machine_id === 'build-vps')?.key).toBe('/home/user/nunchiro'); // personal-data-ok
});

test('M1: dedupeFleetLimits merges same-account cards across machines and keeps distinct accounts separate', () => {
  const rowBase = (overrides: Partial<AccountUsage>): AccountUsage => ({
    agent: 'claude',
    id: 'own',
    today: 1000,
    week: 5000,
    partial: false,
    last_24h: { tokens: 1000, cost_micro: 100, unpriced: 0 },
    last_7d: { tokens: 5000, cost_micro: 500, unpriced: 0 },
    ...overrides,
  });

  const nowSec = 1_700_000_600;
  const reset5h = nowSec + 3 * 3600;
  const reset7d = nowSec + 4 * 86_400;

  // (a) Same default Claude account on This Mac & macbook with matching resets_at (within ±120s),
  //     Codex Default with no limit records on both machines, and Antigravity with matching bucket resets_at -> merged into 1 card each.
  const shared = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            limits_at: nowSec - 10,
            weekly: { left_pct: 92, resets_at: reset7d },
          }),
          rowBase({ agent: 'codex', id: 'own' }),
        ],
        agyLimits: {
          updated_at: nowSec - 100,
          groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 80, resets_at: reset5h }] }],
        },
      },
      {
        machineId: 'macbook',
        machineName: 'macbook',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            limits_at: nowSec - 45,
            weekly: { left_pct: 93, resets_at: reset7d + 45 },
          }),
          rowBase({ agent: 'codex', id: 'own' }),
        ],
        agyLimits: {
          updated_at: nowSec - 15,
          groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 75, resets_at: reset5h - 30 }] }],
        },
      },
    ],
    nowSec * 1000,
  );

  const sharedClaude = shared.accounts.filter((a) => a.agent === 'claude');
  expect(sharedClaude).toHaveLength(1);
  // Freshest live snapshot wins (This Mac observedAt is newer); percentages are never summed.
  expect(sharedClaude[0]!.machineId).toBe('this-mac');
  expect(sharedClaude[0]!.row.weekly?.left_pct).toBe(92);
  expect(sharedClaude[0]!.machines).toEqual(['This Mac', 'macbook']);

  const sharedCodex = shared.accounts.filter((a) => a.agent === 'codex');
  expect(sharedCodex).toHaveLength(1);
  expect(sharedCodex[0]!.machines).toEqual(['This Mac', 'macbook']);

  // Antigravity: merged into 1 card keeping fresher macbook live snapshot
  expect(shared.agy).toHaveLength(1);
  expect(shared.agy[0]!.machineId).toBe('macbook');
  expect(shared.agy[0]!.limits.groups[0]!.buckets[0]!.left_pct).toBe(75);
  expect(shared.agy[0]!.machines).toEqual(['This Mac', 'macbook']);

  // (b) Same Default label on two machines with DIFFERENT resets_at (> 120s apart) -> stays 2 separate cards!
  const distinctByReset = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            limits_at: nowSec - 10,
            weekly: { left_pct: 80, resets_at: reset7d },
          }),
          rowBase({
            agent: 'codex',
            id: 'own',
            session: { left_pct: 85, resets_at: reset5h },
          }),
        ],
        agyLimits: {
          updated_at: nowSec - 100,
          groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 80, resets_at: reset5h }] }],
        },
      },
      {
        machineId: 'macbook',
        machineName: 'MacBook Pro',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            limits_at: nowSec - 50,
            weekly: { left_pct: 5, resets_at: reset7d + 3600 },
          }),
          rowBase({
            agent: 'codex',
            id: 'own',
            session: { left_pct: 40, resets_at: reset5h + 600 },
          }),
        ],
        agyLimits: {
          updated_at: nowSec - 20,
          groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 15, resets_at: reset5h + 1800 }] }],
        },
      },
    ],
    nowSec * 1000,
  );

  const distinctClaude = distinctByReset.accounts.filter((a) => a.agent === 'claude');
  expect(distinctClaude).toHaveLength(2);
  expect(distinctClaude.find((c) => c.machineId === 'this-mac')?.row.weekly?.left_pct).toBe(80);
  expect(distinctClaude.find((c) => c.machineId === 'macbook')?.row.weekly?.left_pct).toBe(5);

  const distinctCodex = distinctByReset.accounts.filter((a) => a.agent === 'codex');
  expect(distinctCodex).toHaveLength(2);
  expect(distinctCodex.find((c) => c.machineId === 'this-mac')?.row.session?.left_pct).toBe(85);
  expect(distinctCodex.find((c) => c.machineId === 'macbook')?.row.session?.left_pct).toBe(40);

  expect(distinctByReset.agy).toHaveLength(2);
  expect(distinctByReset.agy.find((c) => c.machineId === 'this-mac')?.limits.groups[0]!.buckets[0]!.left_pct).toBe(80);
  expect(distinctByReset.agy.find((c) => c.machineId === 'macbook')?.limits.groups[0]!.buckets[0]!.left_pct).toBe(15);

  // (c) Explicit account_fingerprint overrides label heuristic: different fingerprints stay separate even with identical resets_at;
  //     matching fingerprints merge across different labels when resets_at is compatible,
  //     but incompatible resets_at (> ±120s) ALWAYS keeps cards separate even when fingerprints match.
  const byFingerprint = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            account_fingerprint: 'aaaaaaaaaaaaaaaa',
            limits_at: nowSec - 10,
            weekly: { left_pct: 80, resets_at: reset7d },
          }),
        ],
        agyLimits: null,
      },
      {
        machineId: 'macbook',
        machineName: 'MacBook Pro',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            account_fingerprint: 'bbbbbbbbbbbbbbbb',
            limits_at: nowSec - 5,
            weekly: { left_pct: 10, resets_at: reset7d },
          }),
        ],
        agyLimits: null,
      },
    ],
    nowSec * 1000,
  );
  expect(byFingerprint.accounts).toHaveLength(2);

  const sameFingerprint = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            account_fingerprint: 'cccccccccccccccc',
            limits_at: nowSec - 30,
            weekly: { left_pct: 82, resets_at: reset7d },
          }),
        ],
        agyLimits: null,
      },
      {
        machineId: 'macbook',
        machineName: 'MacBook Pro',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'work-id',
            account_fingerprint: 'cccccccccccccccc',
            limits_at: nowSec - 5,
            weekly: { left_pct: 79, resets_at: reset7d + 45 },
          }),
        ],
        agyLimits: null,
      },
    ],
    nowSec * 1000,
  );
  expect(sameFingerprint.accounts).toHaveLength(1);
  expect(sameFingerprint.accounts[0]!.machineId).toBe('macbook');
  expect(sameFingerprint.accounts[0]!.row.weekly?.left_pct).toBe(79);
  expect(sameFingerprint.accounts[0]!.machines).toEqual(['This Mac', 'MacBook Pro']);

  const fpWithResetConflict = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            account_fingerprint: 'cccccccccccccccc',
            limits_at: nowSec - 30,
            weekly: { left_pct: 82, resets_at: reset7d },
          }),
        ],
        agyLimits: null,
      },
      {
        machineId: 'macbook',
        machineName: 'MacBook Pro',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'work-id',
            account_fingerprint: 'cccccccccccccccc',
            limits_at: nowSec - 5,
            weekly: { left_pct: 79, resets_at: reset7d + 500 },
          }),
        ],
        agyLimits: null,
      },
    ],
    nowSec * 1000,
  );
  expect(fpWithResetConflict.accounts).toHaveLength(2);

  // (d) Single-machine input returns just that machine's card cleanly
  const singleMac = dedupeFleetLimits(
    [
      {
        machineId: 'macbook',
        machineName: 'macbook',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            limits_at: nowSec - 15,
            weekly: { left_pct: 93, resets_at: reset7d },
          }),
        ],
        agyLimits: null,
      },
    ],
    nowSec * 1000,
  );
  expect(singleMac.accounts).toHaveLength(1);
  expect(singleMac.accounts[0]!.machineId).toBe('macbook');
  expect(singleMac.accounts[0]!.machines).toEqual(['macbook']);
});

test('M2: live post-reset empty limits beat stale cached non-empty limits and expired cached windows are dropped', () => {
  const nowMs = 1_700_050_000_000;
  const nowSec = Math.floor(nowMs / 1000);
  const rowBase = (overrides: Partial<AccountUsage>): AccountUsage => ({
    agent: 'claude',
    id: 'own',
    today: 0,
    week: 0,
    partial: false,
    last_24h: { tokens: 0, cost_micro: 0, unpriced: 0 },
    last_7d: { tokens: 0, cost_micro: 0, unpriced: 0 },
    ...overrides,
  });

  // (a) Live post-reset empty limits MUST beat stale cached non-empty limits for the same machine/account
  const liveVsCached = dedupeFleetLimits(
    [
      {
        machineId: 'macbook',
        machineName: 'MacBook Pro',
        local: false,
        freshness: 'cached',
        cachedAt: nowMs - 600_000,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            limits_at: nowSec - 600,
            session: { left_pct: 10, resets_at: nowSec + 3600 },
            weekly: { left_pct: 20, resets_at: nowSec + 86_400 },
          }),
        ],
        agyLimits: null,
      },
      {
        machineId: 'macbook',
        machineName: 'MacBook Pro',
        local: false,
        freshness: 'live',
        cachedAt: nowMs,
        rows: [rowBase({ agent: 'claude', id: 'own' })],
        agyLimits: null,
      },
    ],
  );
  expect(liveVsCached.accounts).toHaveLength(1);
  expect(liveVsCached.accounts[0]!.freshness).toBe('live');
  expect(liveVsCached.accounts[0]!.row.session).toBeUndefined();
  expect(liveVsCached.accounts[0]!.row.weekly).toBeUndefined();

  // (b) Expired cached limits (resets_at < now) are dropped while unexpired ones survive
  const expiredRes = dedupeFleetLimits([
    {
      machineId: 'offline-mac',
      machineName: 'Offline Mac',
      local: false,
      freshness: 'cached',
      cachedAt: nowMs - 7_200_000,
      rows: [
        rowBase({
          agent: 'claude',
          id: 'own',
          session: { left_pct: 5, resets_at: Math.floor(Date.now() / 1000) - 3600 },
          weekly: { left_pct: 60, resets_at: Math.floor(Date.now() / 1000) + 86_400 },
        }),
      ],
      agyLimits: {
        updated_at: Math.floor(Date.now() / 1000) - 7200,
        groups: [
          {
            name: 'Gemini Models',
            buckets: [{ id: 'g5', window: '5h', left_pct: 10, resets_at: Math.floor(Date.now() / 1000) - 1800 }],
          },
        ],
      },
    },
  ]);
  expect(expiredRes.accounts[0]!.row.session).toBeUndefined();
  expect(expiredRes.accounts[0]!.row.weekly?.left_pct).toBe(60);
  expect(expiredRes.agy).toHaveLength(0);

  // (c) Live peer snapshot ages honestly to 'cached' after > 2 minutes without fresh reply
  const fetchedAt = nowMs - LIVE_STALE_AFTER_MS - 1_000;
  expect(effectiveFreshness('live', nowMs - 30_000, nowMs)).toBe('live');
  expect(effectiveFreshness('live', fetchedAt, nowMs)).toBe('cached');
  const agedRes = dedupeFleetLimits(
    [
      {
        machineId: 'stale-mac',
        machineName: 'Stale Mac',
        local: false,
        freshness: 'live',
        cachedAt: fetchedAt,
        fetchedAt,
        rows: [
          rowBase({
            agent: 'claude',
            id: 'own',
            session: { left_pct: 50, resets_at: nowSec - 60 },
            weekly: { left_pct: 70, resets_at: nowSec + 86_400 },
          }),
        ],
        agyLimits: null,
      },
    ],
    nowMs,
  );
  expect(agedRes.accounts[0]!.freshness).toBe('cached');
  expect(agedRes.accounts[0]!.row.session).toBeUndefined();
  expect(agedRes.accounts[0]!.row.weekly?.left_pct).toBe(70);
});

test('S1: mergeDetails aligns cross-timezone UTC peer onto KST local 30d daily and 90d weekly grids preserving exact totals', () => {
  // Simulate 2026-06-15 03:00 KST (= 2026-06-14 18:00 UTC)
  // KST (+09:00) midnight for 2026-06-15 is 2026-06-14 15:00:00 UTC
  const kstTodayStart = Date.UTC(2026, 5, 14, 15, 0, 0) / 1000;
  const utcTodayStart = Date.UTC(2026, 5, 14, 0, 0, 0) / 1000;
  const kstTodayDay = 20_619;
  const utcTodayDay = 20_618;

  // 30d daily grid
  const kstDailySeries = Array.from({ length: 30 }, (_, i) => ({
    start: kstTodayStart - (29 - i) * 86_400,
    span_secs: 86_400,
    day: kstTodayDay - (29 - i),
    span_days: 1,
    claude: { tokens: 1_000, cost_micro: 10_000 },
    codex: { tokens: 0, cost_micro: 0 },
    antigravity: { tokens: 0, cost_micro: 0 },
  }));
  const utcDailySeries = Array.from({ length: 30 }, (_, i) => ({
    start: utcTodayStart - (29 - i) * 86_400,
    span_secs: 86_400,
    day: utcTodayDay - (29 - i),
    span_days: 1,
    claude: { tokens: 500, cost_micro: 5_000 },
    codex: { tokens: 0, cost_micro: 0 },
    antigravity: { tokens: 0, cost_micro: 0 },
  }));

  const mergedDaily = mergeDetails([
    {
      machineId: 'this-mac',
      machineName: 'This Mac',
      local: true,
      detail: makeDetail({
        days: 30,
        total: { tokens: 30_000, parts: [30_000, 0, 0, 0], cost_micro: 300_000, unpriced: 0, turns: 30 },
        series: kstDailySeries,
      }),
    },
    {
      machineId: 'utc-vps',
      machineName: 'utc-vps',
      local: false,
      detail: makeDetail({
        days: 30,
        total: { tokens: 15_000, parts: [15_000, 0, 0, 0], cost_micro: 150_000, unpriced: 0, turns: 30 },
        series: utcDailySeries,
      }),
    },
  ])!;

  expect(mergedDaily.series).toHaveLength(30);
  const dailySumTok = mergedDaily.series!.reduce((s, b) => s + b.claude.tokens, 0);
  expect(dailySumTok).toBe(45_000);

  // 90d weekly grid (13 weeks)
  const weekSecs = 7 * 86_400;
  const kstWeeklySeries = Array.from({ length: 13 }, (_, i) => ({
    start: kstTodayStart - (12 - i) * weekSecs,
    span_secs: weekSecs,
    day: kstTodayDay - (12 - i) * 7,
    span_days: 7,
    claude: { tokens: 2_000, cost_micro: 20_000 },
    codex: { tokens: 0, cost_micro: 0 },
    antigravity: { tokens: 0, cost_micro: 0 },
  }));
  const utcWeeklySeries = Array.from({ length: 13 }, (_, i) => ({
    start: utcTodayStart - (12 - i) * weekSecs,
    span_secs: weekSecs,
    day: utcTodayDay - (12 - i) * 7,
    span_days: 7,
    claude: { tokens: 1_000, cost_micro: 10_000 },
    codex: { tokens: 0, cost_micro: 0 },
    antigravity: { tokens: 0, cost_micro: 0 },
  }));

  const mergedWeekly = mergeDetails([
    {
      machineId: 'this-mac',
      machineName: 'This Mac',
      local: true,
      detail: makeDetail({
        days: 90,
        total: { tokens: 26_000, parts: [26_000, 0, 0, 0], cost_micro: 260_000, unpriced: 0, turns: 13 },
        series: kstWeeklySeries,
      }),
    },
    {
      machineId: 'utc-vps',
      machineName: 'utc-vps',
      local: false,
      detail: makeDetail({
        days: 90,
        total: { tokens: 13_000, parts: [13_000, 0, 0, 0], cost_micro: 130_000, unpriced: 0, turns: 13 },
        series: utcWeeklySeries,
      }),
    },
  ])!;

  expect(mergedWeekly.series).toHaveLength(13);
  // The weeks of the second Mac start on other days: they stay out, the Mac is named, and the total has its numbers.
  const weeklySumTok = mergedWeekly.series!.reduce((s, b) => s + b.claude.tokens, 0);
  expect(weeklySumTok).toBe(26_000);
  expect(mergedWeekly.weeks_without).toEqual(['utc-vps']);
  expect(mergedWeekly.total.tokens).toBe(39_000);
});

test('S3: cache strips sessions, cwd, and raw parent paths, enforces <= 512 KiB budget, and recovers on QuotaExceededError', () => {
  const storage = makeMemoryStorage();
  const key = detailCacheKey('macbook', 30, 'mac');
  const sensitive = makeDetail({
    days: 30,
    total: { tokens: 12_345, parts: [10_000, 2_345, 0, 0], cost_micro: 120_000, unpriced: 0, turns: 2 },
    folders: [
      {
        key: '/Users/alice/private/my-repo', // personal-data-ok
        cwd: '/Users/alice/private/my-repo', // personal-data-ok
        tokens: 12_345,
        parts: [10_000, 2_345, 0, 0],
        cost_micro: 120_000,
        unpriced: 0,
        turns: 2,
        sessions: 1,
      },
    ],
    sessions: [
      {
        key: 'sess-secret-1',
        cwd: '/Users/alice/private/my-repo', // personal-data-ok
        tokens: 12_345,
        parts: [10_000, 2_345, 0, 0],
        cost_micro: 120_000,
        unpriced: 0,
        turns: 2,
        sessions: 1,
      },
    ],
  });

  writeCachedDetail(key, sensitive, 1_700_000_000_000, storage);
  const rawJson = storage.raw.get('nunchiro.usage.fleetCache.v1') ?? '';
  expect(rawJson).not.toContain('/Users/alice'); // personal-data-ok
  expect(rawJson).not.toContain('private');
  expect(rawJson).not.toContain('sess-secret-1');
  expect(rawJson).not.toContain('"cwd"');
  const got = readCachedDetail(key, storage);
  expect(got?.detail.sessions).toEqual([]);
  expect(got?.detail.folders[0]!.key).toBe('my-repo');

  // Byte budget eviction: writing > 512 KiB of entries evicts oldest entries to stay <= 512 KiB
  const budgetStorage = makeMemoryStorage();
  const bigModels = Array.from({ length: 120 }, (_, i) => ({
    key: `model-${i}-${'x'.repeat(80)}`,
    provider: 'claude',
    tokens: 1000,
    parts: [1000, 0, 0, 0] as [number, number, number, number],
    cost_micro: 1000,
    unpriced: 0,
    turns: 1,
    sessions: 1,
  }));
  for (let i = 0; i < 40; i++) {
    writeCachedDetail(
      detailCacheKey(`peer-${i}`, 30, 'mac'),
      makeDetail({ days: 30, models: bigModels }),
      1_700_000_000_000 + i * 1000,
      budgetStorage,
    );
  }
  const persisted = budgetStorage.raw.get('nunchiro.usage.fleetCache.v1') ?? '';
  expect(new TextEncoder().encode(persisted).length).toBeLessThanOrEqual(512 * 1024);
  expect(readCachedDetail(detailCacheKey('peer-39', 30, 'mac'), budgetStorage)).not.toBeNull();
  expect(readCachedDetail(detailCacheKey('peer-0', 30, 'mac'), budgetStorage)).toBeNull();

  // QuotaExceededError recovery: storage enforces a tight 2 KiB cap; writing a new entry prunes older entries instead of sticking
  const tightMap = new Map<string, string>();
  const tightStorage: StorageLike = {
    getItem: (k) => tightMap.get(k) ?? null,
    setItem: (k, v) => {
      if (v.length > 2_000) throw new Error('QuotaExceededError');
      tightMap.set(k, v);
    },
  };
  writeCachedDetail(detailCacheKey('old-peer', 30, 'mac'), makeDetail({ days: 30 }), 1_700_000_001_000, tightStorage);
  writeCachedDetail(detailCacheKey('mid-peer', 30, 'mac'), makeDetail({ days: 30 }), 1_700_000_002_000, tightStorage);
  writeCachedDetail(detailCacheKey('new-peer', 30, 'mac'), makeDetail({ days: 30 }), 1_700_000_003_000, tightStorage);
  const tightRaw = tightMap.get('nunchiro.usage.fleetCache.v1') ?? '';
  expect(tightRaw).toContain('new-peer');
});

test('fleet snapshot cache persists, bounds entries, and handles corrupt or unavailable storage gracefully', () => {
  const storage = makeMemoryStorage();
  const key = detailCacheKey('macbook', 30, 'mac');
  const sample = makeDetail({
    days: 30,
    total: { tokens: 12_345, parts: [10_000, 2_345, 0, 0], cost_micro: 120_000, unpriced: 0, turns: 2 },
  });

  writeCachedDetail(key, sample, 1_700_000_000_000, storage);
  const got = readCachedDetail(key, storage);
  expect(got?.cachedAt).toBe(1_700_000_000_000);
  expect(got?.detail.total.tokens).toBe(12_345);

  writeCachedAccounts('macbook', [], null, 1_700_000_000_000, storage);
  expect(readCachedAccounts('macbook', storage)?.cachedAt).toBe(1_700_000_000_000);

  // Corrupt JSON on fresh storage degrades gracefully to null
  const corruptStorage = makeMemoryStorage();
  corruptStorage.setItem('nunchiro.usage.fleetCache.v1', '{not valid json');
  expect(readCachedDetail(key, corruptStorage)).toBeNull();
  expect(readCachedAccounts('macbook', corruptStorage)).toBeNull();

  // In-memory cache: repeated reads never re-read or re-parse storage
  let getItemCalls = 0;
  const countingMap = new Map<string, string>();
  const countingStorage: StorageLike = {
    getItem: (k) => {
      getItemCalls += 1;
      return countingMap.get(k) ?? null;
    },
    setItem: (k, v) => {
      countingMap.set(k, v);
    },
  };
  writeCachedDetail(key, sample, 1_700_000_000_000, countingStorage);
  const callsAfterWrite = getItemCalls;
  for (let i = 0; i < 10; i++) {
    expect(readCachedDetail(key, countingStorage)?.detail.total.tokens).toBe(12_345);
  }
  expect(getItemCalls).toBe(callsAfterWrite);

  // S5: pruneUnlinkedMachines immediately evicts unlinked peers from details and accounts
  writeCachedDetail(detailCacheKey('removed-mac', 30, 'mac'), sample, 1_700_000_000_000, countingStorage);
  writeCachedAccounts('removed-mac', [], null, 1_700_000_000_000, countingStorage);
  writeCachedAccounts('macbook', [], null, 1_700_000_000_000, countingStorage);
  pruneUnlinkedMachines(['macbook'], countingStorage);
  expect(readCachedDetail(detailCacheKey('removed-mac', 30, 'mac'), countingStorage)).toBeNull();
  expect(readCachedAccounts('removed-mac', countingStorage)).toBeNull();
  expect(readCachedDetail(key, countingStorage)).not.toBeNull();
  expect(readCachedAccounts('macbook', countingStorage)).not.toBeNull();

  // Throwing storage degrades gracefully without throwing
  const broken: StorageLike = {
    getItem: () => {
      throw new Error('denied');
    },
    setItem: () => {
      throw new Error('quota');
    },
  };
  expect(() => writeCachedDetail(key, sample, 1_700_000_000_000, broken)).not.toThrow();
  expect(readCachedDetail(key, broken)).toBeNull();
});

test('withTimeout rejects slow peers promptly without hanging', async () => {
  const never = new Promise<string>(() => {});
  await expect(withTimeout(never, 30, 'timed out')).rejects.toThrow('timed out');
  await expect(withTimeout(Promise.resolve('ok'), 200)).resolves.toBe('ok');
});

test('dedupeFleetLimits freshness: Codex keeps freshest reading (with or without limits_at) and never hides cached data behind live empty/stale rows', () => {
  const rowBase = (overrides: Partial<AccountUsage>): AccountUsage => ({
    agent: 'codex',
    id: 'own',
    today: 1000,
    week: 5000,
    partial: false,
    last_24h: { tokens: 1000, cost_micro: 100, unpriced: 0 },
    last_7d: { tokens: 5000, cost_micro: 500, unpriced: 0 },
    ...overrides,
  });

  const nowSec = 1_700_000_600;
  const reset7d = nowSec + 4 * 86_400;

  // (1a) Codex WITH limits_at: This Mac 5% left (1m ago), macbook 90% left (2d ago, arriving later) -> keeps 5% left
  const codexWithLimitsAt = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: (nowSec - 60) * 1000,
        rows: [rowBase({ agent: 'codex', id: 'own', limits_at: nowSec - 60, weekly: { left_pct: 5, resets_at: reset7d } })],
        agyLimits: null,
      },
      {
        machineId: 'macbook',
        machineName: 'macbook',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        fetchedAt: nowSec * 1000,
        rows: [rowBase({ agent: 'codex', id: 'own', limits_at: nowSec - 2 * 86_400, weekly: { left_pct: 90, resets_at: reset7d + 10 } })],
        agyLimits: null,
      },
    ],
    nowSec * 1000,
  );
  expect(codexWithLimitsAt.accounts).toHaveLength(1);
  expect(codexWithLimitsAt.accounts[0]!.row.weekly?.left_pct).toBe(5);

  // (1b) Codex WITHOUT limits_at (older cores): This Mac 5% left, macbook 90% left arriving later -> lower left_pct (5%) wins
  const codexNoLimitsAt = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: (nowSec - 60) * 1000,
        rows: [rowBase({ agent: 'codex', id: 'own', weekly: { left_pct: 5, resets_at: reset7d } })],
        agyLimits: null,
      },
      {
        machineId: 'macbook',
        machineName: 'macbook',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        fetchedAt: nowSec * 1000,
        rows: [rowBase({ agent: 'codex', id: 'own', weekly: { left_pct: 90, resets_at: reset7d + 10 } })],
        agyLimits: null,
      },
    ],
    nowSec * 1000,
  );
  expect(codexNoLimitsAt.accounts).toHaveLength(1);
  expect(codexNoLimitsAt.accounts[0]!.row.weekly?.left_pct).toBe(5);

  // (2a) Live empty Codex row on This Mac + cached 5% weekly row on macbook -> merged card shows 5% weekly row
  const liveEmptyVsCached = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [rowBase({ agent: 'codex', id: 'own' })],
        agyLimits: null,
      },
      {
        machineId: 'macbook',
        machineName: 'macbook',
        local: false,
        freshness: 'cached',
        cachedAt: (nowSec - 300) * 1000,
        rows: [rowBase({ agent: 'codex', id: 'own', limits_at: nowSec - 300, weekly: { left_pct: 5, resets_at: reset7d } })],
        agyLimits: null,
      },
    ],
    nowSec * 1000,
  );
  expect(liveEmptyVsCached.accounts).toHaveLength(1);
  expect(liveEmptyVsCached.accounts[0]!.row.weekly?.left_pct).toBe(5);

  // (2b) Live Claude row with 2-day-old limits_at + cached row with 5-min-old limits_at -> 5-min-old row wins
  const liveOldVsCachedFresh = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [rowBase({ agent: 'claude', id: 'own', limits_at: nowSec - 2 * 86_400, weekly: { left_pct: 85, resets_at: reset7d } })],
        agyLimits: null,
      },
      {
        machineId: 'macbook',
        machineName: 'macbook',
        local: false,
        freshness: 'cached',
        cachedAt: (nowSec - 300) * 1000,
        rows: [rowBase({ agent: 'claude', id: 'own', limits_at: nowSec - 300, weekly: { left_pct: 20, resets_at: reset7d + 15 } })],
        agyLimits: null,
      },
    ],
    nowSec * 1000,
  );
  expect(liveOldVsCachedFresh.accounts).toHaveLength(1);
  expect(liveOldVsCachedFresh.accounts[0]!.row.weekly?.left_pct).toBe(20);
  expect(liveOldVsCachedFresh.accounts[0]!.freshness).toBe('cached');
});

test('dedupeFleetLimits edge rules: S1 disjoint windows, S2 agy no-reset, S3 renamed own, S4/S5 local preservation, duplicate peer names', () => {
  const rowBase = (overrides: Partial<AccountUsage>): AccountUsage => ({
    agent: 'codex',
    id: 'own',
    today: 1000,
    week: 5000,
    partial: false,
    last_24h: { tokens: 1000, cost_micro: 100, unpriced: 0 },
    last_7d: { tokens: 5000, cost_micro: 500, unpriced: 0 },
    ...overrides,
  });

  const nowSec = 1_700_000_600;
  const reset5h = nowSec + 3 * 3600;
  const reset7d = nowSec + 4 * 86_400;

  // S1: session-only + weekly-only (no overlapping reset window) stay separate
  const disjointWindows = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [rowBase({ agent: 'codex', id: 'own', session: { left_pct: 60, resets_at: reset5h } })],
        agyLimits: null,
      },
      {
        machineId: 'macbook',
        machineName: 'macbook',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [rowBase({ agent: 'codex', id: 'own', weekly: { left_pct: 40, resets_at: reset7d } })],
        agyLimits: null,
      },
    ],
    nowSec * 1000,
  );
  expect(disjointWindows.accounts).toHaveLength(2);

  // S2: Antigravity cards with no reset timestamps and no fingerprints do NOT merge solely by group name
  const agyNoResets = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [],
        agyLimits: {
          updated_at: nowSec - 10,
          groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 80 }] }],
        },
      },
      {
        machineId: 'macbook',
        machineName: 'macbook',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [],
        agyLimits: {
          updated_at: nowSec - 5,
          groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 20 }] }],
        },
      },
    ],
    nowSec * 1000,
  );
  expect(agyNoResets.agy).toHaveLength(2);

  // S3 & S4: Local renamed `own` Codex ("Personal") merges with peer `own` ("Default"),
  // preserving local displayLabel, stable key, local: true, row.link, while taking fresher peer limits!
  const renamedOwn = dedupeFleetLimits(
    [
      {
        machineId: 'this-mac',
        machineName: 'This Mac',
        local: true,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        labels: [{ agent: 'codex', id: 'own', label: 'Personal', folder: '/tmp/codex', signed_in: 'yes', default: true }],
        rows: [
          rowBase({
            agent: 'codex',
            id: 'own',
            limits_at: nowSec - 120,
            weekly: { left_pct: 70, resets_at: reset7d },
            link: { target: '/opt/shared-codex', status: 'followed' },
          }),
        ],
        agyLimits: {
          updated_at: nowSec - 120,
          groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 80, resets_at: reset5h }] }],
        },
      },
      {
        machineId: 'macbook',
        machineName: 'macbook',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [
          rowBase({
            agent: 'codex',
            id: 'own',
            limits_at: nowSec - 10,
            weekly: { left_pct: 55, resets_at: reset7d + 20 },
          }),
        ],
        agyLimits: {
          updated_at: nowSec - 10,
          groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 50, resets_at: reset5h + 15 }] }],
        },
      },
    ],
    nowSec * 1000,
  );
  expect(renamedOwn.accounts).toHaveLength(1);
  expect(renamedOwn.accounts[0]!.displayLabel).toBe('Personal');
  expect(renamedOwn.accounts[0]!.key).toBe('codex:this-mac:own');
  expect(renamedOwn.accounts[0]!.local).toBe(true);
  expect(renamedOwn.accounts[0]!.hasLocal).toBe(true);
  expect(renamedOwn.accounts[0]!.row.link?.target).toBe('/opt/shared-codex');
  expect(renamedOwn.accounts[0]!.row.weekly?.left_pct).toBe(55);
  expect(renamedOwn.accounts[0]!.machineId).toBe('macbook');

  // S5: Merged agy group keeps hasLocal & machineIds including 'this-mac' even when peer snapshot is fresher
  expect(renamedOwn.agy).toHaveLength(1);
  expect(renamedOwn.agy[0]!.hasLocal).toBe(true);
  expect(renamedOwn.agy[0]!.machineIds).toEqual(['this-mac', 'macbook']);
  expect(renamedOwn.agy[0]!.machineId).toBe('macbook');

  // Duplicate peer display names: deduplicated by machineId so machines.length === 2
  const sameDisplayName = dedupeFleetLimits(
    [
      {
        machineId: 'peer-1',
        machineName: 'MacBook',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [rowBase({ agent: 'codex', id: 'own', limits_at: nowSec - 20, weekly: { left_pct: 60, resets_at: reset7d } })],
        agyLimits: null,
      },
      {
        machineId: 'peer-2',
        machineName: 'MacBook',
        local: false,
        freshness: 'live',
        cachedAt: nowSec * 1000,
        rows: [rowBase({ agent: 'codex', id: 'own', limits_at: nowSec - 10, weekly: { left_pct: 58, resets_at: reset7d + 5 } })],
        agyLimits: null,
      },
    ],
    nowSec * 1000,
  );
  expect(sameDisplayName.accounts).toHaveLength(1);
  expect(sameDisplayName.accounts[0]!.machineIds).toEqual(['peer-1', 'peer-2']);
  expect(sameDisplayName.accounts[0]!.machines).toHaveLength(2);
});

test('dedupeFleetLimits mixed core versions: updated core with limits_at beats older peer lacking limits_at in both input orders', () => {
  const rowBase = (overrides: Partial<AccountUsage>): AccountUsage => ({
    agent: 'codex',
    id: 'own',
    today: 1000,
    week: 5000,
    partial: false,
    last_24h: { tokens: 1000, cost_micro: 100, unpriced: 0 },
    last_7d: { tokens: 5000, cost_micro: 500, unpriced: 0 },
    ...overrides,
  });

  const nowSec = 1_700_000_600;
  const reset7d = nowSec + 4 * 86_400;

  const updatedLocal = {
    machineId: 'this-mac',
    machineName: 'This Mac',
    local: true,
    freshness: 'live' as const,
    cachedAt: (nowSec - 60) * 1000,
    rows: [rowBase({ agent: 'codex', id: 'own', limits_at: nowSec - 60, weekly: { left_pct: 5, resets_at: reset7d } })],
    agyLimits: null,
  };
  const olderPeer = {
    machineId: 'macbook',
    machineName: 'macbook',
    local: false,
    freshness: 'live' as const,
    cachedAt: nowSec * 1000,
    fetchedAt: nowSec * 1000,
    rows: [rowBase({ agent: 'codex', id: 'own', weekly: { left_pct: 90, resets_at: reset7d + 10 } })],
    agyLimits: null,
  };

  // Order 1: updated local first, older peer second
  const localFirst = dedupeFleetLimits([updatedLocal, olderPeer], nowSec * 1000);
  expect(localFirst.accounts).toHaveLength(1);
  expect(localFirst.accounts[0]!.row.weekly?.left_pct).toBe(5);

  // Order 2: older peer first, updated local second
  const peerFirst = dedupeFleetLimits([olderPeer, updatedLocal], nowSec * 1000);
  expect(peerFirst.accounts).toHaveLength(1);
  expect(peerFirst.accounts[0]!.row.weekly?.left_pct).toBe(5);
});
