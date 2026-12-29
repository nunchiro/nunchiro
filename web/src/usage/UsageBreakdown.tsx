// The Breakdown under the chart of Cost and Tokens: by model, by period or by project, with the provider in front first.
import type { ReactNode } from 'react';
import type { Key } from '../i18n';
import { tokens } from '../settings/accounts/AccountsPage';
import type { Session } from '../types';
import {
  PROVIDERS,
  ProviderMark,
  byProject,
  formatCell,
  formatCost,
  modelProvider,
  pct,
  tabKeys,
  type Days,
  type Detail,
  type Dim,
  type Gran30,
  type ProviderId,
  type SeriesPoint,
  type SplitTotals,
} from './UsageDetail';
import { fmtUsd } from './UsageChart';
import { weekRows } from './usageNumbers';

type T = (key: Key, args?: Record<string, string | number>) => string;
type Col = { text: ReactNode; cls?: string };

const base = (p: string) => p.split('/').filter(Boolean).pop() ?? p;

/** What each provider has in one row, against the longest row. With a provider in front the others are one grey part. */
function SplitBar({ by, max, spot }: { by: Record<ProviderId, number>; max: number; spot: ProviderId | null }) {
  const rest = PROVIDERS.reduce((n, p) => n + (p.id === spot ? 0 : by[p.id]), 0);
  const parts: [string, number][] = spot ? [[spot, by[spot]], ['rest', rest]] : PROVIDERS.map((p) => [p.id, by[p.id]]);
  return (
    <span className="u5-mini-track" aria-hidden="true">
      {parts.filter(([, v]) => v > 0).map(([p, v]) => (
        <i key={p} className={`u5-mini-seg ${p}`} data-p={p === 'rest' ? undefined : p} style={{ width: `calc(${((100 * v) / max).toFixed(2)}% - 1px)` }} />
      ))}
    </span>
  );
}

export function UsageBreakdown({ t, detail, loading, days, range, accounts, isCost, spot, series, sessions, dim, onDim, gran30, onGran30, worktreeRollup, onWorktreeRollup, kept, weeksNote, multiMachine = false, singleRemoteAlias = null }: {
  t: T;
  detail: Detail | null;
  loading: boolean;
  days: Days;
  range: string;
  /** How many accounts the numbers come from; null while they are not read. */
  accounts: number | null;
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
  /** Where the records are kept. */
  kept: string;
  /** Which Mac is not in the weeks, or nothing. */
  weeksNote: string;
  multiMachine?: boolean;
  singleRemoteAlias?: string | null;
}) {
  const weekly = days === '90' || (days === '30' && gran30 === 'week');
  const periodCol = t(days === '1' ? 'usage.v5.colHour' : weekly ? 'usage.v5.colWeek' : 'usage.v5.colDay');
  const dims: { id: Dim; label: string }[] = [
    { id: 'model', label: t('usage.v4.tabModel') },
    { id: 'period', label: days === '30' ? t('usage.cost.period') : periodCol },
    { id: 'project', label: t('usage.v4.tabProject') },
  ];
  const valueOf = (s: SplitTotals) => (isCost ? s.cost_micro : s.tokens);
  const providerHead = (id: ProviderId): ReactNode => (
    <span data-p={id}>
      <i className="u5-swatch" />
      {PROVIDERS.find((p) => p.id === id)!.name}
    </span>
  );
  const main = t(isCost ? 'usage.v4.colCost' : 'usage.v4.colTokens');
  const other = t(isCost ? 'usage.v4.colTokens' : 'usage.v4.colCost');
  /** The two amounts of a row: the one of this view, then the other one. */
  const amounts = (s: SplitTotals) => {
    const cost = formatCost(s, t);
    const tok = { text: tokens(s.tokens), title: undefined };
    return isCost ? [cost, tok] : [tok, cost];
  };
  const unknown = (s: SplitTotals) => isCost && s.tokens > 0 && s.unpriced >= s.tokens;

  let cols: Col[] = [];
  let rows: ReactNode[] = [];
  if (dim === 'model') {
    const models = [...(detail?.models ?? [])].sort(
      (a, b) => Number(modelProvider(b) === spot) - Number(modelProvider(a) === spot) || valueOf(b) - valueOf(a) || b.tokens - a.tokens,
    );
    const all = models.reduce((n, m) => n + valueOf(m), 0);
    const max = Math.max(...models.map(valueOf), 0);
    cols = [{ text: t('usage.v4.colModel') }, { text: '', cls: 'u5-barcol' }, { text: t('usage.v4.colShare') }, { text: main, cls: 'u5-main' }, { text: other }, { text: t('usage.v4.colCache') }];
    rows = models.map((m) => {
      const prov = modelProvider(m);
      const name = m.key || t('usage.v4.noModel');
      const noPrice = m.tokens > 0 && m.unpriced >= m.tokens;
      const [first, second] = amounts(m);
      return (
        <tr key={`${prov}:${m.key || '__none__'}`} className={spot && spot !== prov ? 'u5-behind' : undefined} data-model-provider={prov} data-p={prov}>
          <td>
            <div className="u5-name-cell">
              <ProviderMark id={prov} size={14} />
              <span className="u5-name-main">{name}</span>
              {noPrice && <small>{t('usage.cost.priceUnknown')}</small>}
            </div>
          </td>
          <td className="u5-barcol">{valueOf(m) > 0 && <SplitBar by={{ claude: 0, codex: 0, antigravity: 0, [prov]: valueOf(m) }} max={max} spot={null} />}</td>
          <td>{unknown(m) ? '—' : `${pct(valueOf(m), all)}%`}</td>
          <td className="u5-main" title={first!.title}>{first!.text}</td>
          <td title={second!.title}>{second!.text}</td>
          <td>{pct(m.parts[3], m.parts[0] + m.parts[3])}%</td>
        </tr>
      );
    });
  } else if (dim === 'period') {
    const list = days === '30' && gran30 === 'week' ? weekRows(series) : [...series].reverse();
    const max = Math.max(...list.map((r) => r.total), 0);
    cols = [{ text: periodCol }, { text: '', cls: 'u5-barcol' }, { text: t('usage.v5.colTotal'), cls: spot ? undefined : 'u5-main' }, ...PROVIDERS.map((p) => ({ text: providerHead(p.id), cls: spot === p.id ? 'spot-col' : undefined }))];
    rows = list.map((r, i) => {
      const cells = [formatCell(r.total, r.totSplit, isCost, t), formatCell(r.c, r.cSplit, isCost, t), formatCell(r.x, r.xSplit, isCost, t), formatCell(r.a, r.aSplit, isCost, t)];
      return (
        <tr key={`${r.d}-${i}`}>
          <td>{r.wd ? `${r.wd}, ${r.d}` : r.d}</td>
          <td className="u5-barcol">{r.total > 0 && <SplitBar by={{ claude: r.c, codex: r.x, antigravity: r.a }} max={max} spot={spot} />}</td>
          {cells.map((c, k) => (
            <td key={k} title={c.title} className={k === 0 ? `${spot ? '' : 'u5-main'}${r.totSplit.tokens > 0 ? '' : ' u5-nil'}` : spot === PROVIDERS[k - 1]!.id ? 'spot-col' : undefined}>
              {c.text}
            </td>
          ))}
        </tr>
      );
    });
  } else {
    const projects = byProject(detail?.folders ?? [], sessions, worktreeRollup, multiMachine, singleRemoteAlias)
      .map((p) => ({ ...p, sum: { tokens: p.tokens, cost_micro: p.cost, unpriced: p.unpriced } }))
      .sort((a, b) => Number(a.project === null) - Number(b.project === null) || valueOf(b.sum) - valueOf(a.sum) || b.tokens - a.tokens);
    const all = projects.reduce((n, p) => n + valueOf(p.sum), 0);
    const max = Math.max(...projects.map((p) => valueOf(p.sum)), 0);
    cols = [
      { text: t('usage.v4.colProject') },
      { text: '', cls: 'u5-barcol' },
      ...(spot ? [{ text: providerHead(spot), cls: 'spot-col' }, { text: t(isCost ? 'usage.cost.allCost' : 'usage.cost.allTokens') }] : [{ text: t('usage.v4.colShare') }, { text: main, cls: 'u5-main' }]),
      { text: other },
      { text: t('usage.v4.colSessions') },
    ];
    rows = projects.map((r) => {
      const [first, second] = amounts(r.sum);
      const part = spot && r.by[spot];
      const front = part && (part.tokens > 0 ? amounts(part)[0]! : { text: isCost ? fmtUsd(0) : '0', title: undefined });
      const sub = r.of ? t('usage.cost.worktreeOf', { name: base(r.of) }) : r.trees.size > 0 ? t(r.trees.size === 1 ? 'usage.cost.worktreeOne' : 'usage.v5.worktreesSub', { n: r.trees.size }) : '';
      return (
        <tr key={`${r.machineId ?? ''}:${r.project ?? '__other__'}`} data-project-machine={r.machineId}>
          <td title={r.project ?? t('usage.v4.other')}>
            <div className="u5-name-cell u5-wrap">
              <span className="u5-name-main">{r.project === null ? t('usage.v4.other') : base(r.project)}</span>
              {r.machineName && <em data-project-machine-chip={r.machineId}>{r.machineName}</em>}
              {sub && <small>{sub}</small>}
            </div>
          </td>
          <td className="u5-barcol">{max > 0 && <SplitBar by={{ claude: valueOf(r.by.claude), codex: valueOf(r.by.codex), antigravity: valueOf(r.by.antigravity) }} max={max} spot={spot} />}</td>
          {front ? <td className="spot-col" title={front.title}>{front.text}</td> : <td>{unknown(r.sum) ? '—' : `${pct(valueOf(r.sum), all)}%`}</td>}
          <td className={spot ? undefined : 'u5-main'} title={first!.title}>{first!.text}</td>
          <td title={second!.title}>{second!.text}</td>
          <td>{r.sessions}</td>
        </tr>
      );
    });
  }

  return (
    <div className="u5-card">
      <div className="u5-break-head">
        <h2 className="u5-h">{t('usage.v5.breakdown')}</h2>
        <span className="u5-break-meta">{accounts === null ? range : t('usage.cost.headMeta', { range, n: accounts })}</span>
        <div className="u5-break-controls">
          {dim === 'project' && (
            <label className="u5-inline-check" data-worktree-rollup>
              <input type="checkbox" checked={worktreeRollup} onChange={(e) => onWorktreeRollup(e.target.checked)} />
              <span>{t('usage.v5.rollupWorktrees')}</span>
            </label>
          )}
          {dim === 'period' && days === '30' && (
            <div className="u5-seg sm" role="group" aria-label={t('usage.v5.granAria')}>
              <button type="button" data-gran="day" aria-pressed={gran30 === 'day'} onClick={() => onGran30('day')}>{t('usage.cost.granDay')}</button>
              <button type="button" data-gran="week" aria-pressed={gran30 === 'week'} onClick={() => onGran30('week')}>{t('usage.v5.colWeek')}</button>
            </div>
          )}
          <div className="u5-seg sm" role="tablist" aria-label={t('usage.v4.by')} onKeyDown={tabKeys}>
            {dims.map((d) => (
              <button key={d.id} id={`u5-dim-${d.id}`} type="button" role="tab" data-dim={d.id} aria-selected={dim === d.id} tabIndex={dim === d.id ? 0 : -1} onClick={() => onDim(d.id)}>
                {d.label}
              </button>
            ))}
          </div>
        </div>
      </div>
      <div className="u5-table-scroll" role="tabpanel" aria-labelledby={`u5-dim-${dim}`}>
        {!detail && loading ? (
          <p className="dim u5-empty-note">{t('usage.v4.loading')}</p>
        ) : (
          <table className="u5-bt">
            <thead>
              <tr>{cols.map((c, i) => <th key={i} scope="col" className={c.cls}>{c.text}</th>)}</tr>
            </thead>
            <tbody>
              {rows.length > 0 ? rows : (
                <tr>
                  <td colSpan={cols.length} className="u5-empty">{t('usage.v4.noRange')}</td>
                </tr>
              )}
            </tbody>
          </table>
        )}
      </div>
      <p className="u5-foot-note">
        {(detail?.total.unpriced ?? 0) > 0 && <span>{t('usage.cost.footPrice')}</span>}
        {dim === 'period' && weeksNote && <span data-weeks-without>{weeksNote}</span>}
        <span>{kept} · {t('usage.v5.footNote')}</span>
      </p>
    </div>
  );
}
