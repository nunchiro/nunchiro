// Pure multi-machine Usage aggregation, bounded offline snapshot cache, and per-machine Limits collation.
// Zero network calls, zero OAuth/Keychain reads (ADR 0001).
import type { Account, AccountAgent, AgyLimits } from '../api';
import { agyBucketLive } from '../chrome/usageWindows';
import type { Key } from '../i18n';
import type { AccountUsage, Bucket, Detail, Group, ProviderBreakdown, ProviderSplit, Sum } from './UsageDetail';

export const ALL_MACHINES = 'all' as const;
export type MachineScope = typeof ALL_MACHINES | string;
export type MachineFreshness = 'live' | 'cached' | 'offline' | 'loading' | 'error';
export const REMOTE_USAGE_TIMEOUT_MS = 8_000;
/** Live remote snapshots age to cached/stale after 2 minutes without a fresh reply. */
export const LIVE_STALE_AFTER_MS = 2 * 60_000;
/** Strict total byte budget for persisted fleet cache in localStorage. */
export const FLEET_CACHE_MAX_BYTES = 512 * 1024;

export interface MachineDetailInput {
  machineId: string;
  machineName: string;
  local: boolean;
  detail: Detail;
}

export type FleetAccountRow = AccountUsage;
export type FleetAgyLimits = AgyLimits;

export interface FleetLimitsInput {
  machineId: string;
  machineName: string;
  local: boolean;
  freshness: MachineFreshness;
  cachedAt: number | null;
  fetchedAt?: number | null;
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
  machines: string[];
  machineIds: string[];
  /** The account's own name on each of its Macs, as `usage_detail` takes it ("claude:own"). */
  on: Record<string, string>;
  local: boolean;
  hasLocal: boolean;
  freshness: MachineFreshness;
  cachedAt: number | null;
  observedAt: number | null;
  /** When the newest read that stopped early was made, on any of its Macs. */
  partialAt: number | null;
}

export interface DedupedAgyLimit {
  key: string;
  accountKey: string;
  limits: FleetAgyLimits;
  accountLabel?: string;
  machineId: string;
  machineName: string;
  machines: string[];
  machineIds: string[];
  local: boolean;
  hasLocal: boolean;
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

function bucketSpanSecs(b: Bucket): number {
  if (b.span_secs > 0) return b.span_secs;
  if (b.hour != null) return 3600;
  return Math.max(1, b.span_days || 1) * 86_400;
}

function bucketKey(b: Bucket): string {
  if (b.hour != null) {
    return b.start > 0 ? `h:${Math.trunc(b.start)}` : `h:${Math.trunc(b.day)}:${b.hour}`;
  }
  if (b.span_days > 1) return `w:${Math.trunc(b.day)}:${b.span_days}`;
  return `d:${Math.trunc(b.day)}`;
}

function buildEpochGrid(inputs: MachineDetailInput[]): Bucket[] | null {
  const refInput =
    inputs.find((i) => i.local && Array.isArray(i.detail.series) && i.detail.series.length > 0) ??
    inputs.find((i) => Array.isArray(i.detail.series) && i.detail.series.length > 0);
  if (!refInput || !refInput.detail.series || refInput.detail.series.length === 0) return null;
  if (!refInput.detail.series.every((b) => b.start > 0)) return null;

  const byStart = new Map<number, Bucket>();
  for (const b of refInput.detail.series) {
    const start = Math.trunc(b.start);
    if (!byStart.has(start)) {
      byStart.set(start, {
        start,
        span_secs: bucketSpanSecs(b),
        hour: b.hour,
        day: b.day,
        span_days: b.span_days,
        claude: emptySplit(),
        codex: emptySplit(),
        antigravity: emptySplit(),
      });
    }
  }
  return [...byStart.values()].sort((a, b) => a.start - b.start || a.day - b.day || (a.hour ?? -1) - (b.hour ?? -1));
}

function findGridSlot(grid: Bucket[], b: Bucket): Bucket {
  const span = bucketSpanSecs(b);
  const mid = b.start + span / 2;
  for (const slot of grid) {
    const slotEnd = slot.start + bucketSpanSecs(slot);
    if (mid >= slot.start && mid < slotEnd) return slot;
  }
  const first = grid[0]!;
  if (mid < first.start) return first;
  const last = grid[grid.length - 1]!;
  if (mid >= last.start + bucketSpanSecs(last)) return last;
  let best = first;
  let bestDist = Math.abs(mid - (first.start + bucketSpanSecs(first) / 2));
  for (let i = 1; i < grid.length; i++) {
    const slot = grid[i]!;
    const dist = Math.abs(mid - (slot.start + bucketSpanSecs(slot) / 2));
    if (dist < bestDist) {
      best = slot;
      bestDist = dist;
    }
  }
  return best;
}

const inWeeksOf = (series: Bucket[]) => series.some((b) => b.span_days > 1);

/** Whether a Mac counts the same weeks as the grid, by their days: an older version has the short week at the other end, and
 *  kept numbers of an earlier day, or a Mac where it is still yesterday, end earlier. The start is no measure, because
 *  another time zone moves it. */
function sameWeeks(grid: Bucket[], series: Bucket[]): boolean {
  return series.length === grid.length && series.every((b, i) => b.day === grid[i]!.day && b.span_days === grid[i]!.span_days);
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
  const epochGrid = buildEpochGrid(inputs);
  const bucketMap = new Map<string, Bucket>();
  const dailyByDay = new Map<number, number>();
  const hours = new Array<number>(7 * 24).fill(0);
  const weeksWithout: string[] = [];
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

    const sent = d.series ?? [];
    const inWeeks = sent.length > 0 && (!epochGrid || !inWeeksOf(epochGrid) || sameWeeks(epochGrid, sent));
    // A Mac without numbers is not missed.
    if (!inWeeks && d.total.tokens > 0) weeksWithout.push(input.machineName);
    for (const b of inWeeks ? (d.series ?? []) : []) {
      if (epochGrid && epochGrid.length > 0 && b.start > 0) {
        const slot = findGridSlot(epochGrid, b);
        addSplit(slot.claude, b.claude);
        addSplit(slot.codex, b.codex);
        addSplit(slot.antigravity, b.antigravity);
        continue;
      }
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

  const series = epochGrid
    ? epochGrid
    : [...bucketMap.values()].sort(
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
    ...(weeksWithout.length > 0 ? { weeks_without: weeksWithout } : {}),
  };
}

// ---------------------------------------------------------------------------
// Per-Machine Limits Collation, Freshness Aging & Expired Window Pruning
// ---------------------------------------------------------------------------

/** Age a live remote snapshot to `'cached'` after `staleAfterMs` without a fresh reply. */
export function effectiveFreshness(
  freshness: MachineFreshness,
  fetchedAt: number | null | undefined,
  now: number,
  staleAfterMs = LIVE_STALE_AFTER_MS,
): MachineFreshness {
  if (freshness === 'live' && typeof fetchedAt === 'number' && Number.isFinite(fetchedAt) && now - fetchedAt > staleAfterMs) {
    return 'cached';
  }
  return freshness;
}

function toEpochMs(ts: number | undefined | null): number | null {
  if (typeof ts !== 'number' || !Number.isFinite(ts) || ts <= 0) return null;
  return ts < 1e12 ? Math.trunc(ts * 1000) : Math.trunc(ts);
}

function rowHasLimits(r: FleetAccountRow): boolean {
  return Boolean(r.session || r.weekly || (Array.isArray(r.extra_limits) && r.extra_limits.length > 0));
}

function pruneExpiredRow(row: FleetAccountRow, nowSec: number): FleetAccountRow {
  const session = row.session && (row.session.resets_at <= 0 || row.session.resets_at >= nowSec) ? row.session : undefined;
  const weekly = row.weekly && (row.weekly.resets_at <= 0 || row.weekly.resets_at >= nowSec) ? row.weekly : undefined;
  const extra_limits = Array.isArray(row.extra_limits)
    ? row.extra_limits.filter((ex) => ex.limit.resets_at <= 0 || ex.limit.resets_at >= nowSec)
    : row.extra_limits;
  return {
    ...row,
    session,
    weekly,
    extra_limits,
  };
}

function pruneExpiredAgy(agy: FleetAgyLimits, nowSec: number): FleetAgyLimits | null {
  if (!Array.isArray(agy.groups)) return null;
  const groups = agy.groups
    .map((g) => ({
      ...g,
      buckets: g.buckets.filter((b) => agyBucketLive(b, agy.updated_at, nowSec)),
    }))
    .filter((g) => g.buckets.length > 0);
  if (groups.length === 0) return null;
  return { ...agy, groups };
}

interface FreshnessRank {
  isLive: boolean;
  hasData: boolean;
  observedAt: number | null;
  minLeftPct: number | null;
  cachedAt: number;
  local: boolean;
  machineId: string;
}

function rowMinLeftPct(r: FleetAccountRow): number | null {
  const vals: number[] = [];
  if (r.session && Number.isFinite(r.session.left_pct)) vals.push(r.session.left_pct);
  if (r.weekly && Number.isFinite(r.weekly.left_pct)) vals.push(r.weekly.left_pct);
  if (Array.isArray(r.extra_limits)) {
    for (const ex of r.extra_limits) {
      if (Number.isFinite(ex.limit.left_pct)) vals.push(ex.limit.left_pct);
    }
  }
  return vals.length > 0 ? Math.min(...vals) : null;
}

function isFresherCandidate(cand: FreshnessRank, cur: FreshnessRank): boolean {
  // Prefer live over cached ONLY when comparing two snapshots of the same machine.
  if (cand.machineId === cur.machineId && cand.isLive !== cur.isLive) return cand.isLive;
  // Across machines, non-empty limit data always beats an empty row.
  if (cand.hasData !== cur.hasData) return cand.hasData;
  // Newest observation timestamp wins across machines even if cached from an offline peer.
  if (cand.observedAt !== null && cur.observedAt !== null && cand.observedAt !== cur.observedAt) {
    return cand.observedAt > cur.observedAt;
  }
  // Fallback when either row lacks `limits_at` (older or mixed core versions): within a matching reset window, prefer lower left_pct (more used / safer).
  if (
    (cand.observedAt === null || cur.observedAt === null) &&
    cand.hasData &&
    cur.hasData &&
    cand.minLeftPct !== null &&
    cur.minLeftPct !== null &&
    cand.minLeftPct !== cur.minLeftPct
  ) {
    return cand.minLeftPct < cur.minLeftPct;
  }
  const candTs = cand.observedAt ?? cand.cachedAt;
  const curTs = cur.observedAt ?? cur.cachedAt;
  if (candTs !== curTs) return candTs > curTs;
  if (cand.isLive !== cur.isLive) return cand.isLive;
  if (cand.local !== cur.local) return cand.local;
  return cand.machineId.localeCompare(cur.machineId) < 0;
}

function resolveDisplayLabel(row: FleetAccountRow, labels?: Account[]): string {
  const matchedLabel =
    row.id === 'own'
      ? labels?.find((a) => a.agent === row.agent && a.default)?.label
      : labels?.find((a) => a.agent === row.agent && a.id === row.id)?.label;
  if (typeof matchedLabel === 'string' && matchedLabel.trim()) return matchedLabel.trim();
  return row.id === 'own' ? 'Default' : row.id.slice(0, 8);
}

/** Clock/rounding tolerance (seconds) when matching window reset timestamps across machines. */
const RESET_MATCH_TOLERANCE_SEC = 120;

function normalizeLabel(label: string): string {
  return label.trim().toLowerCase();
}

function normFingerprint(fp: string | undefined | null): string | null {
  if (typeof fp !== 'string') return null;
  const trimmed = fp.trim().toLowerCase();
  return trimmed.length > 0 ? trimmed : null;
}

function validReset(ts: number | undefined | null): number | null {
  return typeof ts === 'number' && Number.isFinite(ts) && ts > 0 ? ts : null;
}

/** How many limits of both rows have the same reset time; null when one of them has another time. */
function sameResets(a: FleetAccountRow, b: FleetAccountRow): number | null {
  let overlap = 0;
  const checkWindow = (raRaw: number | undefined | null, rbRaw: number | undefined | null): boolean => {
    const ra = validReset(raRaw);
    const rb = validReset(rbRaw);
    if (ra === null || rb === null) return true;
    if (Math.abs(ra - rb) > RESET_MATCH_TOLERANCE_SEC) return false;
    overlap += 1;
    return true;
  };
  if (!checkWindow(a.weekly?.resets_at, b.weekly?.resets_at)) return null;
  if (!checkWindow(a.session?.resets_at, b.session?.resets_at)) return null;

  const extraA = a.extra_limits ?? [];
  const extraB = b.extra_limits ?? [];
  for (const ea of extraA) {
    const eb = extraB.find((x) => x.key === ea.key);
    if (eb && !checkWindow(ea.limit.resets_at, eb.limit.resets_at)) return null;
  }
  return overlap;
}

export interface AccountRead {
  machineId: string;
  row: FleetAccountRow;
}

/** The Macs to name when `read` can still be the `chosen` account (its reads on other Macs): those whose own read stopped
 *  early, on either side. None when a reset time or a fingerprint shows two accounts. */
export function incompleteReads(read: AccountRead, chosen: AccountRead[]): string[] {
  const other = ({ row: c }: AccountRead) => {
    const [a, b] = [normFingerprint(read.row.account_fingerprint), normFingerprint(c.account_fingerprint)];
    return read.row.agent !== c.agent || sameResets(read.row, c) === null || Boolean(a && b && a !== b);
  };
  if (chosen.length === 0 || chosen.some(other)) return [];
  return [read, ...chosen].filter((r) => r.row.partial).map((r) => r.machineId);
}

function accountsCanMerge(a: DedupedAccountLimit, b: DedupedAccountLimit): boolean {
  if (a.agent !== b.agent) return false;
  if (a.machineId === b.machineId) return a.row.id === b.row.id;

  // Check reset-window conflicts first: incompatible resets_at on the same window kind always stay separate,
  // even when fingerprints match (guards against stale or colliding fingerprints).
  const overlap = sameResets(a.row, b.row);
  if (overlap === null) return false;

  const fpA = normFingerprint(a.row.account_fingerprint);
  const fpB = normFingerprint(b.row.account_fingerprint);
  if (fpA && fpB) return fpA === fpB;

  // Match default `own` rows across machines by id even if one machine renamed its local label.
  const bothOwn = a.row.id === 'own' && b.row.id === 'own';
  if (!bothOwn && normalizeLabel(a.displayLabel) !== normalizeLabel(b.displayLabel)) return false;

  // When both rows carry limit windows, require at least one overlapping agreeing reset window.
  if (rowHasLimits(a.row) && rowHasLimits(b.row) && overlap === 0) return false;
  return true;
}

function agyBucketResetMap(limits: FleetAgyLimits): Map<string, number> {
  const out = new Map<string, number>();
  for (const g of limits.groups) {
    const gKey = normalizeLabel(g.name);
    for (const b of g.buckets) {
      if (b.disabled) continue;
      const r = validReset(b.resets_at);
      if (r !== null) out.set(`${gKey}\0${b.id}\0${b.window}`, r);
    }
  }
  return out;
}

function agyCanMerge(a: DedupedAgyLimit, b: DedupedAgyLimit): boolean {
  if (a.machineId === b.machineId) return true;

  const resetsA = agyBucketResetMap(a.limits);
  const resetsB = agyBucketResetMap(b.limits);
  let overlap = 0;
  for (const [k, ra] of resetsA) {
    const rb = resetsB.get(k);
    if (rb !== undefined) {
      if (Math.abs(ra - rb) > RESET_MATCH_TOLERANCE_SEC) return false;
      overlap += 1;
    }
  }

  const fpA = normFingerprint(a.limits.account_fingerprint);
  const fpB = normFingerprint(b.limits.account_fingerprint);
  if (fpA && fpB) return fpA === fpB;

  return overlap > 0;
}

function addMachineEntry(
  ids: string[],
  names: string[],
  machineId: string,
  machineName: string,
): { machineIds: string[]; machines: string[] } {
  if (ids.includes(machineId)) return { machineIds: ids, machines: names };
  return { machineIds: [...ids, machineId], machines: [...names, machineName] };
}

/**
 * Collate and deduplicate account-scoped limits (Claude, Codex, Antigravity) across the fleet.
 * Incompatible reset timestamps (> ±120s on the same window kind) always stay separate, taking
 * priority even over matching fingerprints. Otherwise, same-account cards across machines merge
 * when their verified `account_fingerprint` matches, or (when unavailable) when `(agent,
 * normalized displayLabel)` matches and overlapping reset timestamps agree within ±120s — keeping
 * the single freshest snapshot (never summing percentages) while preserving distinct accounts as
 * separate cards.
 */
export function dedupeFleetLimits(
  inputs: FleetLimitsInput[],
  now = Date.now(),
): {
  accounts: DedupedAccountLimit[];
  agy: DedupedAgyLimit[];
} {
  const nowSec = now / 1000;
  const accountGroups: { item: DedupedAccountLimit; rank: FreshnessRank; order: number; members: DedupedAccountLimit[] }[] = [];
  const agyGroups: { item: DedupedAgyLimit; rank: FreshnessRank; order: number; members: DedupedAgyLimit[] }[] = [];
  let seq = 0;

  for (const input of inputs) {
    const effFreshness = input.local
      ? input.freshness
      : effectiveFreshness(input.freshness, input.fetchedAt, now);
    const isLive = effFreshness === 'live';
    const cachedAt = input.cachedAt ?? input.fetchedAt ?? 0;

    for (const rawRow of input.rows) {
      if (rawRow.agent !== 'claude' && rawRow.agent !== 'codex') continue;
      const row = isLive ? rawRow : pruneExpiredRow(rawRow, nowSec);
      const displayLabel = resolveDisplayLabel(row, input.labels);
      const accountKey = `${input.machineId}:${row.id}`;
      const key = `${row.agent}:${input.machineId}:${row.id}`;
      const observedAt = toEpochMs(row.limits_at);
      const rank: FreshnessRank = {
        isLive,
        hasData: rowHasLimits(row),
        observedAt,
        minLeftPct: rowMinLeftPct(row),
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
        machines: [input.machineName],
        machineIds: [input.machineId],
        on: { [input.machineId]: `${row.agent}:${row.id}` },
        local: input.local,
        hasLocal: input.local,
        freshness: effFreshness,
        cachedAt: input.cachedAt ?? input.fetchedAt ?? null,
        observedAt,
        partialAt: row.partial ? (input.cachedAt ?? input.fetchedAt ?? now) : null,
      };
      const existing = accountGroups.find((g) => g.members.every((m) => accountsCanMerge(item, m)));
      if (!existing) {
        accountGroups.push({ item, rank, order: seq++, members: [item] });
      } else {
        existing.members.push(item);
        const { machineIds, machines } = addMachineEntry(
          existing.item.machineIds,
          existing.item.machines,
          input.machineId,
          input.machineName,
        );
        const on = { ...existing.item.on, ...item.on };
        if (isFresherCandidate(rank, existing.rank)) {
          existing.item = { ...item, machines, machineIds, on };
          existing.rank = rank;
        } else {
          existing.item = { ...existing.item, machines, machineIds, on };
        }
      }
    }

    if (input.agyLimits && Array.isArray(input.agyLimits.groups) && input.agyLimits.groups.length > 0) {
      const agyLimits = isLive ? input.agyLimits : pruneExpiredAgy(input.agyLimits, nowSec);
      if (agyLimits && agyLimits.groups.length > 0) {
        const accountKey = input.machineId;
        const key = `antigravity:${input.machineId}`;
        const observedAt = toEpochMs(agyLimits.updated_at);
        const rank: FreshnessRank = {
          isLive,
          hasData: true,
          observedAt,
          minLeftPct: null,
          cachedAt,
          local: input.local,
          machineId: input.machineId,
        };
        const item: DedupedAgyLimit = {
          key,
          accountKey,
          limits: agyLimits,
          machineId: input.machineId,
          machineName: input.machineName,
          machines: [input.machineName],
          machineIds: [input.machineId],
          local: input.local,
          hasLocal: input.local,
          freshness: effFreshness,
          cachedAt: input.cachedAt ?? input.fetchedAt ?? null,
          observedAt,
        };
        const existing = agyGroups.find((g) => g.members.every((m) => agyCanMerge(item, m)));
        if (!existing) {
          agyGroups.push({ item, rank, order: seq++, members: [item] });
        } else {
          existing.members.push(item);
          const { machineIds, machines } = addMachineEntry(
            existing.item.machineIds,
            existing.item.machines,
            input.machineId,
            input.machineName,
          );
          if (isFresherCandidate(rank, existing.rank)) {
            existing.item = { ...item, machines, machineIds };
            existing.rank = rank;
          } else {
            existing.item = { ...existing.item, machines, machineIds };
          }
        }
      }
    }
  }

  const agentRank = (a: AccountAgent) => (a === 'claude' ? 0 : 1);
  const accounts = accountGroups
    .sort((a, b) => agentRank(a.item.agent) - agentRank(b.item.agent) || a.order - b.order)
    .map((e) => {
      // The numbers come from one Mac, but what another one could not read stays unread.
      const cut = e.members.flatMap((m) => m.partialAt ?? []);
      const item: DedupedAccountLimit = cut.length > 0 ? { ...e.item, row: { ...e.item.row, partial: true }, partialAt: Math.max(...cut) } : e.item;
      const localMember = e.members.find((m) => m.local);
      if (!localMember) return item;
      if (item.local) return { ...item, hasLocal: true };
      // Preserve local identity (key, displayLabel, row.id, symlink/link note) and local controls
      // while taking only the freshest limit values + freshness badge from the winning snapshot.
      const mergedRow: FleetAccountRow = {
        ...localMember.row,
        partial: item.row.partial,
        session: e.item.row.session,
        weekly: e.item.row.weekly,
        extra_limits: e.item.row.extra_limits,
        // Each time goes with its number, also when the other Mac has none: a time of this Mac would make it look new.
        limits_at: e.item.row.limits_at,
        session_at: e.item.row.session_at,
        weekly_at: e.item.row.weekly_at,
        limit_resets: e.item.row.limit_resets,
        account_fingerprint: e.item.row.account_fingerprint ?? localMember.row.account_fingerprint,
      };
      return {
        ...item,
        key: localMember.key,
        accountKey: localMember.accountKey,
        displayLabel: localMember.displayLabel,
        row: mergedRow,
        local: true,
        hasLocal: true,
      };
    });
  const agy = agyGroups
    .sort((a, b) => a.order - b.order)
    .map((e) => {
      const localMember = e.members.find((m) => m.local);
      if (!localMember) return e.item;
      return {
        ...e.item,
        key: localMember.key,
        accountKey: localMember.accountKey,
        hasLocal: true,
      };
    });

  return { accounts, agy };
}

// ---------------------------------------------------------------------------
// Bounded Offline Snapshot Cache (sanitized, byte-budgeted, in-memory synced)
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

// Module-level parsed cache keyed by StorageLike so render paths never call JSON.parse.
const memCache = new WeakMap<StorageLike, FleetCachePayload>();
let storageListenerBound = false;

function defaultStorage(): StorageLike | null {
  try {
    if (typeof localStorage === 'undefined') return null;
    if (!storageListenerBound && typeof window !== 'undefined' && typeof window.addEventListener === 'function') {
      storageListenerBound = true;
      window.addEventListener('storage', (e) => {
        if (e.key === null || e.key === FLEET_CACHE_KEY) {
          memCache.delete(localStorage);
        }
      });
    }
    return localStorage;
  } catch {
    return null;
  }
}

function byteLength(s: string): number {
  if (typeof TextEncoder !== 'undefined') return new TextEncoder().encode(s).length;
  return s.length * 2;
}

function sanitizeFolderKey(raw: string): string {
  const trimmed = raw.trim().replace(/\/+$/, '');
  if (!trimmed) return '';
  const wt = /(?:^|\/)([^/]+\/\.?worktrees?\/[^/]+)(?:\/.*)?$/.exec(trimmed);
  if (wt && wt[1]) return wt[1];
  const idx = trimmed.lastIndexOf('/');
  return idx >= 0 ? trimmed.slice(idx + 1) : trimmed;
}

function sanitizeGroup(g: Group, stripFolderPath: boolean): Group {
  const { cwd: _cwd, ...rest } = g;
  return stripFolderPath ? { ...rest, key: sanitizeFolderKey(g.key) } : rest;
}

function sanitizeDetailForCache(detail: Detail): Detail {
  return {
    ...detail,
    agents: (detail.agents ?? []).map((g) => sanitizeGroup(g, false)),
    models: (detail.models ?? []).map((g) => sanitizeGroup(g, false)),
    folders: (detail.folders ?? []).map((g) => sanitizeGroup(g, true)),
    sessions: [],
  };
}

function sanitizeRowForCache(row: FleetAccountRow): FleetAccountRow {
  const { link: _link, ...rest } = row;
  return rest;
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

function evictOldestEntry(payload: FleetCachePayload): boolean {
  const dLen = payload.details.length;
  const aLen = payload.accounts.length;
  if (dLen === 0 && aLen === 0) return false;
  if (dLen > 0 && aLen === 0) {
    payload.details.pop();
    return true;
  }
  if (aLen > 0 && dLen === 0) {
    payload.accounts.pop();
    return true;
  }
  const oldestDetail = payload.details[dLen - 1]!;
  const oldestAccount = payload.accounts[aLen - 1]!;
  if (oldestDetail.cachedAt <= oldestAccount.cachedAt) {
    payload.details.pop();
  } else {
    payload.accounts.pop();
  }
  return true;
}

function trimToByteBudget(payload: FleetCachePayload, maxBytes = FLEET_CACHE_MAX_BYTES): FleetCachePayload {
  const next: FleetCachePayload = {
    v: 1,
    details: [...payload.details].sort((a, b) => b.cachedAt - a.cachedAt).slice(0, MAX_DETAIL_ENTRIES),
    accounts: [...payload.accounts].sort((a, b) => b.cachedAt - a.cachedAt).slice(0, MAX_ACCOUNT_ENTRIES),
  };
  let serialized = JSON.stringify(next);
  while (byteLength(serialized) > maxBytes && evictOldestEntry(next)) {
    serialized = JSON.stringify(next);
  }
  return next;
}

function loadCache(storage?: StorageLike | null): FleetCachePayload {
  const store = storage === undefined ? defaultStorage() : storage;
  if (!store) return emptyCache();
  const cached = memCache.get(store);
  if (cached) return cached;
  try {
    const raw = store.getItem(FLEET_CACHE_KEY);
    if (!raw) {
      const empty = emptyCache();
      memCache.set(store, empty);
      return empty;
    }
    const parsed = JSON.parse(raw) as Partial<FleetCachePayload>;
    if (!parsed || parsed.v !== 1) {
      const empty = emptyCache();
      memCache.set(store, empty);
      return empty;
    }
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
    const loaded: FleetCachePayload = {
      v: 1,
      details: details.slice(0, MAX_DETAIL_ENTRIES),
      accounts: accounts.slice(0, MAX_ACCOUNT_ENTRIES),
    };
    memCache.set(store, loaded);
    return loaded;
  } catch {
    return emptyCache();
  }
}

function saveCache(payload: FleetCachePayload, storage?: StorageLike | null): void {
  const store = storage === undefined ? defaultStorage() : storage;
  if (!store) return;
  const candidate = trimToByteBudget(payload, FLEET_CACHE_MAX_BYTES);
  while (true) {
    try {
      store.setItem(FLEET_CACHE_KEY, JSON.stringify(candidate));
      memCache.set(store, candidate);
      return;
    } catch {
      if (!evictOldestEntry(candidate)) {
        // Storage unavailable or completely full: keep latest candidate in memory.
        memCache.set(store, candidate);
        return;
      }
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
  const sanitized = sanitizeDetailForCache(detail);
  const nextDetails = [{ key, cachedAt, detail: sanitized }, ...cache.details.filter((e) => e.key !== key)]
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
  const sanitizedRows = rows.map(sanitizeRowForCache);
  const nextAccounts = [
    { machineId, cachedAt, rows: sanitizedRows, agyLimits: agyLimits ?? null },
    ...cache.accounts.filter((e) => e.machineId !== machineId),
  ]
    .sort((a, b) => b.cachedAt - a.cachedAt)
    .slice(0, MAX_ACCOUNT_ENTRIES);
  saveCache({ ...cache, accounts: nextAccounts }, storage);
}

/** Evict cached snapshots for any machine IDs no longer present in the linked fleet. */
export function pruneUnlinkedMachines(allowedMachineIds: Iterable<string>, storage?: StorageLike | null): void {
  const allowed = new Set(allowedMachineIds);
  const cache = loadCache(storage);
  const nextDetails = cache.details.filter((e) => {
    const sep = e.key.indexOf('|');
    const machineId = sep >= 0 ? e.key.slice(0, sep) : e.key;
    return allowed.has(machineId);
  });
  const nextAccounts = cache.accounts.filter((e) => allowed.has(e.machineId));
  if (nextDetails.length === cache.details.length && nextAccounts.length === cache.accounts.length) return;
  saveCache({ v: 1, details: nextDetails, accounts: nextAccounts }, storage);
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
