// Redesigned Usage page components: Provider Spotlight, Token Mix, Range-Synced Breakdown, and Limits.
// Every figure comes from local records via core `usage_detail` and `account_usage` (ADR 0001: zero vendor API calls).
import type { KeyboardEvent, ReactNode } from 'react';
import type { AccountAgent, AccountUsage as CoreUsage, AgyLimits, CoreClient, ExtraUsageLimit } from '../api';
import { passed } from '../chrome/usageWindows';
import type { Key } from '../i18n';
import type { Session } from '../types';
import { AgentLogo } from '../tree/AgentLogo';
import { openExternal } from '../sandbox/link';
import { tokens } from '../settings/accounts/AccountsPage';
import { ClaudeQuotaSettings, type useClaudeQuota } from './ClaudeQuota';
import { CodexResetSettings, ResetLineView, ResetLog, type LogProblem, type ResetEntry, type ResetLine } from './CodexResets';
import { formatCacheAge, type DedupedAgyLimit, type MachineFreshness } from './fleetMerge';
import { THIS_MAC } from '../machines/fleet';
import { fmtTok, fmtUsd } from './UsageChart';

type T = (key: Key, args?: Record<string, string | number>) => string;
export type Days = '1' | '7' | '30' | '90';
export type Mode = 'cost' | 'tokens' | 'limits';
export type ChartKind = 'trend' | 'bars';
export type Dim = 'model' | 'period' | 'project';
export type Gran30 = 'day' | 'week';
export type ProviderId = 'claude' | 'codex' | 'antigravity';

export type ProviderSplit = { tokens: number; cost_micro: number; unpriced?: number };
export type SplitTotals = { tokens: number; cost_micro: number; unpriced: number };
export type ProviderBreakdown = { claude: ProviderSplit; codex: ProviderSplit; antigravity: ProviderSplit };
export type Bucket = {
  start: number;
  span_secs: number;
  hour?: number;
  day: number;
  span_days: number;
  claude: ProviderSplit;
  codex: ProviderSplit;
  antigravity: ProviderSplit;
};
export type Sum = { tokens: number; parts: [number, number, number, number]; cost_micro: number; cache_saved_micro?: number; unpriced: number; turns: number };
export type Group = Sum & {
  key: string;
  sessions: number;
  top_model?: string;
  agent?: 'claude' | 'codex';
  provider?: ProviderId | string;
  account?: string;
  cwd?: string;
  by_provider?: ProviderBreakdown;
  /** Multi-machine attribution attached during fleet merge (never sent by single-machine core). */
  machine?: string;
  machine_id?: string;
};
export type Detail = {
  days: number;
  total: Sum;
  active_days: number;
  first_day: number;
  daily: number[];
  hours: number[];
  series?: Bucket[];
  agents: Group[];
  models: Group[];
  folders: Group[];
  sessions: Group[];
  partial: boolean;
};
export type Limit = { left_pct: number; resets_at: number };
export type ExtraLimit = ExtraUsageLimit;
export type AccountUsage = CoreUsage & { link?: { target: string; status: 'followed' | 'capped' | 'outside' | 'unsafe' }; unpriced_models?: string[] };

export type SeriesPoint = {
  d: string;
  short: string;
  wd?: string;
  wknd: boolean;
  c: number;
  x: number;
  a: number;
  total: number;
  cSplit: SplitTotals;
  xSplit: SplitTotals;
  aSplit: SplitTotals;
  totSplit: SplitTotals;
};

export const AGENTS: [AccountAgent, string][] = [
  ['claude', 'Claude'],
  ['codex', 'Codex'],
];

const PROVIDERS: { id: ProviderId; name: string; key: 'claude' | 'codex' | 'agy' }[] = [
  { id: 'claude', name: 'Claude', key: 'claude' },
  { id: 'codex', name: 'Codex', key: 'codex' },
  { id: 'antigravity', name: 'Antigravity', key: 'agy' },
];

export const CLAUDE_USAGE_URL = 'https://claude.ai/settings/usage';

/** Millionths of a dollar as `$3.00`; below a cent `<$0.01`. */
export const dollars = (micro: number) => (micro > 0 && micro < 10_000 ? '<$0.01' : `$${(micro / 1e6).toFixed(2)}`);
export const pct = (n: number, of: number) => (of > 0 ? Math.round((100 * n) / of) : 0);
const base = (p: string) => p.split('/').filter(Boolean).pop() ?? p;

const dayShort = (day: number) =>
  new Date(day * 86_400_000).toLocaleDateString(document.documentElement.lang || undefined, { month: 'short', day: 'numeric', timeZone: 'UTC' });

const weekdayOf = (day: number, names: string[]) => {
  // 1970-01-01 was a Thursday; Mon = 0 .. Sun = 6.
  const idx = (((day + 3) % 7) + 7) % 7;
  return { idx, label: names[idx] ?? '', wknd: idx === 5 || idx === 6 };
};

/** U-18: unpriced usage renders `—` (never `$0`); partially priced aggregates render `≥$x` with a missing-rates title. */
export function formatCost(sum: { tokens: number; cost_micro: number; unpriced: number }, t: T): { text: string; title?: string } {
  if (sum.tokens <= 0 || sum.unpriced >= sum.tokens) {
    return { text: '—', title: sum.tokens > 0 ? t('usage.v4.costSome') : undefined };
  }
  if (sum.unpriced > 0) {
    return { text: `≥${dollars(sum.cost_micro)}`, title: t('usage.v4.costSome') };
  }
  return { text: dollars(sum.cost_micro) };
}

const normSplit = (s?: ProviderSplit): SplitTotals => ({
  tokens: s?.tokens ?? 0,
  cost_micro: s?.cost_micro ?? 0,
  unpriced: s?.unpriced ?? 0,
});
const sumSplits = (list: SplitTotals[]): SplitTotals =>
  list.reduce(
    (acc, s) => ({ tokens: acc.tokens + s.tokens, cost_micro: acc.cost_micro + s.cost_micro, unpriced: acc.unpriced + s.unpriced }),
    { tokens: 0, cost_micro: 0, unpriced: 0 },
  );

/** Format one cost/token cell honestly (U-18: unpriced usage renders `—` instead of `$0.00`). */
function formatCell(val: number, split: SplitTotals, isCost: boolean, t: T): { text: string; title?: string } {
  if (!isCost) return { text: fmtTok(val) };
  if (split.tokens > 0 && split.unpriced >= split.tokens) {
    return { text: '—', title: t('usage.v4.costSome') };
  }
  if (split.tokens > 0 && split.unpriced > 0) {
    return { text: `≥${dollars(split.cost_micro)}`, title: t('usage.v4.costSome') };
  }
  return { text: fmtUsd(val) };
}

/** Convert core `Detail.series` into chart & timeline points for Cost ($) or Tokens mode. */
export function buildSeries(d: Detail | null, days: Days, isCost: boolean, t: T): SeriesPoint[] {
  const wdNames = t('usage.v4.weekdays').split(' ');
  const buckets = Array.isArray(d?.series) ? d.series : [];
  if (buckets.length === 0) return [];
  const valOf = (s: SplitTotals) => (isCost ? s.cost_micro / 1e6 : s.tokens);
  return buckets.map((b) => {
    const cSplit = normSplit(b.claude);
    const xSplit = normSplit(b.codex);
    const aSplit = normSplit(b.antigravity);
    const totSplit = sumSplits([cSplit, xSplit, aSplit]);
    const c = valOf(cSplit);
    const x = valOf(xSplit);
    const a = valOf(aSplit);
    const total = c + x + a;
    if (days === '1') {
      const h = b.hour ?? 0;
      const hh = String(h).padStart(2, '0');
      return { d: `${hh}:00`, short: `${hh}h`, wknd: false, c, x, a, total, cSplit, xSplit, aSplit, totSplit };
    }
    if (days === '90' || b.span_days > 1) {
      const startLbl = dayShort(b.day);
      const endLbl = dayShort(b.day + Math.max(0, b.span_days - 1));
      return { d: b.span_days > 1 ? `${startLbl}–${endLbl}` : startLbl, short: startLbl, wknd: false, c, x, a, total, cSplit, xSplit, aSplit, totSplit };
    }
    const { label: wd, wknd } = weekdayOf(b.day, wdNames);
    const lbl = dayShort(b.day);
    const short = days === '7' ? `${wd} ${new Date(b.day * 86_400_000).getUTCDate()}` : lbl;
    return { d: lbl, short, wd, wknd, c, x, a, total, cSplit, xSplit, aSplit, totSplit };
  });
}

function ProviderMark({ id, size = 13 }: { id: ProviderId; size?: number }) {
  if (id === 'claude') return <AgentLogo kind="claude" size={size} />;
  if (id === 'codex') return <AgentLogo kind="codex" size={size} />;
  return <AgentLogo kind="acp" name="Antigravity" size={size} />;
}

function modelProvider(g: Group): ProviderId {
  if (g.provider === 'claude' || g.provider === 'codex' || g.provider === 'antigravity') return g.provider;
  if (g.agent === 'codex') return 'codex';
  if (g.agent === 'claude') return 'claude';
  return 'claude';
}

export type AgyGroupQuotaSummary = {
  name: string;
  label: string;
  h5: number | null;
  weekly: number | null;
};

export type ActiveAgyQuota = {
  limits: AgyLimits;
  machineId?: string;
  machineName?: string;
  showMachine?: boolean;
  stale: boolean;
  staleAt?: number | null;
};

function shortAgyGroupLabel(name: string): string {
  const trimmed = name.trim();
  if (/^claude\s+(?:and|&)\s+gpt(?:\s+models?)?$/i.test(trimmed)) return 'Claude/GPT';
  const stripped = trimmed.replace(/\s+models?$/i, '').trim();
  return stripped || trimmed;
}

/** The groups and buckets that still say something at `now` (ms): a bucket whose reset has passed is dropped, as on the
 *  status bar, because a kept snapshot can be a day old. */
function liveAgyGroups(limits: AgyLimits, now: number) {
  return limits.groups.map((g) => ({ ...g, buckets: g.buckets.filter((b) => !passed(b.resets_at, now / 1000)) })).filter((g) => g.buckets.length > 0);
}

/** Summarizes official Antigravity 5h and weekly used % per active group (never mixes groups or fabricates dollar cost). */
export function summarizeAgyQuota(limits: AgyLimits | null | undefined, now: number): AgyGroupQuotaSummary[] {
  if (!limits || !Array.isArray(limits.groups) || limits.groups.length === 0) return [];
  const out: AgyGroupQuotaSummary[] = [];
  for (const g of liveAgyGroups(limits, now)) {
    let h5: number | null = null;
    let weekly: number | null = null;
    for (const b of g.buckets) {
      if (b.disabled) continue;
      const pctVal = Math.max(0, Math.min(100, Math.round(100 - b.left_pct)));
      if (b.window === '5h') h5 = h5 === null ? pctVal : Math.max(h5, pctVal);
      else if (b.window === 'weekly') weekly = weekly === null ? pctVal : Math.max(weekly, pctVal);
    }
    if (h5 !== null || weekly !== null) {
      out.push({ name: g.name, label: shortAgyGroupLabel(g.name), h5, weekly });
    }
  }
  return out;
}

function formatAgyGroupQuota(summary: AgyGroupQuotaSummary, t: T): string {
  if (summary.h5 !== null && summary.weekly !== null) {
    return t('usage.v5.agyQuotaBoth', { group: summary.label, h5: summary.h5, w: summary.weekly });
  }
  if (summary.h5 !== null) return t('usage.v5.agyQuota5h', { group: summary.label, pct: summary.h5 });
  return t('usage.v5.agyQuota7d', { group: summary.label, pct: summary.weekly ?? 0 });
}

export function ProviderSpotlight({
  t,
  values,
  splits,
  isCost,
  spot,
  agyQuota,
  now,
  onToggle,
  onClear,
  onOpenLimits,
  scope,
}: {
  t: T;
  scope: 'mac' | 'nunchiro';
  values: Record<ProviderId, number>;
  splits: Record<ProviderId, SplitTotals>;
  isCost: boolean;
  spot: ProviderId | null;
  agyQuota?: ActiveAgyQuota | null;
  now: number;
  onToggle: (p: ProviderId) => void;
  onClear: () => void;
  onOpenLimits?: () => void;
}) {
  const total = values.claude + values.codex + values.antigravity;
  const sum = total || 1;
  const spottedName = PROVIDERS.find((p) => p.id === spot)?.name ?? '';
  const agyQuotaGroups = summarizeAgyQuota(agyQuota?.limits, now).map((g) => ({
    ...g,
    text: formatAgyGroupQuota(g, t),
  }));
  const agyQuotaStale = Boolean(agyQuota?.stale);
  const agyQuotaMeta = (() => {
    if (!agyQuota || agyQuotaGroups.length === 0) return null;
    if (agyQuota.showMachine && agyQuota.machineName) {
      if (agyQuota.stale && agyQuota.staleAt != null) {
        return t('usage.v5.fleet.cachedMachine', {
          machine: agyQuota.machineName,
          age: formatCacheAge(agyQuota.staleAt, now, t),
        });
      }
      return t('usage.v5.fleet.limitFrom', { machine: agyQuota.machineName });
    }
    if (agyQuota.stale && agyQuota.staleAt != null) {
      return t('usage.v5.fleet.cachedBadge', { age: formatCacheAge(agyQuota.staleAt, now, t) });
    }
    return null;
  })();

  return (
    <div className="u5-prov-share">
      <div className="u5-prov-hint-row">
        <span className="u5-spot-hint">{spot ? t('usage.v5.spotActive', { name: spottedName }) : t('usage.v5.spotHint')}</span>
        {spot && (
          <button type="button" className="u5-spot-clear" data-spot-clear onClick={onClear}>
            {t('usage.v5.spotClear')}
          </button>
        )}
      </div>
      <div className="u5-prov-rows">
        {PROVIDERS.map((p) => {
          const val = values[p.id];
          const split = splits[p.id];
          const allUnpriced = isCost && split.tokens > 0 && split.unpriced >= split.tokens;
          const cell = formatCell(val, split, isCost, t);
          const share = total > 0 ? Math.round((100 * val) / sum) : 0;
          const cls = spot ? (spot === p.id ? ` spotted ${p.key}` : ' dimmed') : '';
          return (
            <button
              key={p.id}
              type="button"
              className={`u5-prov-mini${cls}`}
              data-spot={p.id}
              aria-pressed={spot === p.id}
              title={cell.title}
              onClick={() => onToggle(p.id)}
            >
              <div className="u5-prov-head">
                <span className={`u5-prov-head-left ${p.key}`}>
                  <ProviderMark id={p.id} size={13} />
                  <span>{p.name}</span>
                </span>
                <span className={`u5-spot-dot ${p.key}`} />
              </div>
              <div className="u5-prov-num">{cell.text}</div>
              <div className="u5-prov-pct">{allUnpriced ? '—' : t('usage.v5.sharePct', { pct: share })}</div>
              {p.id === 'antigravity' && agyQuotaGroups.length > 0 && (
                <div
                  className={`u5-prov-quota${agyQuotaStale ? ' is-stale' : ''}`}
                  data-agy-quota
                  data-agy-quota-source={agyQuota?.machineId}
                  data-agy-quota-stale={agyQuotaStale ? 'true' : 'false'}
                  title={t('usage.v5.agyQuotaNote')}
                >
                  {agyQuotaGroups.map((g) => (
                    <span key={g.name} className="u5-prov-quota-chip" data-agy-quota-group={g.label} title={g.name}>
                      {g.text}
                    </span>
                  ))}
                  {agyQuotaMeta && (
                    <span className="u5-prov-quota-meta" data-agy-quota-meta>
                      {agyQuotaMeta}
                    </span>
                  )}
                </div>
              )}
            </button>
          );
        })}
      </div>
      <div className="u5-share-bar" aria-hidden="true">
        {PROVIDERS.map((p) => {
          const val = values[p.id];
          const cls = spot ? (spot === p.id ? 'spotted' : 'dimmed') : '';
          return <span key={p.id} className={`${p.key}${cls ? ` ${cls}` : ''}`} style={{ width: `${total > 0 ? (100 * val) / sum : 0}%` }} />;
        })}
      </div>
      {agyQuotaGroups.length > 0 && (
        <div className="u5-agy-quota-note" data-agy-quota-note>
          <span>{t(scope === 'mac' ? 'usage.v5.agyQuotaNoteMac' : 'usage.v5.agyQuotaNote')}</span>
          {onOpenLimits && (
            <button type="button" className="u5-agy-limits-link" data-agy-open-limits onClick={onOpenLimits}>
              {t('usage.v5.agyViewLimits')}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

export function TokenMix({ t, sum }: { t: T; sum: Sum }) {
  const all = sum.parts.reduce((a, b) => a + b, 0);
  const share = sum.parts.map((p) => pct(p, all));
  const items: { key: Key; cls: string; val: number; p: number }[] = [
    { key: 'usage.v4.in', cls: 'm-in', val: sum.parts[0], p: share[0] },
    { key: 'usage.v4.out', cls: 'm-out', val: sum.parts[1], p: share[1] },
    { key: 'usage.v4.cw', cls: 'm-cw', val: sum.parts[2], p: share[2] },
    { key: 'usage.v4.cr', cls: 'm-cr', val: sum.parts[3], p: share[3] },
  ];
  return (
    <div className="u5-mix-strip">
      <div className="u5-mix-bar" role="img" aria-label={t('usage.v4.mixAria', { a: share[0], b: share[1], c: share[2], d: share[3] })}>
        {items.map((it) => (
          <span key={it.cls} className={it.cls} style={{ width: `${all > 0 ? (100 * it.val) / all : 0}%` }} />
        ))}
      </div>
      <div className="u5-mix-leg">
        {items.map((it) => (
          <span key={it.cls} className="u5-mix-item">
            <i className={`u5-leg-dot ${it.cls}`} />
            {t(it.key)} <b>{fmtTok(it.val)}</b> <span className="u5-mix-p">{it.p}%</span>
          </span>
        ))}
      </div>
    </div>
  );
}

function StackedMiniBar({ c, x, a, maxVal, spot }: { c: number; x: number; a: number; maxVal: number; spot: ProviderId | null }) {
  const tot = c + x + a;
  const barPct = maxVal > 0 ? Math.min(100, (100 * tot) / maxVal) : 0;
  const wC = tot > 0 ? (barPct * c) / tot : 0;
  const wX = tot > 0 ? (barPct * x) / tot : 0;
  const wA = tot > 0 ? (barPct * a) / tot : 0;
  const segCls = (p: ProviderId, key: string) => `u5-mini-seg ${key}${!spot ? '' : spot === p ? ' spotted' : ' dimmed'}`;
  return (
    <span className="u5-mini-track" aria-hidden="true">
      <span className={segCls('claude', 'claude')} style={{ width: `${wC.toFixed(1)}%` }} />
      <span className={segCls('codex', 'codex')} style={{ width: `${wX.toFixed(1)}%` }} />
      <span className={segCls('antigravity', 'agy')} style={{ width: `${wA.toFixed(1)}%` }} />
    </span>
  );
}

const homesOf = (sessions: Session[]) =>
  [...new Map(sessions.flatMap((s) => [[s.cwd, s.project] as const, [s.project, s.project] as const])).entries()].sort((a, b) => b[0].length - a[0].length);
const projectOf = (folder: string, homes: ReturnType<typeof homesOf>) => homes.find(([p]) => folder === p || folder.startsWith(`${p}/`))?.[1] ?? null;

function worktreeOf(folder: string, project: string) {
  if (folder === project) return null;
  if (!folder.startsWith(`${project}/`)) return folder;
  return /^(.*\/\.?worktrees?\/[^/]+)/.exec(folder)?.[1] ?? null;
}

function stripWorktreeRoot(folder: string): { root: string; tree: string | null } {
  const m = /^(.*?)(\/\.?worktrees?\/[^/]+)(?:\/.*)?$/.exec(folder);
  if (!m || !m[1]) return { root: folder, tree: null };
  return { root: m[1], tree: `${m[1]}${m[2]}` };
}

export function byProject(folders: Group[], sessions: Session[], rollup = true, multiMachine = false, singleRemoteAlias?: string | null) {
  const localHomes = homesOf(sessions.filter((s) => !s.machine));
  const out = new Map<
    string,
    {
      project: string | null;
      machineId?: string;
      machineName?: string;
      tokens: number;
      cost: number;
      unpriced: number;
      sessions: number;
      top?: string;
      topTokens: number;
      trees: Set<string>;
      cTok: number;
      xTok: number;
      aTok: number;
      cCost: number;
      xCost: number;
      aCost: number;
    }
  >();
  for (const g of folders) {
    const remoteAlias = g.machine_id && g.machine_id !== THIS_MAC ? g.machine_id : (singleRemoteAlias ?? null);
    const isRemote = Boolean(remoteAlias);
    const machineHomes = isRemote
      ? homesOf(sessions.filter((s) => s.machine === remoteAlias))
      : localHomes;
    const matched = g.key ? projectOf(g.key, machineHomes) : null;
    let resolvedProject: string | null;
    let extraTree: string | null = null;
    if (isRemote) {
      if (rollup && g.key) {
        if (matched) {
          resolvedProject = matched;
          extraTree = worktreeOf(g.key, matched);
        } else {
          const stripped = stripWorktreeRoot(g.key);
          resolvedProject = stripped.root || null;
          extraTree = stripped.tree;
        }
      } else {
        resolvedProject = g.key || null;
      }
    } else {
      resolvedProject = rollup ? matched : (g.key || null);
      if (rollup && matched) extraTree = worktreeOf(g.key, matched);
    }
    const baseKey = resolvedProject ?? '__other__';
    const mapKey = multiMachine ? `${g.machine_id ?? THIS_MAC}\0${baseKey}` : baseKey;
    const row = out.get(mapKey) ?? {
      project: resolvedProject,
      machineId: multiMachine ? (g.machine_id ?? THIS_MAC) : undefined,
      machineName: multiMachine ? g.machine : undefined,
      tokens: 0,
      cost: 0,
      unpriced: 0,
      sessions: 0,
      topTokens: 0,
      trees: new Set<string>(),
      cTok: 0,
      xTok: 0,
      aTok: 0,
      cCost: 0,
      xCost: 0,
      aCost: 0,
    };
    if (extraTree) row.trees.add(extraTree);
    row.tokens += g.tokens;
    row.cost += g.cost_micro;
    row.unpriced += g.unpriced;
    row.sessions += g.sessions;
    if (g.by_provider) {
      row.cTok += g.by_provider.claude.tokens;
      row.xTok += g.by_provider.codex.tokens;
      row.aTok += g.by_provider.antigravity.tokens;
      row.cCost += g.by_provider.claude.cost_micro / 1e6;
      row.xCost += g.by_provider.codex.cost_micro / 1e6;
      row.aCost += g.by_provider.antigravity.cost_micro / 1e6;
    } else if (g.agent === 'codex') {
      row.xTok += g.tokens;
      row.xCost += g.cost_micro / 1e6;
    } else {
      row.cTok += g.tokens;
      row.cCost += g.cost_micro / 1e6;
    }
    if (g.tokens > row.topTokens) Object.assign(row, { top: g.top_model, topTokens: g.tokens });
    out.set(mapKey, row);
  }
  return [...out.values()].sort((a, b) => (a.project === null ? 1 : b.project === null ? -1 : b.tokens - a.tokens));
}

export function UsageBreakdown({
  t,
  detail,
  loading,
  days,
  isCost,
  spot,
  series,
  sessions,
  dim,
  onDim,
  gran30,
  onGran30,
  worktreeRollup,
  onWorktreeRollup,
  multiMachine = false,
  singleRemoteAlias = null,
}: {
  t: T;
  detail: Detail | null;
  loading: boolean;
  days: Days;
  isCost: boolean;
  spot: ProviderId | null;
  series: SeriesPoint[];
  sessions: Session[];
  dim: Dim;
  onDim: (d: Dim) => void;
  gran30: Gran30;
  onGran30: (g: Gran30) => void;
  worktreeRollup: boolean;
  onWorktreeRollup: (v: boolean) => void;
  multiMachine?: boolean;
  singleRemoteAlias?: string | null;
}) {
  const rangeText =
    days === '1' ? t('usage.col.day') : days === '7' ? t('usage.col.week') : days === '30' ? t('usage.v4.d30') : t('usage.v4.d90');

  const periodTabLabel =
    days === '1'
      ? t('usage.v5.byHour')
      : days === '7'
        ? t('usage.v5.byDay')
        : days === '30'
          ? gran30 === 'week'
            ? t('usage.v5.byWeek')
            : t('usage.v5.byDay')
          : t('usage.v5.byWeek');

  const periodColLabel =
    days === '1'
      ? t('usage.v5.colHour')
      : days === '7'
        ? t('usage.v5.colDay')
        : days === '30'
          ? gran30 === 'week'
            ? t('usage.v5.colWeek')
            : t('usage.v5.colDay')
          : t('usage.v5.colWeek');

  const weekChunks30 = () => {
    const out: SeriesPoint[] = [];
    for (let i = 0; i < series.length; i += 6) {
      const chunk = series.slice(i, i + 6);
      if (chunk.length === 0) continue;
      const lbl = chunk.length > 1 ? `${chunk[0].d}–${chunk[chunk.length - 1].d}` : chunk[0].d;
      out.push({
        d: lbl,
        short: chunk[0].short,
        wknd: false,
        c: chunk.reduce((s, p) => s + p.c, 0),
        x: chunk.reduce((s, p) => s + p.x, 0),
        a: chunk.reduce((s, p) => s + p.a, 0),
        total: chunk.reduce((s, p) => s + p.total, 0),
        cSplit: sumSplits(chunk.map((p) => p.cSplit)),
        xSplit: sumSplits(chunk.map((p) => p.xSplit)),
        aSplit: sumSplits(chunk.map((p) => p.aSplit)),
        totSplit: sumSplits(chunk.map((p) => p.totSplit)),
      });
    }
    return out.reverse();
  };

  const timelineRows = days === '30' && gran30 === 'week' ? weekChunks30() : [...series].reverse();
  const scopePill =
    dim === 'period'
      ? days === '1'
        ? `${t('usage.v5.range1d')} · ${t('usage.v5.countHours', { n: timelineRows.length })}`
        : days === '90'
          ? `${rangeText} · ${t('usage.v5.countWeeks', { n: timelineRows.length })}`
          : days === '30' && gran30 === 'week'
            ? `${rangeText} · ${t('usage.v5.countWeeks', { n: timelineRows.length })}`
            : `${rangeText} · ${t('usage.v5.countDays', { n: timelineRows.length })}`
      : rangeText;

  const dims: { id: Dim; label: string }[] = [
    { id: 'model', label: t('usage.v4.tabModel') },
    { id: 'period', label: periodTabLabel },
    { id: 'project', label: t('usage.v4.tabProject') },
  ];

  const onDimKey = (e: KeyboardEvent) => {
    const i = dims.findIndex((d) => d.id === dim);
    const next = e.key === 'ArrowRight' ? dims[(i + 1) % dims.length] : e.key === 'ArrowLeft' ? dims[(i + dims.length - 1) % dims.length] : null;
    if (!next) return;
    e.preventDefault();
    onDim(next.id);
    document.getElementById(`u5-dim-${next.id}`)?.focus();
  };

  let body: ReactNode = null;
  if (!detail && loading) {
    body = <p className="dim u5-empty-note">{t('usage.v4.loading')}</p>;
  } else if (dim === 'model') {
    const models = [...(detail?.models ?? [])].sort((a, b) =>
      isCost ? b.cost_micro - a.cost_micro || b.tokens - a.tokens : b.tokens - a.tokens,
    );
    const tot = models.reduce((s, m) => s + (isCost ? m.cost_micro : m.tokens), 0) || 1;
    body = (
      <table className="u5-bt">
        <thead>
          <tr>
            <th>{t('usage.v4.colModel')}</th>
            <th className="r">{t(isCost ? 'usage.v4.colCost' : 'usage.v4.colTokens')}</th>
            <th className="r">{t(isCost ? 'usage.v4.colTokens' : 'usage.v4.colCost')}</th>
            <th className="r">{t('usage.v4.colCache')}</th>
            <th className="r">{t('usage.v4.colShare')}</th>
          </tr>
        </thead>
        <tbody>
          {models.length === 0 ? (
            <tr>
              <td colSpan={5} className="u5-empty">
                {t('usage.v4.noRange')}
              </td>
            </tr>
          ) : (
            models.map((m) => {
              const prov = modelProvider(m);
              const pKey = prov === 'antigravity' ? 'agy' : prov;
              const cost = formatCost(m, t);
              const label = !m.key ? t('usage.v4.noModel') : m.unpriced >= m.tokens ? t('usage.costUnknown', { models: m.key }) : m.key;
              const cachePct = pct(m.parts[3], m.parts[0] + m.parts[3]);
              const allUnpriced = isCost && m.tokens > 0 && m.unpriced >= m.tokens;
              const share = Math.round((100 * (isCost ? m.cost_micro : m.tokens)) / tot);
              const dimRow = spot && spot !== prov ? 'dim-row' : undefined;
              return (
                <tr key={`${prov}:${m.key || '__none__'}`} className={dimRow} data-model-provider={prov}>
                  <td>
                    <div className="u5-name-cell">
                      <span className={`u5-prov-ic ${pKey}`}>
                        <ProviderMark id={prov} size={13} />
                      </span>
                      <span className="u5-name-main mono" title={label}>
                        {label}
                      </span>
                    </div>
                  </td>
                  <td className="r" title={isCost ? cost.title : undefined}>
                    <b>{isCost ? cost.text : tokens(m.tokens)}</b>
                  </td>
                  <td className="r u5-muted" title={!isCost ? cost.title : undefined}>
                    {isCost ? tokens(m.tokens) : cost.text}
                  </td>
                  <td className="r u5-muted">{cachePct}%</td>
                  <td className="r" title={allUnpriced ? cost.title : undefined}>
                    <span className="u5-mini-bar-wrap">
                      <span className="u5-mini-track" aria-hidden="true">
                        <span className={`u5-mini-fill ${pKey}`} style={{ width: `${allUnpriced ? 0 : share}%` }} />
                      </span>
                      <span className="mono">{allUnpriced ? '—' : `${share}%`}</span>
                    </span>
                  </td>
                </tr>
              );
            })
          )}
        </tbody>
      </table>
    );
  } else if (dim === 'period') {
    const maxV = Math.max(...timelineRows.map((r) => r.total), 0);
    body = (
      <table className="u5-bt">
        <thead>
          <tr>
            <th>{periodColLabel}</th>
            <th className={`r${spot === 'claude' ? ' spot-col' : ''}`}>Claude</th>
            <th className={`r${spot === 'codex' ? ' spot-col' : ''}`}>Codex</th>
            <th className={`r${spot === 'antigravity' ? ' spot-col' : ''}`}>Antigravity</th>
            <th className="r">{t('usage.v5.colTotal')}</th>
          </tr>
        </thead>
        <tbody>
          {timelineRows.length === 0 ? (
            <tr>
              <td colSpan={5} className="u5-empty">
                {t('usage.v4.noRange')}
              </td>
            </tr>
          ) : (
            timelineRows.map((r, i) => {
              const cCell = formatCell(r.c, r.cSplit, isCost, t);
              const xCell = formatCell(r.x, r.xSplit, isCost, t);
              const aCell = formatCell(r.a, r.aSplit, isCost, t);
              const totCell = formatCell(r.total, r.totSplit, isCost, t);
              return (
                <tr key={`${r.d}-${i}`}>
                  <td>
                    <span className="u5-name-main mono">
                      {r.d}
                      {r.wd ? <span className="u5-wd-tag"> {r.wd}</span> : null}
                    </span>
                  </td>
                  <td className={`r u5-muted${spot === 'claude' ? ' spot-col' : ''}`} title={cCell.title}>{cCell.text}</td>
                  <td className={`r u5-muted${spot === 'codex' ? ' spot-col' : ''}`} title={xCell.title}>{xCell.text}</td>
                  <td className={`r u5-muted${spot === 'antigravity' ? ' spot-col' : ''}`} title={aCell.title}>{aCell.text}</td>
                  <td className="r" title={totCell.title}>
                    <span className="u5-mini-bar-wrap">
                      <StackedMiniBar c={r.c} x={r.x} a={r.a} maxVal={maxV} spot={spot} />
                      <b>{totCell.text}</b>
                    </span>
                  </td>
                </tr>
              );
            })
          )}
        </tbody>
      </table>
    );
  } else {
    const projects = byProject(detail?.folders ?? [], sessions, worktreeRollup, multiMachine, singleRemoteAlias);
    const metricOf = (p: (typeof projects)[number]) => (isCost ? p.cost / 1e6 : p.tokens);
    const maxV = Math.max(...projects.map(metricOf), 0);
    const totSum = projects.reduce((s, p) => s + metricOf(p), 0) || 1;
    body = (
      <table className="u5-bt">
        <thead>
          <tr>
            <th>{t('usage.v4.colProject')}</th>
            <th className="r">{t(isCost ? 'usage.v4.colCost' : 'usage.v4.colTokens')}</th>
            <th className="r">{t(isCost ? 'usage.v4.colTokens' : 'usage.v4.colCost')}</th>
            <th className="r">{t('usage.v4.colSessions')}</th>
            <th className="r">{t('usage.v5.colMixShare')}</th>
          </tr>
        </thead>
        <tbody>
          {projects.length === 0 ? (
            <tr>
              <td colSpan={5} className="u5-empty">
                {t('usage.v4.noRange')}
              </td>
            </tr>
          ) : (
            projects.map((r) => {
              const cost = formatCost({ tokens: r.tokens, cost_micro: r.cost, unpriced: r.unpriced }, t);
              const allUnpriced = isCost && r.tokens > 0 && r.unpriced >= r.tokens;
              const share = Math.round((100 * metricOf(r)) / totSum);
              const sub =
                r.project === null
                  ? t('usage.v5.outsideProjects')
                  : r.trees.size > 0
                    ? t('usage.v5.worktreesSub', { n: r.trees.size })
                    : !worktreeRollup
                      ? t('usage.v5.separateFolders')
                      : '';
              const cVal = isCost ? r.cCost : r.cTok;
              const xVal = isCost ? r.xCost : r.xTok;
              const aVal = isCost ? r.aCost : r.aTok;
              const rowKey = r.machineId ? `${r.machineId}:${r.project ?? '__other__'}` : (r.project ?? '__other__');
              return (
                <tr key={rowKey} data-project-machine={r.machineId}>
                  <td title={r.project ?? t('usage.v4.other')}>
                    <div className="u5-name-cell">
                      <span className="u5-name-main">{r.project === null ? t('usage.v4.other') : base(r.project)}</span>
                      {r.machineName && (
                        <span className="u5-chip u5-mach-chip" data-project-machine-chip={r.machineId}>
                          {r.machineName}
                        </span>
                      )}
                      {sub && <span className="u5-name-sub">{sub}</span>}
                    </div>
                  </td>
                  <td className="r" title={isCost ? cost.title : undefined}>
                    <b>{isCost ? cost.text : tokens(r.tokens)}</b>
                  </td>
                  <td className="r u5-muted" title={!isCost ? cost.title : undefined}>
                    {isCost ? tokens(r.tokens) : cost.text}
                  </td>
                  <td className="r u5-muted">{r.sessions}</td>
                  <td className="r" title={allUnpriced ? cost.title : undefined}>
                    <span className="u5-mini-bar-wrap">
                      <StackedMiniBar c={cVal} x={xVal} a={aVal} maxVal={maxV} spot={spot} />
                      <span className="mono">{allUnpriced ? '—' : `${share}%`}</span>
                    </span>
                  </td>
                </tr>
              );
            })
          )}
        </tbody>
      </table>
    );
  }

  return (
    <div className="u5-card">
      <div className="u5-break-head">
        <div className="u5-break-title">
          <h2>{t('usage.v5.breakdown')}</h2>
          <span className="u5-peak-pill">{scopePill}</span>
        </div>
        <div className="u5-break-controls">
          {dim === 'period' && days === '30' && (
            <div className="u5-seg sm" role="group" aria-label={t('usage.v5.granAria')}>
              <button type="button" data-gran="day" aria-pressed={gran30 === 'day'} onClick={() => onGran30('day')}>
                {t('usage.v5.granDaily', { n: series.length || 30 })}
              </button>
              <button type="button" data-gran="week" aria-pressed={gran30 === 'week'} onClick={() => onGran30('week')}>
                {t('usage.v5.granWeekly', { n: weekChunks30().length || 5 })}
              </button>
            </div>
          )}
          {dim === 'project' && (
            <label className="u5-inline-check" data-worktree-rollup>
              <input type="checkbox" checked={worktreeRollup} onChange={(e) => onWorktreeRollup(e.target.checked)} />
              <span>{t('usage.v5.rollupWorktrees')}</span>
            </label>
          )}
          <div className="u5-seg sm" role="tablist" aria-label={t('usage.v4.by')} onKeyDown={onDimKey}>
            {dims.map((d) => (
              <button
                key={d.id}
                id={`u5-dim-${d.id}`}
                type="button"
                role="tab"
                data-dim={d.id}
                aria-selected={dim === d.id}
                tabIndex={dim === d.id ? 0 : -1}
                onClick={() => onDim(d.id)}
              >
                {d.label}
              </button>
            ))}
          </div>
        </div>
      </div>
      <div className="u5-table-scroll" role="tabpanel" aria-labelledby={`u5-dim-${dim}`}>
        {body}
      </div>
      <div className="u5-foot-note">
        <span>{t('usage.v5.footNote')}</span>
        <span>{t('usage.v5.localOnly')}</span>
      </div>
    </div>
  );
}

function extraWindowLabel(t: T, key: string) {
  const rest = key.replace(/^seven_day[_-]?/, '').replace(/^five_hour[_-]?/, '');
  if (!rest) return t('usage.v5.windowWeekly');
  const pretty = rest
    .split(/[_-]+/)
    .filter(Boolean)
    .map((w) => w.charAt(0).toUpperCase() + w.slice(1))
    .join(' ');
  return t('usage.v5.windowWeeklyExtra', { name: pretty });
}

function WideMeter({
  t,
  label,
  badge,
  limit,
  span,
  now,
  colorClass,
  bucketId,
}: {
  t: T;
  label: string;
  badge: string;
  limit: Limit;
  span: number;
  now: number;
  colorClass: 'claude' | 'codex' | 'agy';
  bucketId?: string;
}) {
  const used = Math.max(0, Math.min(100, 100 - limit.left_pct));
  const left = Math.max(0, 100 - used);
  const pace = Math.round(Math.min(100, Math.max(0, 100 * (1 - (limit.resets_at - now / 1000) / span))));
  const lang = document.documentElement.lang || undefined;
  const resetTime = new Date(limit.resets_at * 1000).toLocaleString(lang, { weekday: 'short', hour: 'numeric', minute: '2-digit' });
  const ahead = used > pace + 4;
  const empties = used > pace && pace >= 5 && used < 100 ? now + (((100 - used) / used) * (pace / 100) * span * 1000) : null;
  const paceLine = empties
    ? t('usage.v4.paceFloor', { when: new Date(empties).toLocaleString(lang, { weekday: 'long', dayPeriod: 'long' }) })
    : ahead
      ? t('usage.v5.paceAhead', { pace })
      : t('usage.v5.paceOn', { pace });

  return (
    <div className="u5-meter-row" data-agy-bucket={bucketId}>
      <div className="u5-meter-top">
        <span className="u5-meter-label">
          {label} <span className="u5-chip">{badge}</span>
        </span>
        <span className="u5-meter-figures">{t('usage.v5.meterFigures', { used, left, time: resetTime })}</span>
      </div>
      <div className={`u5-meter-track${used >= 100 ? ' full' : used > pace ? ' hot' : ''}`}>
        <span className={`u5-meter-fill ${colorClass}`} style={{ width: `${used}%` }} />
        <span className="u5-meter-pace" style={{ left: `${pace}%` }} title={t('usage.v5.paceLegend')} />
      </div>
      <div className="u5-meter-sub">
        <span>{paceLine}</span>
        <span>{t('usage.v5.paceLegend')}</span>
      </div>
    </div>
  );
}

function limitSourceLabel(
  t: T,
  now: number,
  machineName?: string,
  freshness?: MachineFreshness,
  cachedAt?: number | null,
  showSource = false,
  machines?: string[],
): { text: string; title?: string } | null {
  if (!machineName) return null;
  if (freshness === 'cached' && cachedAt != null) {
    return {
      text: t('usage.v5.fleet.cachedMachine', { machine: machineName, age: formatCacheAge(cachedAt, now, t) }),
    };
  }
  if (showSource) {
    if (machines && machines.length > 1) {
      return { text: t('usage.v5.fleet.allMachines'), title: machines.join(', ') };
    }
    return { text: t('usage.v5.fleet.limitFrom', { machine: machineName }) };
  }
  return null;
}

function AgyLimitsCard({
  t,
  agyLimits,
  now,
  onSpotlightAgy,
  cardKey = 'antigravity:local',
  accountLabel,
  machineId,
  machineName,
  machines,
  freshness,
  cachedAt,
  showSource = false,
}: {
  t: T;
  agyLimits: AgyLimits | null;
  now: number;
  onSpotlightAgy: () => void;
  cardKey?: string;
  accountLabel?: string;
  machineId?: string;
  machineName?: string;
  machines?: string[];
  freshness?: MachineFreshness;
  cachedAt?: number | null;
  showSource?: boolean;
}) {
  if (!agyLimits || agyLimits.groups.length === 0) {
    return (
      <div className="u5-limit-card" data-limit={cardKey} tabIndex={-1}>
        <div className="u5-limit-head">
          <div className="u5-limit-who agy">
            <AgentLogo kind="acp" name="Antigravity" size={14} />
            <span>{t('usage.v5.agyTitle')}</span>
            <span className="u5-chip">{t('usage.v5.acpLocalChip')}</span>
          </div>
          <span className="u5-chip">{t('usage.v5.agyUnavailable')}</span>
        </div>
        <div className="u5-honest-row">
          <span>{t('usage.v5.agyHonest')}</span>
          <button type="button" className="btn sm" data-agy-spotlight onClick={onSpotlightAgy}>
            {t('usage.v5.agySpotlight')}
          </button>
        </div>
      </div>
    );
  }

  const lang = document.documentElement.lang || undefined;
  // A snapshot of an earlier day says its date: a time alone would read as today's.
  const updated = new Date(agyLimits.updated_at * 1000);
  const today = updated.toDateString() === new Date(now).toDateString();
  const updatedTime = updated.toLocaleString(lang, { ...(today ? {} : { month: 'short', day: 'numeric' }), hour: 'numeric', minute: '2-digit' });
  const groups = liveAgyGroups(agyLimits, now);
  const sourceChip = limitSourceLabel(t, now, machineName, freshness, cachedAt, showSource, machines);
  const isAhead = groups.some((g) =>
    g.buckets.some((b) => {
      if (b.disabled || b.resets_at == null || b.resets_at <= 0) return false;
      const span = b.window === '5h' ? 5 * 3600 : 7 * 86_400;
      const used = Math.max(0, Math.min(100, 100 - b.left_pct));
      const pace = Math.min(100, Math.max(0, 100 * (1 - (b.resets_at - now / 1000) / span)));
      return used >= 100 || used > pace + 4;
    }),
  );

  return (
    <div
      className="u5-limit-card"
      data-limit={cardKey}
      data-limit-source={machineId}
      data-limit-freshness={freshness}
      data-limit-machines={machines?.length}
      tabIndex={-1}
    >
      <div className="u5-limit-head">
        <div className="u5-limit-who agy">
          <AgentLogo kind="acp" name="Antigravity" size={14} />
          <span>{accountLabel ? `Antigravity · ${accountLabel}` : 'Antigravity'}</span>
          <span className="u5-chip" title={t('usage.v5.agyCliHint')}>
            {t('usage.v5.agyCliChip')}
          </span>
          {sourceChip && (
            <span className="u5-chip" data-limit-source-chip title={sourceChip.title}>
              {sourceChip.text}
            </span>
          )}
          <span className="u5-updated" data-agy-updated>
            {t('usage.v4.updated', { time: updatedTime })}
          </span>
        </div>
        <span className={`u5-chip${groups.length > 0 && !isAhead ? ' ok' : ''}`}>
          {groups.length > 0 ? t(isAhead ? 'usage.v5.aheadChip' : 'usage.v5.withinPace') : t('usage.v4.noRecords')}
        </span>
      </div>

      {groups.map((group) => {
        const ordered = [...group.buckets].sort((a, b) => (a.window === b.window ? 0 : a.window === '5h' ? -1 : 1));
        return (
          <div key={group.name} className="u5-agy-group" data-agy-group={group.name}>
            <div className="u5-agy-group-title">{group.name}</div>
            {ordered.map((b) => {
              const is5h = b.window === '5h';
              const label = t(is5h ? 'usage.v5.window5h' : 'usage.v5.windowWeekly');
              const badge = t(is5h ? 'usage.v5.badge5h' : 'usage.v5.badge7d');
              const span = is5h ? 5 * 3600 : 7 * 86_400;
              if (b.disabled) {
                return (
                  <div key={b.id} className="u5-meter-row u5-meter-disabled" data-agy-bucket={b.id} data-disabled="true">
                    <div className="u5-meter-top">
                      <span className="u5-meter-label">
                        {label} <span className="u5-chip">{badge}</span>
                      </span>
                      <span className="u5-meter-figures">{t('usage.v5.agyBucketDisabled')}</span>
                    </div>
                    <div className="u5-meter-track u5-meter-off" aria-hidden="true" />
                  </div>
                );
              }
              if (b.resets_at != null && b.resets_at > 0) {
                return (
                  <WideMeter
                    key={b.id}
                    t={t}
                    label={label}
                    badge={badge}
                    limit={{ left_pct: b.left_pct, resets_at: b.resets_at }}
                    span={span}
                    now={now}
                    colorClass="agy"
                    bucketId={b.id}
                  />
                );
              }
              const used = Math.max(0, Math.min(100, 100 - b.left_pct));
              const left = Math.max(0, 100 - used);
              return (
                <div key={b.id} className="u5-meter-row" data-agy-bucket={b.id}>
                  <div className="u5-meter-top">
                    <span className="u5-meter-label">
                      {label} <span className="u5-chip">{badge}</span>
                    </span>
                    <span className="u5-meter-figures">{t('usage.v5.meterNoReset', { used, left })}</span>
                  </div>
                  <div className={`u5-meter-track${used >= 100 ? ' full' : ''}`}>
                    <span className="u5-meter-fill agy" style={{ width: `${used}%` }} />
                  </div>
                </div>
              );
            })}
          </div>
        );
      })}

      <div className="u5-honest-row">
        <span />
        <button type="button" className="btn sm" data-agy-spotlight onClick={onSpotlightAgy}>
          {t('usage.v5.agySpotlight')}
        </button>
      </div>
    </div>
  );
}

export interface UsageLimitAccountItem {
  r: AccountUsage;
  agent: AccountAgent;
  title: string;
  key: string;
  displayLabel?: string;
  machineId?: string;
  machineName?: string;
  machines?: string[];
  local?: boolean;
  freshness?: MachineFreshness;
  cachedAt?: number | null;
}

export function UsageLimits({
  t,
  core,
  accounts,
  agyLimits,
  agyCards,
  showMachineSource = false,
  rowsLoaded,
  filteredByAccount,
  nameOf,
  now,
  resetsOn,
  resets,
  quota,
  prefsOpen,
  onTogglePrefs,
  linkNote,
  onSpotlightAgy,
}: {
  t: T;
  core: CoreClient;
  accounts: UsageLimitAccountItem[];
  agyLimits?: AgyLimits | null;
  agyCards?: DedupedAgyLimit[];
  showMachineSource?: boolean;
  rowsLoaded: boolean;
  filteredByAccount?: boolean;
  nameOf: (r: AccountUsage) => string;
  now: number;
  resetsOn: boolean;
  resets: {
    lines: Record<string, ResetLine>;
    log: ResetEntry[];
    logProblem?: LogProblem;
    use: (id: string) => Promise<void>;
    confirm: (id: string, open: boolean) => void;
  };
  quota: ReturnType<typeof useClaudeQuota>;
  prefsOpen: boolean;
  onTogglePrefs: (open: boolean) => void;
  linkNote: (r: AccountUsage) => ReactNode;
  onSpotlightAgy: () => void;
}) {
  let renderedCodexPrefs = false;
  let renderedClaudeQuota = false;
  return (
    <div className="u5-limits-list" role="group" aria-label={t('usage.v4.limits')}>
      {accounts.map(({ r, agent, title, key, displayLabel, machineId, machineName, machines, local, freshness, cachedAt }) => {
        const isLocal = local !== false;
        const readLine = agent === 'codex' && isLocal ? resets.lines[r.id]?.read : undefined;
        const sessionLim = readLine?.session ?? r.session;
        const weeklyLim = readLine?.weekly ?? r.weekly;
        // OD28-01h: a failed Anthropic read hides the account's model lines and says why.
        const quotaFailed = agent === 'claude' && isLocal ? quota.failed(r.id) : undefined;
        const extraLims = quotaFailed ? [] : r.extra_limits ?? [];
        const showQuota = agent === 'claude' && isLocal && !renderedClaudeQuota;
        if (showQuota) renderedClaudeQuota = true;
        const hasAny = Boolean(sessionLim || weeklyLim || extraLims.length > 0);
        const showPrefs = agent === 'codex' && !renderedCodexPrefs;
        if (showPrefs) renderedCodexPrefs = true;
        const sourceChip = limitSourceLabel(t, now, machineName, freshness, cachedAt, showMachineSource, machines);

        const isAhead = [
          sessionLim ? { lim: sessionLim, span: 5 * 3600 } : null,
          weeklyLim ? { lim: weeklyLim, span: 7 * 86_400 } : null,
        ].some((item) => {
          if (!item) return false;
          const used = 100 - item.lim.left_pct;
          const pace = Math.min(100, Math.max(0, 100 * (1 - (item.lim.resets_at - now / 1000) / item.span)));
          return used > pace + 4;
        });

        return (
          <div
            key={key}
            className="u5-limit-card"
            data-limit={key}
            data-limit-source={machineId}
            data-limit-freshness={freshness}
            data-limit-machines={machines?.length}
            tabIndex={-1}
          >
            <div className="u5-limit-head">
              <div className={`u5-limit-who ${agent}`}>
                <AgentLogo kind={agent} size={14} />
                <span>
                  {title} · {displayLabel ?? nameOf(r)}
                </span>
                <span className="u5-chip">
                  {t(
                    agent === 'claude'
                      ? 'usage.v5.statuslineHook'
                      : readLine?.session || readLine?.weekly
                        ? 'usage.v5.appServerChip'
                        : 'usage.v5.localRecordsChip',
                  )}
                </span>
                {sourceChip && (
                  <span className="u5-chip" data-limit-source-chip title={sourceChip.title}>
                    {sourceChip.text}
                  </span>
                )}
              </div>
              <span className={`u5-chip${hasAny && !isAhead ? ' ok' : ''}`}>
                {hasAny ? t(isAhead ? 'usage.v5.aheadChip' : 'usage.v5.withinPace') : t('usage.v4.noRecords')}
              </span>
            </div>

            {isLocal && r.link && <div className="u5-link-note">{linkNote(r)}</div>}

            {sessionLim && (
              <WideMeter
                t={t}
                label={t('usage.v5.window5h')}
                badge={t('usage.v5.badge5h')}
                limit={sessionLim}
                span={5 * 3600}
                now={now}
                colorClass={agent}
              />
            )}

            {weeklyLim && (
              <WideMeter
                t={t}
                label={t('usage.v5.windowWeekly')}
                badge={t('usage.v5.badge7d')}
                limit={weeklyLim}
                span={7 * 86_400}
                now={now}
                colorClass={agent}
              />
            )}

            {extraLims.map((ex) => (
              <WideMeter
                key={ex.key}
                t={t}
                label={extraWindowLabel(t, ex.key)}
                badge={t(ex.window_mins === 300 ? 'usage.v5.badge5h' : 'usage.v5.badge7d')}
                limit={ex.limit}
                span={(ex.window_mins ?? 7 * 24 * 60) * 60}
                now={now}
                colorClass={agent}
              />
            ))}

            {quotaFailed && (
              <div className="u5-absent-hint" role="status" data-claude-quota-error>
                {t('claudeQuota.failed', { reason: quotaFailed })}
              </div>
            )}
            {showQuota && <ClaudeQuotaSettings t={t} quota={quota} />}

            {agent === 'claude' && !sessionLim && (
              <div className="u5-absent-hint">
                <span>{t('usage.v5.claude5hAbsent')}</span>
                <a
                  href={CLAUDE_USAGE_URL}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="u5-ext-link"
                  onClick={(e) => {
                    e.preventDefault();
                    void openExternal(CLAUDE_USAGE_URL);
                  }}
                >
                  {t('usage.v5.openClaudeUsage')}
                </a>
              </div>
            )}

            {isLocal && agent === 'codex' && resetsOn && (
              <div className="u5-reset-row">
                <ResetLineView
                  t={t}
                  line={resets.lines[r.id] ?? {}}
                  onAsk={() => resets.confirm(r.id, true)}
                  onUse={() => void resets.use(r.id)}
                  onCancel={() => resets.confirm(r.id, false)}
                />
              </div>
            )}

            {showPrefs && (
              <details
                className="u5-quiet-prefs"
                open={prefsOpen}
                onToggle={(e) => onTogglePrefs((e.currentTarget as HTMLDetailsElement).open)}
              >
                <summary>{t('usage.v5.codexResetPrefs')}</summary>
                <div className="u5-prefs-body">
                  <CodexResetSettings t={t} core={core} />
                  {resetsOn && <ResetLog t={t} log={resets.log} problem={resets.logProblem} />}
                </div>
              </details>
            )}
          </div>
        );
      })}

      {/* Fallback Codex reset preferences card once accounts finish loading with no Codex account shown, so Settings search & palette always reach these fields without remounting focus mid-load. */}
      {rowsLoaded && !renderedCodexPrefs && (
        <div className="u5-limit-card" data-codex-reset-prefs tabIndex={-1}>
          <details
            className="u5-quiet-prefs"
            open={prefsOpen}
            onToggle={(e) => onTogglePrefs((e.currentTarget as HTMLDetailsElement).open)}
          >
            <summary>{t('usage.v5.codexResetPrefs')}</summary>
            <div className="u5-prefs-body">
              <CodexResetSettings t={t} core={core} />
              {resetsOn && <ResetLog t={t} log={resets.log} problem={resets.logProblem} />}
            </div>
          </details>
        </div>
      )}

      {/* Antigravity limits card(s): per-machine in fleet view, honest local notice fallback otherwise. */}
      {!filteredByAccount &&
        (agyCards && agyCards.length > 0 ? (
          agyCards.map((card) => (
            <AgyLimitsCard
              key={card.key}
              t={t}
              agyLimits={card.limits}
              now={now}
              onSpotlightAgy={onSpotlightAgy}
              cardKey={agyCards.length === 1 && (card.hasLocal || card.local) ? 'antigravity:local' : card.key}
              accountLabel={card.accountLabel}
              machineId={card.machineId}
              machineName={card.machineName}
              machines={card.machines}
              freshness={card.freshness}
              cachedAt={card.cachedAt}
              showSource={showMachineSource}
            />
          ))
        ) : (
          <AgyLimitsCard t={t} agyLimits={agyLimits ?? null} now={now} onSpotlightAgy={onSpotlightAgy} />
        ))}
    </div>
  );
}
