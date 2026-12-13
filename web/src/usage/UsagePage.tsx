// Settings · Usage: 3-tab Cost | Tokens | Limits, clickable provider spotlight, unified Trend | Bars chart,
// range-synced Breakdown, and Limits with hidden absent Claude 5h windows, duration-classified Codex 5h/7d,
// collapsible Codex reset preferences, and honest Antigravity local card (ADR 0001: zero billing API calls).
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { Key } from '../i18n';
import { accountName, type Account, type AgyLimits, type CoreClient } from '../api';
import { usageAsk } from '../settings/accounts/AccountsPage';
import { PageSummary } from '../settings/shell/PageActions';
import type { Session } from '../types';
import '../settings/accounts/accounts.css';
import { useResets, useResetsOn } from './CodexResets';
import { UsageChart, fmtTok } from './UsageChart';
import {
  AGENTS,
  type AccountUsage,
  type ChartKind,
  type Days,
  type Detail,
  type Dim,
  type Gran30,
  type Mode,
  type ProviderId,
  type SplitTotals,
  ProviderSpotlight,
  TokenMix,
  UsageBreakdown,
  UsageLimits,
  buildSeries,
  dollars,
  formatCost,
  pct,
} from './UsageDetail';
import './usage-v4.css';
import { ErrorDetails, ErrorLine, plainError, rawError } from '../errors';

export { dollars };
const RANGE_KEY = 'nunchiro.usage.range.v1';
type Scope = 'mac' | 'nunchiro';
type T = (key: Key, args?: Record<string, string | number>) => string;
const REFRESH_MS = 60_000;

const LAST_KEY = 'nunchiro.usage.last.v1';
type Kept = { rows?: AccountUsage[]; agyLimits?: AgyLimits | null; details?: [string, { detail: Detail; updated: number }][] };
let kept: Kept | null = null;
const lastKept = (): Kept => {
  if (kept) return kept;
  try {
    kept = JSON.parse(localStorage.getItem(LAST_KEY) ?? '{}') as Kept;
  } catch {
    kept = {};
  }
  return kept;
};
const keep = (patch: Kept) => {
  kept = { ...lastKept(), ...patch };
  try {
    localStorage.setItem(LAST_KEY, JSON.stringify(kept));
  } catch {
    // memory only: this window still shows them
  }
};
const keptDetail = (q: string) => {
  const entry = lastKept().details?.find(([k]) => k === q)?.[1];
  return entry && Array.isArray(entry.detail?.series) && entry.detail.series.length > 0 ? entry : undefined;
};

/** The note under an account name when its default folder is a link: where it goes, or why it was not read. */
function LinkNote({ t, link, onAllow }: { t: T; link: NonNullable<AccountUsage['link']>; onAllow: (target: string) => Promise<void> }) {
  const key = { followed: 'usage.viaLink', capped: 'usage.viaLink', outside: 'usage.linkOutside', unsafe: 'usage.linkUnsafe' } as const;
  const [busy, setBusy] = useState(false);
  return (
    <>
      <div className={link.status === 'outside' || link.status === 'unsafe' ? 'dim' : 'dim mono'} data-menu="path" data-menu-arg={link.target} title={link.target}>
        {t(key[link.status], { target: link.target })}
      </div>
      {link.status === 'outside' && (
        <button
          type="button"
          className="btn sm"
          disabled={busy}
          aria-busy={busy}
          title={link.target}
          onClick={() => {
            setBusy(true);
            void onAllow(link.target).finally(() => setBusy(false));
          }}
        >
          {t('usage.allowFolder')}
        </button>
      )}
    </>
  );
}

/** Background warm-up on first launch so opening Settings > Usage renders cached numbers immediately. */
export async function warmUsage(core: CoreClient) {
  if (lastKept().rows) return;
  try {
    const replyUsage = await core.accountUsage();
    keep({ rows: replyUsage.rows as AccountUsage[], agyLimits: replyUsage.agy_limits ?? null });
    const q = JSON.stringify({ days: 30 });
    const reply = (await core.request({ op: 'usage_detail', days: 30 })) as { detail: Detail };
    keep({ details: [[q, { detail: reply.detail, updated: Date.now() }]] });
  } catch {
    // The page reads again when it opens and says what failed.
  }
}

const jumped: { last: object | null } = { last: null };

function focusIntent(focus?: { key: string; n: number; at?: string } | null): { limits: boolean; prefs: boolean } {
  if (!focus) return { limits: false, prefs: false };
  const k = focus.key;
  const at = focus.at ?? '';
  if (k === 'usage.codex_resets' || k === 'usage.codex_reset_agent' || at.includes('usage.codex_reset')) {
    return { limits: true, prefs: true };
  }
  if (k.startsWith('[data-limit=') || at.startsWith('[data-limit=')) {
    return { limits: true, prefs: false };
  }
  return { limits: false, prefs: false };
}

export function UsagePage({
  t,
  core,
  focus,
}: {
  t: T;
  core: CoreClient;
  focus?: { key: string; n: number; at?: string } | null;
}) {
  const [rows, setRows] = useState<AccountUsage[] | null>(() => lastKept().rows ?? null);
  const [agyLimits, setAgyLimits] = useState<AgyLimits | null>(() => lastKept().agyLimits ?? null);
  const [read, setRead] = useState(false);
  const [labels, setLabels] = useState<Account[]>([]);
  const [error, setError] = useState(false);
  const busy = useRef(false);
  const again = useRef(false);

  const rootRef = useRef<HTMLElement>(null);
  const initialFocus = focus && focus !== jumped.last ? focusIntent(focus) : { limits: false, prefs: false };
  const [mode, setMode] = useState<Mode>(() => (initialFocus.limits ? 'limits' : 'cost'));
  const [chart, setChart] = useState<ChartKind>('trend');
  const [spot, setSpot] = useState<ProviderId | null>(null);
  const [dim, setDim] = useState<Dim>('period');
  const [gran30, setGran30] = useState<Gran30>('week');
  const [worktreeRollup, setWorktreeRollup] = useState(true);
  const [prefsOpen, setPrefsOpen] = useState(() => initialFocus.prefs);

  // Switch to Limits tab (and expand reset preferences + clear account filter when jumping to a reset field) once per unique focus trigger.
  useEffect(() => {
    if (!focus || focus === jumped.last) return;
    jumped.last = focus;
    const intent = focusIntent(focus);
    if (intent.limits) setMode('limits');
    if (intent.prefs) {
      setPrefsOpen(true);
      setAccount('');
    }
  }, [focus]);

  // Esc clears active provider spotlight in bubble phase (respecting IME, inputs, defaultPrevented, and open overlays).
  useEffect(() => {
    if (!spot) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented || e.isComposing || e.keyCode === 229) return;
      const target = e.target as HTMLElement | null;
      const active = document.activeElement as HTMLElement | null;
      const fieldSel = 'input, textarea, select, [contenteditable]:not([contenteditable="false"])';
      if (target?.closest(fieldSel) || active?.closest(fieldSel)) return;
      const host = rootRef.current?.closest('[role="dialog"]') ?? null;
      const otherOverlay = [...document.querySelectorAll('[role="dialog"], [role="alertdialog"], [role="menu"]')].some(
        (el) => el !== host,
      );
      if (otherOverlay) return;
      e.preventDefault();
      setSpot(null);
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [spot]);

  const load = useCallback(async (forceRefresh = false) => {
    if (busy.current) return;
    busy.current = true;
    try {
      const reply = await core.accountUsage(false, forceRefresh);
      const fresh = reply.rows as AccountUsage[];
      const freshAgy = reply.agy_limits ?? null;
      setRows(fresh);
      setAgyLimits(freshAgy);
      keep({ rows: fresh, agyLimits: freshAgy });
      setRead(true);
      setError(false);
    } catch {
      setError(true);
    } finally {
      busy.current = false;
      if (again.current) {
        again.current = false;
        void load();
      }
    }
  }, [core]);

  const [allowError, setAllowError] = useState('');

  useEffect(() => {
    void load();
    core.accounts().then(
      (r) => setLabels(r.accounts),
      () => {},
    );
    const tick = () => document.visibilityState === 'visible' && void load();
    const timer = setInterval(tick, REFRESH_MS);
    window.addEventListener('focus', tick);
    return () => {
      clearInterval(timer);
      window.removeEventListener('focus', tick);
    };
  }, [core, load]);

  const [days, setDaysState] = useState<Days>(() => {
    try {
      const v = localStorage.getItem(RANGE_KEY);
      return v === '1' || v === '7' || v === '30' || v === '90' ? v : '30';
    } catch {
      return '30';
    }
  });
  const setDays = (d: Days) => {
    setDaysState(d);
    try {
      localStorage.setItem(RANGE_KEY, d);
    } catch {
      // memory only
    }
  };

  const [scope, setScope] = useState<Scope>('mac');
  const [account, setAccount] = useState(() => (initialFocus.prefs ? '' : usageAsk.account || ''));
  useEffect(() => {
    if (!usageAsk.account) return;
    setAccount(usageAsk.account);
    usageAsk.account = '';
  }, []);
  useEffect(() => {
    if (rows && account && !rows.some((r) => `${r.agent}:${r.id}` === account)) setAccount('');
  }, [rows, account]);

  const [sessions, setSessions] = useState<Session[]>([]);
  const [now, setNow] = useState(() => Date.now());
  const [resetsOn] = useResetsOn(core);
  const resets = useResets(core);

  const query = JSON.stringify({
    days: Number(days),
    account: account || undefined,
    sessions:
      scope === 'nunchiro'
        ? [...new Set(sessions.flatMap((s) => (s.agent_session_id ? [s.agent_session_id, s.id] : [s.id])))]
        : undefined,
  });

  type DetailRecord = {
    queryKey: string;
    state: 'idle' | 'loading' | 'ready' | 'error';
    data: Detail | null;
    updatedAt: number | null;
    error: string;
  };
  const initialRecord = (q: string): DetailRecord => {
    const k = keptDetail(q);
    return k
      ? { queryKey: q, state: 'ready', data: k.detail, updatedAt: k.updated, error: '' }
      : { queryKey: q, state: 'loading', data: null, updatedAt: null, error: '' };
  };
  const [detailState, setDetailState] = useState<DetailRecord>(() => initialRecord(query));
  const activeQuery = useRef(query);
  const reqSeq = useRef(0);

  const loadDetail = useCallback(
    async (q: string) => {
      activeQuery.current = q;
      const seq = ++reqSeq.current;
      setDetailState((cur) => {
        if (cur.queryKey === q) {
          return cur.data ? cur : { ...cur, state: 'loading', error: '' };
        }
        const k = keptDetail(q);
        return k
          ? { queryKey: q, state: 'ready', data: k.detail, updatedAt: k.updated, error: '' }
          : { queryKey: q, state: 'loading', data: null, updatedAt: null, error: '' };
      });
      try {
        const reply = (await core.request({ op: 'usage_detail', ...JSON.parse(q) })) as { detail: Detail };
        if (activeQuery.current !== q || reqSeq.current !== seq) return;
        const at = Date.now();
        setDetailState({ queryKey: q, state: 'ready', data: reply.detail, updatedAt: at, error: '' });
        keep({
          details: [
            [q, { detail: reply.detail, updated: at }] as [string, { detail: Detail; updated: number }],
            ...(lastKept().details ?? []).filter(([k]) => k !== q),
          ].slice(0, 4),
        });
      } catch (e) {
        if (activeQuery.current !== q || reqSeq.current !== seq) return;
        const msg = rawError(e);
        setDetailState((cur) => ({
          queryKey: q,
          state: 'error',
          data: cur.queryKey === q ? cur.data : null,
          updatedAt: cur.queryKey === q ? cur.updatedAt : null,
          error: msg,
        }));
      }
    },
    [core],
  );

  const allow = async (target: string) => {
    setAllowError('');
    try {
      await core.request({ op: 'quit_settings', patch: { usage_allow_link: target } });
      if (busy.current) again.current = true;
      void load();
      void loadDetail(query);
    } catch (e) {
      setAllowError(rawError(e));
    }
  };

  const first = read || error;
  useLayoutEffect(() => {
    activeQuery.current = query;
    setDetailState((cur) => (cur.queryKey === query ? cur : initialRecord(query)));
  }, [query]);
  useEffect(() => {
    if (first) void loadDetail(query);
  }, [first, query, loadDetail]);

  const activeDetail: DetailRecord = detailState.queryKey === query ? detailState : initialRecord(query);
  const detail = activeDetail.data;
  const detailError = activeDetail.error;
  const updated = activeDetail.updatedAt;

  const loadSessions = useCallback(
    () =>
      core.request({ op: 'snapshot' }).then(
        (r) => setSessions((r as { sessions: Session[] }).sessions),
        () => {},
      ),
    [core],
  );
  useEffect(() => void loadSessions(), [loadSessions]);

  const refresh = () => {
    setNow(Date.now());
    void load(true);
    void loadSessions();
    void loadDetail(query);
    if (resetsOn) void resets.refresh((rows ?? []).filter((r) => r.agent === 'codex').map((r) => r.id));
  };

  const ownName = (agent: string) => accountName(t, labels.find((a) => a.agent === agent && a.default) ?? { default: true, label: 'Default' });
  const name = (r: AccountUsage) => (r.id === 'own' ? ownName(r.agent) : labels.find((a) => a.agent === r.agent && a.id === r.id)?.label ?? r.id.slice(0, 8));

  const accounts = AGENTS.flatMap(([agent, title]) => (rows ?? []).filter((r) => r.agent === agent).map((r) => ({ r, agent, title, key: `${agent}:${r.id}` })));
  const visibleAccounts = accounts.filter((a) => !account || a.key === account);

  const ranges: { id: Days; short: string; full: string }[] = [
    { id: '1', short: t('usage.v5.range1d'), full: t('usage.col.day') },
    { id: '7', short: t('usage.v5.range7d'), full: t('usage.col.week') },
    { id: '30', short: t('usage.v5.range30d'), full: t('usage.v4.d30') },
    { id: '90', short: t('usage.v5.range90d'), full: t('usage.v4.d90') },
  ];
  const rangeName = ranges.find((r) => r.id === days)!.full;

  const isCost = mode === 'cost';
  const showMetrics = mode === 'cost' || mode === 'tokens';
  const series = buildSeries(detail, days, isCost, t);

  const provGroup = (id: ProviderId) => detail?.agents.find((g) => g.key === id);
  const cGroup = provGroup('claude');
  const xGroup = provGroup('codex');
  const aGroup = provGroup('antigravity');

  const provValues: Record<ProviderId, number> = {
    claude: isCost ? (cGroup?.cost_micro ?? 0) / 1e6 : (cGroup?.tokens ?? 0),
    codex: isCost ? (xGroup?.cost_micro ?? 0) / 1e6 : (xGroup?.tokens ?? 0),
    antigravity: isCost ? (aGroup?.cost_micro ?? 0) / 1e6 : (aGroup?.tokens ?? 0),
  };
  const provSplits: Record<ProviderId, SplitTotals> = {
    claude: { tokens: cGroup?.tokens ?? 0, cost_micro: cGroup?.cost_micro ?? 0, unpriced: cGroup?.unpriced ?? 0 },
    codex: { tokens: xGroup?.tokens ?? 0, cost_micro: xGroup?.cost_micro ?? 0, unpriced: xGroup?.unpriced ?? 0 },
    antigravity: { tokens: aGroup?.tokens ?? 0, cost_micro: aGroup?.cost_micro ?? 0, unpriced: aGroup?.unpriced ?? 0 },
  };

  const emptySum = { tokens: 0, parts: [0, 0, 0, 0] as [number, number, number, number], cost_micro: 0, cache_saved_micro: 0, unpriced: 0, turns: 0 };
  const activeSum =
    spot === 'claude'
      ? cGroup ?? emptySum
      : spot === 'codex'
        ? xGroup ?? emptySum
        : spot === 'antigravity'
          ? aGroup ?? emptySum
          : detail?.total ?? emptySum;

  const activeSessions =
    spot === 'claude'
      ? cGroup?.sessions ?? 0
      : spot === 'codex'
        ? xGroup?.sessions ?? 0
        : spot === 'antigravity'
          ? aGroup?.sessions ?? 0
          : (detail?.agents ?? []).reduce((s, g) => s + g.sessions, 0);

  const spotNames: Record<ProviderId, string> = { claude: 'Claude', codex: 'Codex', antigravity: 'Antigravity' };
  const kicker = spot
    ? t(isCost ? 'usage.v5.kickerCostSpot' : 'usage.v5.kickerTokensSpot', { range: rangeName, provider: spotNames[spot] })
    : t(isCost ? 'usage.v5.kickerCost' : 'usage.v5.kickerTokens', { range: rangeName });

  const costFmt = formatCost(activeSum, t);
  const headlineVal = !detail || activeSum.tokens === 0
    ? '—'
    : isCost
      ? costFmt.text
      : fmtTok(activeSum.tokens);

  const cacheHitPct = pct(activeSum.parts[3], activeSum.parts[0] + activeSum.parts[3]);
  const savedMicro = activeSum.cache_saved_micro ?? 0;
  const cachePill =
    activeSum.tokens > 0
      ? isCost
        ? savedMicro > 0
          ? t('usage.v5.cacheSaved', { amount: dollars(savedMicro), pct: cacheHitPct })
          : t('usage.v5.cachePctOnly', { pct: cacheHitPct })
        : t('usage.v5.cacheHit', { tokens: fmtTok(activeSum.parts[3]), pct: cacheHitPct })
      : '';

  const activeDaysText =
    days === '1'
      ? t('usage.v5.activeToday')
      : t('usage.v5.activeDays', { n: detail?.active_days ?? 0, days: Number(days) });

  const heroSub = !detail
    ? activeDetail.state === 'loading'
      ? t('usage.v4.loading')
      : ''
    : detail.total.tokens === 0
      ? t('usage.v4.noRange')
      : isCost
        ? t('usage.v5.heroSubCost', { tokens: fmtTok(activeSum.tokens), days: activeDaysText, sessions: activeSessions })
        : t('usage.v5.heroSubTokens', { cost: costFmt.text, days: activeDaysText, sessions: activeSessions });

  const toggleSpot = (p: ProviderId) => setSpot((cur) => (cur === p ? null : p));

  const legendProviders: { id: ProviderId; name: string; key: string }[] = [
    { id: 'claude', name: 'Claude', key: 'claude' },
    { id: 'codex', name: 'Codex', key: 'codex' },
    { id: 'antigravity', name: 'Antigravity', key: 'agy' },
  ];

  return (
    <section id="s-usage" ref={rootRef} aria-label={t('usage.title')} className="accounts ssec usage4">
      <PageSummary parts={[[t('summary.range'), rangeName], [t('summary.accounts'), rows && accounts.length]]} />

      <div className="u5-mode-bar">
        <div className="u5-seg" role="tablist" aria-label={t('usage.v5.viewAria')} data-usage-modes>
          {(['cost', 'tokens', 'limits'] as Mode[]).map((m) => (
            <button
              key={m}
              type="button"
              role="tab"
              data-mode={m}
              aria-selected={mode === m}
              onClick={() => setMode(m)}
            >
              {t(m === 'cost' ? 'usage.v5.tabCost' : m === 'tokens' ? 'usage.v5.tabTokens' : 'usage.v5.tabLimits')}
            </button>
          ))}
        </div>

        <div className="u5-mode-right">
          {showMetrics && (
            <>
              <div className="u5-seg sm" role="group" aria-label={t('usage.v4.range')}>
                {ranges.map((r) => (
                  <button
                    key={r.id}
                    type="button"
                    data-days={r.id}
                    aria-pressed={days === r.id}
                    title={r.full}
                    onClick={() => setDays(r.id)}
                  >
                    {r.short}
                  </button>
                ))}
              </div>
              <select
                className="u5-sel"
                aria-label={t('usage.v4.scope')}
                value={scope}
                onChange={(e) => setScope(e.target.value as Scope)}
              >
                <option value="mac">{t('usage.v5.scopeMacShort')}</option>
                <option value="nunchiro">{t('usage.v5.scopeNunchiroShort')}</option>
              </select>
            </>
          )}
          {(accounts.length > 2 || account !== '') && (
            <select
              className="u5-sel"
              aria-label={t('usage.v4.account')}
              value={account}
              onChange={(e) => setAccount(e.target.value)}
            >
              <option value="">{t('usage.v4.allAccounts')}</option>
              {accounts.map((a) => (
                <option key={a.key} value={a.key}>
                  {a.title} · {name(a.r)}
                </option>
              ))}
            </select>
          )}
          <div className="u5-refresh">
            {updated && (
              <span className="u5-updated">
                {t('usage.v4.updated', {
                  time: new Date(updated).toLocaleTimeString(document.documentElement.lang || undefined, { hour: 'numeric', minute: '2-digit' }),
                })}
              </span>
            )}
            <button
              type="button"
              className="btn sm"
              aria-label={t('usage.v4.refreshAria')}
              disabled={resets.busy}
              aria-busy={resets.busy || undefined}
              onClick={refresh}
            >
              {t('usage.v4.refresh')}
            </button>
          </div>
        </div>
      </div>

      {rows === null && !error && (
        <p className="dim u5-status" role="status">
          {t('usage.loading')}
        </p>
      )}
      {error && (
        <p className="conflict" role="alert">
          {t('usage.error')}
        </p>
      )}
      <ErrorLine t={t} error={detailError} />
      {allowError && (
        <div className="conflict" role="alert">
          {t('usage.allowError', { error: plainError(t, allowError) })}
          <ErrorDetails t={t} details={allowError} />
        </div>
      )}
      {detail?.partial && <p className="dim u5-status">{t('usage.v4.partial')}</p>}

      {showMetrics && (
        <div className="u5-metrics">
          <div className="u5-card">
            <div className="u5-hero-top">
              <div className="u5-hero-left">
                <div className="u5-kicker">{kicker}</div>
                <div className="u5-headline-row">
                  <div className="u5-headline-val" title={isCost ? costFmt.title : undefined}>
                    {headlineVal}
                  </div>
                  {cachePill && <span className="u5-cache-pill">{cachePill}</span>}
                </div>
                {heroSub && (
                  <div className="u5-headline-sub" role={!detail || detail.total.tokens === 0 ? 'status' : undefined}>
                    {heroSub}
                  </div>
                )}
              </div>

              <ProviderSpotlight
                t={t}
                values={provValues}
                splits={provSplits}
                isCost={isCost}
                spot={spot}
                onToggle={toggleSpot}
                onClear={() => setSpot(null)}
              />
            </div>

            <div className="u5-chart-wrap">
              <div className="u5-chart-toolbar">
                <div className="u5-chart-legend">
                  {legendProviders.map((p) => {
                    const cls = spot ? (spot === p.id ? 'spotted' : 'dimmed') : '';
                    return (
                      <button
                        key={p.id}
                        type="button"
                        className={`u5-leg-btn${cls ? ` ${cls}` : ''}`}
                        data-leg-spot={p.id}
                        aria-pressed={spot === p.id}
                        onClick={() => toggleSpot(p.id)}
                      >
                        <i className={`u5-leg-dot ${p.key}${spot === p.id ? ' bright' : ''}`} />
                        {p.name}
                      </button>
                    );
                  })}
                </div>

                <div className="u5-seg xs" role="tablist" aria-label={t('usage.v5.chartType')} data-chart-modes>
                  <button
                    type="button"
                    role="tab"
                    data-chart="trend"
                    aria-selected={chart === 'trend'}
                    onClick={() => setChart('trend')}
                  >
                    <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                      <path d="M2 12.5 5.5 8.5 8.8 10 14 4" />
                      <path d="M2 12.5h12" opacity=".35" />
                    </svg>
                    <span>{t('usage.v5.chartTrend')}</span>
                  </button>
                  <button
                    type="button"
                    role="tab"
                    data-chart="bars"
                    aria-selected={chart === 'bars'}
                    onClick={() => setChart('bars')}
                  >
                    <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
                      <rect x="2" y="8" width="2.6" height="5.5" rx=".7" opacity=".6" />
                      <rect x="6.7" y="4" width="2.6" height="9.5" rx=".7" />
                      <rect x="11.4" y="6.2" width="2.6" height="7.3" rx=".7" opacity=".8" />
                    </svg>
                    <span>{t('usage.v5.chartBars')}</span>
                  </button>
                </div>
              </div>

              <UsageChart t={t} series={series} days={days} isCost={isCost} chart={chart} spot={spot} />
            </div>

            <TokenMix t={t} sum={activeSum} />
          </div>

          <UsageBreakdown
            t={t}
            detail={detail}
            loading={activeDetail.state === 'loading'}
            days={days}
            isCost={isCost}
            spot={spot}
            series={series}
            sessions={sessions}
            dim={dim}
            onDim={setDim}
            gran30={gran30}
            onGran30={setGran30}
            worktreeRollup={worktreeRollup}
            onWorktreeRollup={setWorktreeRollup}
          />
        </div>
      )}

      {mode === 'limits' && (
        <UsageLimits
          t={t}
          core={core}
          accounts={visibleAccounts}
          agyLimits={agyLimits}
          rowsLoaded={rows !== null || error}
          filteredByAccount={account !== ''}
          nameOf={name}
          now={now}
          resetsOn={resetsOn}
          resets={resets}
          prefsOpen={prefsOpen}
          onTogglePrefs={setPrefsOpen}
          linkNote={(r) => (r.link ? <LinkNote t={t} link={r.link} onAllow={allow} /> : null)}
          onSpotlightAgy={() => {
            setMode('tokens');
            setSpot('antigravity');
          }}
        />
      )}
    </section>
  );
}
