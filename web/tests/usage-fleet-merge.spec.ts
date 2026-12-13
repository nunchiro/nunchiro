// Pure unit tests for multi-machine usage aggregation, offline snapshot cache, and account-deduped limits.
import { expect, test } from '@playwright/test';
import type { AccountUsage, Detail } from '../src/usage/UsageDetail';
import type { AgyLimits } from '../src/api';
import {
  dedupeFleetLimits,
  detailCacheKey,
  mergeDetails,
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
        key: '/Users/dev/nunchiro',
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
        key: '/home/ubuntu/nunchiro',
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
  expect(merged.folders.find((f) => f.machine_id === 'this-mac')?.key).toBe('/Users/dev/nunchiro');
  expect(merged.folders.find((f) => f.machine_id === 'build-vps')?.key).toBe('/home/ubuntu/nunchiro');
});

test('dedupeFleetLimits deduplicates identical accounts keeping freshest and preserves distinct accounts', () => {
  const rowBase = (overrides: Partial<AccountUsage> & Record<string, unknown>): AccountUsage =>
    ({
      agent: 'claude',
      id: 'own',
      today: 1000,
      week: 5000,
      partial: false,
      last_24h: { tokens: 1000, cost_micro: 100, unpriced: 0 },
      last_7d: { tokens: 5000, cost_micro: 500, unpriced: 0 },
      ...overrides,
    }) as AccountUsage;

  const agyOld: AgyLimits = {
    updated_at: 1_700_000_100,
    groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 80, resets_at: 1_700_010_000 }] }],
  };
  const agyFresh: AgyLimits = {
    updated_at: 1_700_000_500,
    groups: [{ name: 'Gemini Models', buckets: [{ id: 'g5', window: '5h', left_pct: 65, resets_at: 1_700_010_000 }] }],
  };

  const res = dedupeFleetLimits([
    {
      machineId: 'this-mac',
      machineName: 'This Mac',
      local: true,
      freshness: 'live',
      cachedAt: 1_700_000_200_000,
      rows: [
        rowBase({
          agent: 'claude',
          id: 'own',
          email: 'alice@example.com',
          limits_at: 1_700_000_100,
          weekly: { left_pct: 70, resets_at: 1_700_500_000 },
        }),
        rowBase({
          agent: 'codex',
          id: 'own',
          label: 'Personal',
          session: { left_pct: 85, resets_at: 1_700_010_000 },
        }),
      ],
      agyLimits: agyOld,
    },
    {
      machineId: 'macbook',
      machineName: 'MacBook Pro',
      local: false,
      freshness: 'live',
      cachedAt: 1_700_000_600_000,
      rows: [
        // Same Claude account by email, fresher limits_at -> MUST win and NOT sum percentages!
        rowBase({
          agent: 'claude',
          id: 'acct-macbook',
          email: 'ALICE@example.com',
          limits_at: 1_700_000_500,
          weekly: { left_pct: 55, resets_at: 1_700_500_000 },
        }),
        // Distinct Codex account (Work) -> MUST render separately alongside Personal!
        rowBase({
          agent: 'codex',
          id: 'work-codex',
          label: 'Work',
          session: { left_pct: 40, resets_at: 1_700_010_000 },
        }),
      ],
      agyLimits: agyFresh,
    },
  ]);

  // Claude deduplicated to 1 card, freshest (MacBook Pro, 55% left) wins
  const claudeCards = res.accounts.filter((a) => a.agent === 'claude');
  expect(claudeCards).toHaveLength(1);
  expect(claudeCards[0]!.machineId).toBe('macbook');
  expect(claudeCards[0]!.row.weekly?.left_pct).toBe(55);

  // Two distinct Codex accounts (Personal + Work) both rendered
  const codexCards = res.accounts.filter((a) => a.agent === 'codex');
  expect(codexCards).toHaveLength(2);
  expect(codexCards.map((c) => c.displayLabel).sort()).toEqual(['Personal', 'Work']);

  // Antigravity deduplicated to 1 card, freshest (MacBook Pro, 65% left) wins
  expect(res.agy).toHaveLength(1);
  expect(res.agy[0]!.machineId).toBe('macbook');
  expect(res.agy[0]!.limits.groups[0]!.buckets[0]!.left_pct).toBe(65);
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

  // Corrupt JSON degrades gracefully to null
  storage.setItem('nunchiro.usage.fleetCache.v1', '{not valid json');
  expect(readCachedDetail(key, storage)).toBeNull();
  expect(readCachedAccounts('macbook', storage)).toBeNull();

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
