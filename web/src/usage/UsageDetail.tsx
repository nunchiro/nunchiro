// The parts of Cost and Tokens on the Usage page: types, amounts, provider tiles and token mix. Limits: UsageLimits.tsx.
// Every figure comes from local records via core `usage_detail` and `account_usage` (ADR 0001: zero vendor API calls).
import type { KeyboardEvent } from 'react';
import type { AccountAgent, AccountUsage as CoreUsage, AgyLimits } from '../api';
import { passed } from '../chrome/usageWindows';
import type { Key } from '../i18n';
import type { Session } from '../types';
import { AgentLogo } from '../tree/AgentLogo';
import { formatCacheAge } from './fleetMerge';
import { THIS_MAC } from '../machines/fleet';
import { fmtTok, fmtUsd } from './UsageChart';
import { daySpan, sumSplits } from './usageNumbers';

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
  /** An older core does not send it. */
  active_days_by_provider?: Record<ProviderId, number>;
  first_day: number;
  daily: number[];
  hours: number[];
  series?: Bucket[];
  agents: Group[];
  models: Group[];
  folders: Group[];
  sessions: Group[];
  partial: boolean;
  /** Only in a merged answer: the Macs whose weeks have other limits, or that sent only a total. `total` has their numbers, `series` does not. */
  weeks_without?: string[];
};
export type Limit = { left_pct: number; resets_at: number };
export type AccountUsage = CoreUsage & { link?: { target: string; status: 'followed' | 'capped' | 'outside' | 'unsafe' }; unpriced_models?: string[] };

export type SeriesPoint = {
  d: string;
  /** Days since 1970; none for an hour. */
  day?: number;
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

export const PROVIDERS: { id: ProviderId; name: string }[] = [
  { id: 'claude', name: 'Claude' },
  { id: 'codex', name: 'Codex' },
  { id: 'antigravity', name: 'Antigravity' },
];

/** Millionths of a dollar as `$3.00`; below a cent `<$0.01`. */
export const dollars = (micro: number) => (micro > 0 && micro < 10_000 ? '<$0.01' : `$${(micro / 1e6).toFixed(2)}`);
export const pct = (n: number, of: number) => (of > 0 ? Math.round((100 * n) / of) : 0);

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

/** Format one cost/token cell honestly (U-18: unpriced usage renders `—` instead of `$0.00`). */
export function formatCell(val: number, split: SplitTotals, isCost: boolean, t: T): { text: string; title?: string } {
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
      return { d: `${hh}:00`, short: t('usage.cost.hourTick', { h: hh }), wknd: false, c, x, a, total, cSplit, xSplit, aSplit, totSplit };
    }
    if (days === '90' || b.span_days > 1) {
      const startLbl = dayShort(b.day);
      return { d: daySpan(b.day, b.day + Math.max(0, b.span_days - 1)), day: b.day, short: startLbl, wknd: false, c, x, a, total, cSplit, xSplit, aSplit, totSplit };
    }
    const { label: wd, wknd } = weekdayOf(b.day, wdNames);
    const lbl = dayShort(b.day);
    const short = days === '7' ? `${wd} ${new Date(b.day * 86_400_000).getUTCDate()}` : lbl;
    return { d: lbl, day: b.day, short, wd, wknd, c, x, a, total, cSplit, xSplit, aSplit, totSplit };
  });
}

export function ProviderMark({ id, size = 13 }: { id: ProviderId; size?: number }) {
  if (id === 'claude') return <AgentLogo kind="claude" size={size} />;
  if (id === 'codex') return <AgentLogo kind="codex" size={size} />;
  return <AgentLogo kind="acp" name="Antigravity" size={size} />;
}

export function modelProvider(g: Group): ProviderId {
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

export function shortAgyGroupLabel(name: string): string {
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

/** The three providers. A press puts one in front, on the whole page; the next press puts it back. */
export function ProviderTiles({ t, splits, isCost, spot, known, onToggle }: {
  t: T;
  splits: Record<ProviderId, SplitTotals>;
  isCost: boolean;
  spot: ProviderId | null;
  /** The records were read, so no tokens means no records. */
  known: boolean;
  onToggle: (p: ProviderId) => void;
}) {
  const valueOf = (s: SplitTotals) => (isCost ? s.cost_micro : s.tokens);
  const total = PROVIDERS.reduce((n, p) => n + valueOf(splits[p.id]), 0);
  return (
    <div className="u5-prov-rows" role="group" aria-label={t('usage.cost.provsAria')}>
      {PROVIDERS.map((p) => {
        const split = splits[p.id];
        const empty = split.tokens <= 0;
        const cell = formatCell(isCost ? split.cost_micro / 1e6 : split.tokens, split, isCost, t);
        const share = pct(valueOf(split), total);
        return (
          <button key={p.id} type="button" className="u5-prov-mini" data-p={p.id} data-spot={p.id} aria-pressed={spot === p.id} title={cell.title} onClick={() => onToggle(p.id)}>
            <ProviderMark id={p.id} size={14} />
            <span className="u5-prov-name">{p.name}</span>
            <span className="u5-prov-pct">{empty || (isCost && split.unpriced >= split.tokens) ? '' : `${share}%`}</span>
            <span className={`u5-prov-num${empty && known ? ' u5-none' : ''}`}>{!known ? '—' : empty ? t('usage.cost.noRecords') : cell.text}</span>
            <span className="u5-prov-bar" aria-hidden="true">
              <i style={{ width: `${share}%` }} />
            </span>
          </button>
        );
      })}
    </div>
  );
}

/** What Antigravity says about its own quota, under the tiles: its cost counts other sessions than its quota. */
export function AgyQuotaLine({ t, quota, now, scope, onOpenLimits }: {
  t: T;
  quota: ActiveAgyQuota | null;
  now: number;
  scope: 'mac' | 'nunchiro';
  onOpenLimits: () => void;
}) {
  const groups = summarizeAgyQuota(quota?.limits, now);
  if (!quota || groups.length === 0) return null;
  const age = quota.stale && quota.staleAt != null ? formatCacheAge(quota.staleAt, now, t) : null;
  const machine = quota.showMachine ? quota.machineName : undefined;
  const meta = machine
    ? t(age ? 'usage.v5.fleet.cachedMachine' : 'usage.v5.fleet.limitFrom', { machine, age: age ?? '' })
    : age && t('usage.v5.fleet.cachedBadge', { age });
  return (
    <div className="u5-agyq" data-p="antigravity" data-agy-quota-note>
      <ProviderMark id="antigravity" size={14} />
      <div>
        <p className={`u5-prov-quota${quota.stale ? ' is-stale' : ''}`} data-agy-quota data-agy-quota-source={quota.machineId} data-agy-quota-stale={quota.stale ? 'true' : 'false'}>
          {groups.map((g) => (
            <span key={g.name} className="u5-prov-quota-chip" data-agy-quota-group={g.label} title={g.name}>
              {formatAgyGroupQuota(g, t)}
            </span>
          ))}
          {meta && <span className="u5-prov-quota-meta" data-agy-quota-meta>{meta}</span>}
        </p>
        <p>{t(scope === 'mac' ? 'usage.v5.agyQuotaNoteMac' : 'usage.v5.agyQuotaNote')}</p>
      </div>
      <button type="button" className="btn sm" data-agy-open-limits onClick={onOpenLimits}>
        {t('usage.v5.agyViewLimits')}
      </button>
    </div>
  );
}

const MIX: Key[] = ['usage.v4.in', 'usage.v4.out', 'usage.v4.cw', 'usage.v4.cr'];

export function TokenMix({ t, sum }: { t: T; sum: Sum }) {
  const all = sum.parts.reduce((a, b) => a + b, 0);
  if (all === 0) return null;
  const [a, b, c, d] = sum.parts.map((p) => pct(p, all)) as [number, number, number, number];
  return (
    <div className="u5-mix">
      <h3 className="u5-h">{t('usage.v4.mix')}</h3>
      <div className="u5-mix-bar" role="img" aria-label={t('usage.v4.mixAria', { a, b, c, d })}>
        {sum.parts.map((v, i) => v > 0 && <span key={MIX[i]} data-m={i} style={{ flex: `${v / all} 1 0` }} />)}
      </div>
      <div className="u5-mix-leg">
        {sum.parts.map((v, i) => (
          <span key={MIX[i]} data-m={i}>
            <i className="u5-swatch" />
            {t(MIX[i]!)} <b>{fmtTok(v)}</b> {[a, b, c, d][i]}%
          </span>
        ))}
      </div>
    </div>
  );
}

/** Arrows, Home and End in a row of tabs: the tab takes the focus and is chosen. */
export function tabKeys(e: KeyboardEvent<HTMLElement>) {
  const tabs = [...e.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]')];
  const i = tabs.indexOf(e.target as HTMLElement);
  const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
  if (i < 0 || to === undefined) return;
  e.preventDefault();
  const next = tabs[(to + tabs.length) % tabs.length]!;
  next.focus();
  next.click();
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

/** The project that a worktree folder belongs to; null for a project folder itself. */
function treeHome(folder: string, project: string | null) {
  if (project) return worktreeOf(folder, project) ? project : null;
  const { root, tree } = stripWorktreeRoot(folder);
  return tree ? root : null;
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
      /** The project of a worktree that stands alone here. */
      of: string | null;
      by: Record<ProviderId, SplitTotals>;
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
      of: !rollup && g.key ? treeHome(g.key, projectOf(g.key, machineHomes)) : null,
      by: { claude: normSplit(), codex: normSplit(), antigravity: normSplit() },
    };
    if (extraTree) row.trees.add(extraTree);
    row.tokens += g.tokens;
    row.cost += g.cost_micro;
    row.unpriced += g.unpriced;
    row.sessions += g.sessions;
    if (g.by_provider) for (const p of PROVIDERS) row.by[p.id] = sumSplits([row.by[p.id], normSplit(g.by_provider[p.id])]);
    else row.by[modelProvider(g)] = sumSplits([row.by[modelProvider(g)], normSplit(g)]);
    if (g.tokens > row.topTokens) Object.assign(row, { top: g.top_model, topTokens: g.tokens });
    out.set(mapKey, row);
  }
  return [...out.values()].sort((a, b) => (a.project === null ? 1 : b.project === null ? -1 : b.tokens - a.tokens));
}
