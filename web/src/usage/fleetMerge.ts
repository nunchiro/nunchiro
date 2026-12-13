// Pure multi-machine Usage aggregation, bounded offline snapshot cache, and account-scoped Limits deduplication.
// Zero network calls, zero OAuth/Keychain reads (ADR 0001).
import type { Account, AccountAgent, AgyLimits } from '../api';
import type { Key } from '../i18n';
import type { AccountUsage, Bucket, Detail, Group, ProviderBreakdown, ProviderSplit, Sum } from './UsageDetail';

export const ALL_MACHINES = 'all' as const;
export type MachineScope = typeof ALL_MACHINES | string;
export type MachineFreshness = 'live' | 'cached' | 'offline';
export const REMOTE_USAGE_TIMEOUT_MS = 8_000;

export interface MachineDetailInput {
  machineId: string;
  machineName: string;
  local: boolean;
  detail: Detail;
}

export type FleetAccountRow = AccountUsage & {
  email?: string;
  account_email?: string;
  label?: string;
  account_label?: string;
  account_id?: string;
  fetched_at?: number;
  observed_at?: number;
};

export type FleetAgyLimits = AgyLimits & {
  account?: string;
  email?: string;
  label?: string;
  fetched_at?: number;
  observed_at?: number;
};

export interface FleetLimitsInput {
  machineId: string;
  machineName: string;
  local: boolean;
  freshness: MachineFreshness;
  cachedAt: number | null;
  rows: FleetAccountRow[];
  agyLimits: FleetAgyLimits | null;
  labels?: Account[];
}

export interface DedupedAccountLimit {
  key: string;
  accountKey: string;
  agent: AccountAgent;
  row: FleetAccountRow;
  displayLabel: string;
  machineId: string;
  machineName: string;
  local: boolean;
  freshness: MachineFreshness;
  cachedAt: number | null;
  observedAt: number | null;
}

export interface DedupedAgyLimit {
  key: string;
  accountKey: string;
  limits: FleetAgyLimits;
  accountLabel?: string;
  machineId: string;
  machineName: string;
  local: boolean;
  freshness: MachineFreshness;
  cachedAt: number | null;
  observedAt: number | null;
}

export interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
}

const safeInt = (v: unknown): number =>
  typeof v === 'number' && Number.isFinite(v) && v > 0 ? Math.min(Number.MAX_SAFE_INTEGER, Math.trunc(v)) : 0;

const addInt = (a: unknown, b: unknown): number => Math.min(Number.MAX_SAFE_INTEGER, safeInt(a) + safeInt(b));

const emptySum = (): Sum => ({
  tokens: 0,
  parts: [0, 0, 0, 0],
  cost_micro: 0,
  cache_saved_micro: 0,
  unpriced: 0,
  turns: 0,
});

function addSum(dst: Sum, src: Sum): void {
  dst.tokens = addInt(dst.tokens, src.tokens);
  const p = Array.isArray(src.parts) ? src.parts : [0, 0, 0, 0];
  dst.parts = [
    addInt(dst.parts[0], p[0]),
    addInt(dst.parts[1], p[1]),
    addInt(dst.parts[2], p[2]),
    addInt(dst.parts[3], p[3]),
  ];
  dst.cost_micro = addInt(dst.cost_micro, src.cost_micro);
  dst.cache_saved_micro = addInt(dst.cache_saved_micro, src.cache_saved_micro);
  dst.unpriced = addInt(dst.unpriced, src.unpriced);
  dst.turns = addInt(dst.turns, src.turns);
}

const emptySplit = (): ProviderSplit => ({ tokens: 0, cost_micro: 0, unpriced: 0 });

function addSplit(dst: ProviderSplit, src?: ProviderSplit): void {
  if (!src) return;
  dst.tokens = addInt(dst.tokens, src.tokens);
  dst.cost_micro = addInt(dst.cost_micro, src.cost_micro);
  dst.unpriced = addInt(dst.unpriced, src.unpriced);
}

const emptyBreakdown = (): ProviderBreakdown => ({
  claude: emptySplit(),
  codex: emptySplit(),
  antigravity: emptySplit(),
});

function addBreakdown(dst: ProviderBreakdown, src: Group): void {
  if (src.by_provider) {
    addSplit(dst.claude, src.by_provider.claude);
    addSplit(dst.codex, src.by_provider.codex);
    addSplit(dst.antigravity, src.by_provider.antigravity);
    return;
  }
  const split: ProviderSplit = {
    tokens: safeInt(src.tokens),
    cost_micro: safeInt(src.cost_micro),
    unpriced: safeInt(src.unpriced),
  };
  if (src.provider === 'antigravity') addSplit(dst.antigravity, split);
  else if (src.provider === 'codex' || src.agent === 'codex') addSplit(dst.codex, split);
  else addSplit(dst.claude, split);
}

/** Canonical provider identity for a model group; preserves explicit provider (including antigravity-served Claude/GPT). */
export function canonicalModelProvider(g: Group): string {
  if (typeof g.provider === 'string' && g.provider.trim().length > 0) return g.provider.trim();
  if (g.agent === 'codex') return 'codex';
  if (g.agent === 'claude') return 'claude';
  return 'claude';
}

function bucketKey(b: Bucket): string {
  if (b.hour != null) {
    return b.start > 0 ? `h:${Math.trunc(b.start)}` : `h:${Math.trunc(b.day)}:${b.hour}`;
  }
  if (b.span_days > 1) return `w:${Math.trunc(b.day)}:${b.span_days}`;
  return `d:${Math.trunc(b.day)}`;
}

/** Deterministically merge `Detail` snapshots across multiple machines. */
export function mergeDetails(inputs: MachineDetailInput[]): Detail | null {
  if (inputs.length === 0) return null;

  const days = Math.max(...inputs.map((i) => safeInt(i.detail.days)), 1);
  const partial = inputs.some((i) => Boolean(i.detail.partial));

  const total = emptySum();
  const agentMap = new Map<string, Group>();
  const modelMap = new Map<string, Group>();
  const folderMap = new Map<string, Group>();
  const sessionMap = new Map<string, Group>();
  const bucketMap = new Map<string, Bucket>();
  const dailyByDay = new Map<number, number>();
  const hours = new Array<number>(7 * 24).fill(0);
  let maxInputActiveDays = 0;

  for (const input of inputs) {
    const d = input.detail;
    addSum(total, d.total);
    maxInputActiveDays = Math.max(maxInputActiveDays, safeInt(d.active_days));

    for (const g of d.agents ?? []) {
      const key = g.key;
      let acc = agentMap.get(key);
      if (!acc) {
        acc = {
          ...emptySum(),
          key,
          sessions: 0,
          provider: g.provider ?? key,
          agent: g.agent,
        };
        agentMap.set(key, acc);
      }
      addSum(acc, g);
      acc.sessions = addInt(acc.sessions, g.sessions);
    }

    for (const m of d.models ?? []) {
      const prov = canonicalModelProvider(m);
      const mapKey = `${prov}\0${m.key}`;
      let acc = modelMap.get(mapKey);
      if (!acc) {
        acc = {
          ...emptySum(),
          key: m.key,
          sessions: 0,
          provider: prov,
          agent: prov === 'claude' || prov === 'codex' ? prov : undefined,
        };
        modelMap.set(mapKey, acc);
      }
      addSum(acc, m);
      acc.sessions = addInt(acc.sessions, m.sessions);
    }

    for (const f of d.folders ?? []) {
      const mapKey = `${input.machineId}\0${f.key}`;
      let acc = folderMap.get(mapKey);
      if (!acc) {
        acc = {
          ...emptySum(),
          key: f.key,
          sessions: 0,
          top_model: f.top_model,
          agent: f.agent,
          provider: f.provider,
          by_provider: emptyBreakdown(),
          machine: input.machineName,
          machine_id: input.machineId,
        };
        folderMap.set(mapKey, acc);
      }
      const prevTok = acc.tokens;
      addSum(acc, f);
      acc.sessions = addInt(acc.sessions, f.sessions);
      addBreakdown(acc.by_provider!, f);
      if (safeInt(f.tokens) > prevTok && f.top_model) acc.top_model = f.top_model;
    }

    for (const s of d.sessions ?? []) {
      const mapKey = `${input.machineId}\0${s.key}`;
      let acc = sessionMap.get(mapKey);
      if (!acc) {
        acc = {
          ...emptySum(),
          key: s.key,
          sessions: 0,
          top_model: s.top_model,
          agent: s.agent,
          provider: s.provider,
          account: s.account,
          cwd: s.cwd,
          machine: input.machineName,
          machine_id: input.machineId,
        };
        sessionMap.set(mapKey, acc);
      }
      addSum(acc, s);
      acc.sessions = addInt(acc.sessions, s.sessions);
    }

    for (const b of d.series ?? []) {
      const k = bucketKey(b);
      let acc = bucketMap.get(k);
      if (!acc) {
        acc = {
          start: b.start,
          span_secs: b.span_secs,
          hour: b.hour,
          day: b.day,
          span_days: b.span_days,
          claude: emptySplit(),
          codex: emptySplit(),
          antigravity: emptySplit(),
        };
        bucketMap.set(k, acc);
      }
      addSplit(acc.claude, b.claude);
      addSplit(acc.codex, b.codex);
      addSplit(acc.antigravity, b.antigravity);
    }

    if (Array.isArray(d.daily) && d.daily.length > 0) {
      const baseDay = Math.trunc(d.first_day || 0);
      for (let idx = 0; idx < d.daily.length; idx++) {
        const dayNum = baseDay + idx;
        dailyByDay.set(dayNum, addInt(dailyByDay.get(dayNum) ?? 0, d.daily[idx]));
      }
    }

    if (Array.isArray(d.hours)) {
      const len = Math.min(hours.length, d.hours.length);
      for (let idx = 0; idx < len; idx++) {
        hours[idx] = addInt(hours[idx], d.hours[idx]);
      }
    }
  }

  const series = [...bucketMap.values()].sort(
    (a, b) => a.start - b.start || a.day - b.day || (a.hour ?? -1) - (b.hour ?? -1),
  );

  let first_day = inputs[0]?.detail.first_day ?? 0;
  let daily: number[] = [];
  if (dailyByDay.size > 0) {
    const sortedDays = [...dailyByDay.keys()].sort((a, b) => a - b);
    const maxDay = sortedDays[sortedDays.length - 1]!;
    const minDay = Math.max(sortedDays[0]!, maxDay - 41);
    first_day = minDay;
    daily = [];
    for (let day = minDay; day <= maxDay; day++) {
      daily.push(dailyByDay.get(day) ?? 0);
    }
  }

  const activeSeriesDays =
    series.length > 0 && series.every((b) => b.span_days === 1 && b.hour == null)
      ? series.filter((b) => addInt(addInt(b.claude.tokens, b.codex.tokens), b.antigravity.tokens) > 0).length
      : null;

  const active_days =
    days === 1
      ? total.tokens > 0
        ? 1
        : 0
      : activeSeriesDays !== null
        ? Math.min(days, activeSeriesDays)
        : Math.min(days, Math.max(maxInputActiveDays, daily.filter((n) => n > 0).length));

  const agents = [...agentMap.values()].sort((a, b) => b.tokens - a.tokens || a.key.localeCompare(b.key));
  const models = [...modelMap.values()].sort(
    (a, b) => b.tokens - a.tokens || canonicalModelProvider(a).localeCompare(canonicalModelProvider(b)) || a.key.localeCompare(b.key),
  );
  const folders = [...folderMap.values()].sort(
    (a, b) => b.tokens - a.tokens || a.key.localeCompare(b.key) || (a.machine_id ?? '').localeCompare(b.machine_id ?? ''),
  );
  const sessions = [...sessionMap.values()].sort(
    (a, b) => b.tokens - a.tokens || a.key.localeCompare(b.key),
  );

  return {
    days,
    total,
    active_days,
    first_day,
    daily,
    hours,
    series,
    agents,
    models,
    folders,
    sessions,
    partial,
  };
}

// ---------------------------------------------------------------------------
// Account-Scoped Limits Deduplication
// ---------------------------------------------------------------------------

const GENERIC_LABELS = new Set(['default', 'your own', 'own']);

function normId(s: string | undefined | null): string {
  return typeof s === 'string' ? s.trim().toLowerCase() : '';
}

function toEpochMs(ts: number | undefined | null): number | null {
  if (typeof ts !== 'number' || !Number.isFinite(ts) || ts <= 0) return null;
  return ts < 1e12 ? Math.trunc(ts * 1000) : Math.trunc(ts);
}

function rowHasLimits(r: FleetAccountRow): boolean {
  return Boolean(r.session || r.weekly || (Array.isArray(r.extra_limits) && r.extra_limits.length > 0));
}

function rowObservedMs(r: FleetAccountRow): number | null {
  return toEpochMs(r.fetched_at) ?? toEpochMs(r.observed_at) ?? toEpochMs(r.limits_at);
}

function agyObservedMs(a: FleetAgyLimits): number | null {
  return toEpochMs(a.fetched_at) ?? toEpochMs(a.observed_at) ?? toEpochMs(a.updated_at);
}

interface FreshnessRank {
  hasData: boolean;
  observedAt: number | null;
  isLive: boolean;
  cachedAt: number;
  local: boolean;
  machineId: string;
}

function isFresherCandidate(cand: FreshnessRank, cur: FreshnessRank): boolean {
  if (cand.hasData !== cur.hasData) return cand.hasData;
  if (cand.observedAt !== null && cur.observedAt !== null && cand.observedAt !== cur.observedAt) {
    return cand.observedAt > cur.observedAt;
  }
  if (cand.isLive !== cur.isLive) return cand.isLive;
  const candTs = cand.observedAt ?? cand.cachedAt;
  const curTs = cur.observedAt ?? cur.cachedAt;
  if (candTs !== curTs) return candTs > curTs;
  if (cand.local !== cur.local) return cand.local;
  return cand.machineId.localeCompare(cur.machineId) < 0;
}

function resolveAccountIdentity(row: FleetAccountRow, labels?: Account[]): { accountKey: string; displayLabel: string } {
  const matchedLabel =
    row.id === 'own'
      ? labels?.find((a) => a.agent === row.agent && a.default)?.label
      : labels?.find((a) => a.agent === row.agent && a.id === row.id)?.label;
  const rawEmail = row.email ?? row.account_email;
  const rawLabel = row.label ?? row.account_label ?? matchedLabel;
  const email = normId(rawEmail);
  const extId = normId(row.account_id);
  const labelNorm = normId(rawLabel);

  const displayLabel =
    (typeof rawLabel === 'string' && rawLabel.trim()) ||
    (typeof rawEmail === 'string' && rawEmail.trim()) ||
    (row.id === 'own' ? 'Default' : row.id.slice(0, 8));

  if (email) return { accountKey: `email:${email}`, displayLabel };
  if (extId) return { accountKey: `acct:${extId}`, displayLabel };
  if (labelNorm && !GENERIC_LABELS.has(labelNorm)) return { accountKey: `label:${labelNorm}`, displayLabel };
  if (row.id === 'own') return { accountKey: 'own', displayLabel };
  return { accountKey: `id:${normId(row.id)}`, displayLabel };
}

function resolveAgyIdentity(agy: FleetAgyLimits): { accountKey: string; accountLabel?: string } {
  const email = normId(agy.email);
  const acct = normId(agy.account);
  const label = normId(agy.label);
  const accountLabel =
    (typeof agy.label === 'string' && agy.label.trim()) ||
    (typeof agy.email === 'string' && agy.email.trim()) ||
    (typeof agy.account === 'string' && agy.account.trim()) ||
    undefined;

  if (email) return { accountKey: `email:${email}`, accountLabel };
  if (acct) return { accountKey: `acct:${acct}`, accountLabel };
  if (label && !GENERIC_LABELS.has(label)) return { accountKey: `label:${label}`, accountLabel };
  return { accountKey: 'default', accountLabel };
}

/**
 * Deduplicate account-scoped limits (Claude, Codex, Antigravity) across the fleet.
 * Identical `(provider, accountKey)` collapses to ONE card keeping the freshest observation;
 * distinct accounts across machines each render once. Percentages are NEVER summed.
 */
export function dedupeFleetLimits(inputs: FleetLimitsInput[]): {
  accounts: DedupedAccountLimit[];
  agy: DedupedAgyLimit[];
} {
  const accountWinners = new Map<string, { item: DedupedAccountLimit; rank: FreshnessRank; order: number }>();
  const agyWinners = new Map<string, { item: DedupedAgyLimit; rank: FreshnessRank; order: number }>();
  let seq = 0;

  for (const input of inputs) {
    const isLive = input.freshness === 'live';
    const cachedAt = input.cachedAt ?? 0;

    for (const row of input.rows) {
      if (row.agent !== 'claude' && row.agent !== 'codex') continue;
      const { accountKey, displayLabel } = resolveAccountIdentity(row, input.labels);
      const key = `${row.agent}:${accountKey}`;
      const observedAt = rowObservedMs(row);
      const rank: FreshnessRank = {
        hasData: rowHasLimits(row),
        observedAt,
        isLive,
        cachedAt,
        local: input.local,
        machineId: input.machineId,
      };
      const item: DedupedAccountLimit = {
        key,
        accountKey,
        agent: row.agent,
        row,
        displayLabel,
        machineId: input.machineId,
        machineName: input.machineName,
        local: input.local,
        freshness: input.freshness,
        cachedAt: input.cachedAt,
        observedAt,
      };
      const existing = accountWinners.get(key);
      if (!existing) {
        accountWinners.set(key, { item, rank, order: seq++ });
      } else if (isFresherCandidate(rank, existing.rank)) {
        accountWinners.set(key, { item, rank, order: existing.order });
      }
    }

    if (input.agyLimits && Array.isArray(input.agyLimits.groups) && input.agyLimits.groups.length > 0) {
      const { accountKey, accountLabel } = resolveAgyIdentity(input.agyLimits);
      const key = `antigravity:${accountKey}`;
      const observedAt = agyObservedMs(input.agyLimits);
      const rank: FreshnessRank = {
        hasData: true,
        observedAt,
        isLive,
        cachedAt,
        local: input.local,
        machineId: input.machineId,
      };
      const item: DedupedAgyLimit = {
        key,
        accountKey,
        limits: input.agyLimits,
        accountLabel,
        machineId: input.machineId,
        machineName: input.machineName,
        local: input.local,
        freshness: input.freshness,
        cachedAt: input.cachedAt,
        observedAt,
      };
      const existing = agyWinners.get(key);
      if (!existing) {
        agyWinners.set(key, { item, rank, order: seq++ });
      } else if (isFresherCandidate(rank, existing.rank)) {
        agyWinners.set(key, { item, rank, order: existing.order });
      }
    }
  }

  const agentRank = (a: AccountAgent) => (a === 'claude' ? 0 : 1);
  const accounts = [...accountWinners.values()]
    .sort((a, b) => agentRank(a.item.agent) - agentRank(b.item.agent) || a.order - b.order)
    .map((e) => e.item);
  const agy = [...agyWinners.values()]
    .sort((a, b) => a.order - b.order)
    .map((e) => e.item);

  return { accounts, agy };
}

// ---------------------------------------------------------------------------
// Bounded Offline Snapshot Cache
// ---------------------------------------------------------------------------

export const FLEET_CACHE_KEY = 'nunchiro.usage.fleetCache.v1';
const MAX_DETAIL_ENTRIES = 64;
const MAX_ACCOUNT_ENTRIES = 32;

interface CachedDetailEntry {
  key: string;
  cachedAt: number;
  detail: Detail;
}

interface CachedAccountEntry {
  machineId: string;
  cachedAt: number;
  rows: FleetAccountRow[];
  agyLimits: FleetAgyLimits | null;
}

interface FleetCachePayload {
  v: 1;
  details: CachedDetailEntry[];
  accounts: CachedAccountEntry[];
}

const emptyCache = (): FleetCachePayload => ({ v: 1, details: [], accounts: [] });

function defaultStorage(): StorageLike | null {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : null;
  } catch {
    return null;
  }
}

function validDetail(d: unknown): d is Detail {
  if (!d || typeof d !== 'object') return false;
  const obj = d as Partial<Detail>;
  return (
    typeof obj.days === 'number' &&
    Boolean(obj.total && typeof obj.total === 'object' && typeof obj.total.tokens === 'number') &&
    Array.isArray(obj.agents) &&
    Array.isArray(obj.models) &&
    Array.isArray(obj.folders)
  );
}

function loadCache(storage?: StorageLike | null): FleetCachePayload {
  const store = storage === undefined ? defaultStorage() : storage;
  if (!store) return emptyCache();
  try {
    const raw = store.getItem(FLEET_CACHE_KEY);
    if (!raw) return emptyCache();
    const parsed = JSON.parse(raw) as Partial<FleetCachePayload>;
    if (!parsed || parsed.v !== 1) return emptyCache();
    const details = Array.isArray(parsed.details)
      ? parsed.details.filter(
          (e): e is CachedDetailEntry =>
            Boolean(e) &&
            typeof e.key === 'string' &&
            typeof e.cachedAt === 'number' &&
            Number.isFinite(e.cachedAt) &&
            validDetail(e.detail),
        )
      : [];
    const accounts = Array.isArray(parsed.accounts)
      ? parsed.accounts.filter(
          (e): e is CachedAccountEntry =>
            Boolean(e) &&
            typeof e.machineId === 'string' &&
            typeof e.cachedAt === 'number' &&
            Number.isFinite(e.cachedAt) &&
            Array.isArray(e.rows),
        )
      : [];
    return {
      v: 1,
      details: details.slice(0, MAX_DETAIL_ENTRIES),
      accounts: accounts.slice(0, MAX_ACCOUNT_ENTRIES),
    };
  } catch {
    return emptyCache();
  }
}

function saveCache(payload: FleetCachePayload, storage?: StorageLike | null): void {
  const store = storage === undefined ? defaultStorage() : storage;
  if (!store) return;
  try {
    store.setItem(FLEET_CACHE_KEY, JSON.stringify(payload));
  } catch {
    // Quota tight: trim older detail snapshots and retry once.
    try {
      const trimmed: FleetCachePayload = {
        v: 1,
        details: payload.details.slice(0, Math.max(4, Math.floor(payload.details.length / 2))),
        accounts: payload.accounts.slice(0, Math.max(4, Math.floor(payload.accounts.length / 2))),
      };
      store.setItem(FLEET_CACHE_KEY, JSON.stringify(trimmed));
    } catch {
      // Storage unavailable or full: stay functional in memory.
    }
  }
}

export function detailCacheKey(machineId: string, days: string | number, source: string, account = ''): string {
  return `${machineId}|${days}|${source}|${account}`;
}

export function readCachedDetail(
  key: string,
  storage?: StorageLike | null,
): { detail: Detail; cachedAt: number } | null {
  const entry = loadCache(storage).details.find((e) => e.key === key);
  return entry ? { detail: entry.detail, cachedAt: entry.cachedAt } : null;
}

export function writeCachedDetail(
  key: string,
  detail: Detail,
  cachedAt: number,
  storage?: StorageLike | null,
): void {
  if (!validDetail(detail) || !Number.isFinite(cachedAt)) return;
  const cache = loadCache(storage);
  const nextDetails = [{ key, cachedAt, detail }, ...cache.details.filter((e) => e.key !== key)]
    .sort((a, b) => b.cachedAt - a.cachedAt)
    .slice(0, MAX_DETAIL_ENTRIES);
  saveCache({ ...cache, details: nextDetails }, storage);
}

export function readCachedAccounts(
  machineId: string,
  storage?: StorageLike | null,
): { rows: FleetAccountRow[]; agyLimits: FleetAgyLimits | null; cachedAt: number } | null {
  const entry = loadCache(storage).accounts.find((e) => e.machineId === machineId);
  return entry ? { rows: entry.rows, agyLimits: entry.agyLimits ?? null, cachedAt: entry.cachedAt } : null;
}

export function writeCachedAccounts(
  machineId: string,
  rows: FleetAccountRow[],
  agyLimits: FleetAgyLimits | null,
  cachedAt: number,
  storage?: StorageLike | null,
): void {
  if (!Array.isArray(rows) || !Number.isFinite(cachedAt)) return;
  const cache = loadCache(storage);
  const nextAccounts = [
    { machineId, cachedAt, rows, agyLimits: agyLimits ?? null },
    ...cache.accounts.filter((e) => e.machineId !== machineId),
  ]
    .sort((a, b) => b.cachedAt - a.cachedAt)
    .slice(0, MAX_ACCOUNT_ENTRIES);
  saveCache({ ...cache, accounts: nextAccounts }, storage);
}

// ---------------------------------------------------------------------------
// Bounded Per-Machine Timeout & Freshness Formatting
// ---------------------------------------------------------------------------

export function withTimeout<T>(promise: Promise<T>, ms: number, message = 'machine request timed out'): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(message)), ms);
    promise.then(
      (v) => {
        clearTimeout(timer);
        resolve(v);
      },
      (err) => {
        clearTimeout(timer);
        reject(err);
      },
    );
  });
}

export function formatCacheAge(
  cachedAt: number,
  now: number,
  t: (key: Key, args?: Record<string, string | number>) => string,
): string {
  const deltaSec = Math.max(0, Math.floor((now - cachedAt) / 1000));
  if (deltaSec < 60) return t('usage.v5.fleet.ageNow');
  const mins = Math.floor(deltaSec / 60);
  if (mins < 60) return t('usage.v5.fleet.ageMin', { n: mins });
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return t('usage.v5.fleet.ageHour', { n: hrs });
  const days = Math.floor(hrs / 24);
  return t('usage.v5.fleet.ageDay', { n: days });
}
