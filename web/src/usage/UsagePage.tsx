// Settings · Usage: 3-tab Cost | Tokens | Limits, clickable provider spotlight, unified Trend | Bars chart,
// range-synced Breakdown, multi-machine fleet aggregation with bounded offline cache & account-deduped Limits,
// collapsible Codex reset preferences, and honest Antigravity local/CLI card (ADR 0001: zero billing API calls).
import { usePools } from '../features/SkillLibrary';
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { Key } from '../i18n';
import { accountName, type Account, type AgyLimits, type CoreClient } from '../api';
import {
  THIS_MAC,
  isLinked,
  machineOrder,
  multiMachine,
  readFleet,
  setFleet,
  useFleet,
  type Fleet,
  type FleetMachine,
} from '../machines/fleet';
import { remoteCall } from '../machines/wire';
import { usageAsk } from '../settings/accounts/AccountsPage';
import { Icon } from '../icons/Icon';
import { PageSummary } from '../settings/shell/PageActions';
import { Select } from '../settings/shell/Row';
import { MACHINES_CHANGED_EVENT } from '../settings/shell/scope';
import type { Session } from '../types';
import '../settings/accounts/accounts.css';
import { barAccount, QUOTA_KEY, useClaudeQuota } from './ClaudeQuota';
import { useResets, useResetsOn } from './CodexResets';
import { UsageBreakdown } from './UsageBreakdown';
import { UsageChart, fmtTok } from './UsageChart';
import {
  ALL_MACHINES,
  REMOTE_USAGE_TIMEOUT_MS,
  dedupeFleetLimits,
  detailCacheKey,
  effectiveFreshness,
  formatCacheAge,
  incompleteReads,
  mergeDetails,
  pruneUnlinkedMachines,
  readCachedAccounts,
  readCachedDetail,
  withTimeout,
  writeCachedAccounts,
  writeCachedDetail,
  type FleetAccountRow,
  type FleetAgyLimits,
  type FleetLimitsInput,
  type MachineDetailInput,
  type MachineFreshness,
  type MachineScope,
} from './fleetMerge';
import {
  AGENTS,
  type AccountUsage,
  type ActiveAgyQuota,
  type ChartKind,
  type Days,
  type Detail,
  type Dim,
  type Gran30,
  type Mode,
  type ProviderId,
  type SplitTotals,
  AgyQuotaLine,
  ProviderTiles,
  TokenMix,
  buildSeries,
  dollars,
  formatCost,
  pct,
  summarizeAgyQuota,
  tabKeys,
} from './UsageDetail';
import { UsageLimits, type UsageLimitAccountItem } from './UsageLimits';
import { activeDays, localDay } from './usageNumbers';
import './usage-v4.css';
import './usage-cost.css';
import { ErrorDetails, ErrorLine, plainError, rawError } from '../errors';

export { dollars };
const RANGE_KEY = 'nunchiro.usage.range.v1';
type Scope = 'mac' | 'nunchiro';
type T = (key: Key, args?: Record<string, string | number>) => string;
const REFRESH_MS = 60_000;
/** Cost and Tokens are read again this long after the last try; a little less than the timer, so that no turn of it is lost. */
const RENEW_MS = REFRESH_MS - 5_000;
const AGY_SNAPSHOT_STALE_MS = 5 * 60_000;

const LAST_KEY = 'nunchiro.usage.last.v1';
type Kept = { rows?: AccountUsage[]; agyLimits?: AgyLimits | null; details?: [string, { detail: Detail; updated: number }][] };
let kept: Kept | null = null;
const stored = (): Kept | null => {
  try {
    return JSON.parse(localStorage.getItem(LAST_KEY) ?? 'null') as Kept | null;
  } catch {
    return null;
  }
};
const lastKept = (): Kept => (kept ??= stored() ?? {});
if (typeof window !== 'undefined') window.addEventListener('storage', (e) => (e.key === null || e.key === LAST_KEY) && (kept = null));
/** Another window saves here too, so each save starts from what is stored now, not from what this window read before. */
const keep = (patch: Kept | ((now: Kept) => Kept)) => {
  const now = stored() ?? lastKept();
  kept = { ...now, ...(typeof patch === 'function' ? patch(now) : patch) };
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

/** The chosen account: its key, and its own name on each Mac that has it. Two Macs can both have a "claude:own". */
type PickedAccount = { key: string; on: Record<string, string> };
const ALL_ACCOUNTS: PickedAccount = { key: '', on: {} };
/** An account that another page names: one of this Mac. */
const ownAccount = (id: string): PickedAccount => (id ? { key: id, on: { [THIS_MAC]: id } } : ALL_ACCOUNTS);
const accountOf = (a: UsageLimitAccountItem): PickedAccount => ({ key: a.key, on: a.on ?? { [a.machineId ?? THIS_MAC]: `${a.agent}:${a.r.id}` } });
/** The same account on at least one Mac: its key differs between the views of one Mac and of all. */
const isPicked = (a: UsageLimitAccountItem, picked: PickedAccount) => Object.entries(accountOf(a).on).some(([mac, id]) => picked.on[mac] === id);

type RemoteAccountState = {
  rows: FleetAccountRow[];
  agyLimits: FleetAgyLimits | null;
  freshness: MachineFreshness;
  cachedAt: number | null;
  fetchedAt: number | null;
};

type RemoteDetailState = {
  querySig: string;
  detail: Detail | null;
  freshness: MachineFreshness;
  cachedAt: number | null;
  fetchedAt: number | null;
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
  if (k === QUOTA_KEY || k.startsWith('[data-limit=') || at.startsWith('[data-limit=')) {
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
  const [localAccountsAt, setLocalAccountsAt] = useState<number | null>(null);
  const [read, setRead] = useState(false);
  const [labels, setLabels] = useState<Account[]>([]);
  const [error, setError] = useState(false);
  const busy = useRef(false);
  const again = useRef<'changed' | 'refresh' | null>(null);

  const rootRef = useRef<HTMLElement>(null);
  const initialFocus = focus && focus !== jumped.last ? focusIntent(focus) : { limits: false, prefs: false };
  const [mode, setMode] = useState<Mode>('limits');
  const [chart, setChart] = useState<ChartKind>('trend');
  const [spot, setSpot] = useState<ProviderId | null>(null);
  const [dim, setDim] = useState<Dim>('period');
  const [gran30, setGran30] = useState<Gran30>('week');
  const [worktreeRollup, setWorktreeRollup] = useState(true);
  const [prefsOpen, setPrefsOpen] = useState(() => initialFocus.prefs);

  // Fleet state: read shared snapshot (populated on connect) with a local fallback fetch + live update listener.
  const sharedFleet = useFleet();
  const [ownFleet, setOwnFleet] = useState<Fleet | null>(null);
  const thisMacLabel = t('usage.v5.fleet.thisMac');
  const refreshFleet = useCallback(() => {
    void readFleet(core, thisMacLabel).then(
      (f) => {
        setOwnFleet(f);
        setFleet(f);
      },
      () => {},
    );
  }, [core, thisMacLabel]);

  useEffect(() => {
    if (!sharedFleet.loaded) refreshFleet();
    window.addEventListener(MACHINES_CHANGED_EVENT, refreshFleet);
    return () => window.removeEventListener(MACHINES_CHANGED_EVENT, refreshFleet);
  }, [sharedFleet.loaded, refreshFleet]);

  const activeFleet = sharedFleet.loaded ? sharedFleet : ownFleet;
  const fleetMachines: FleetMachine[] = useMemo(() => {
    if (!activeFleet || !multiMachine(activeFleet.machines)) return [];
    return machineOrder(activeFleet.machines).map((m) => (m.local ? { ...m, name: thisMacLabel } : m));
  }, [activeFleet, thisMacLabel]);
  const isMultiMachine = fleetMachines.length >= 2;
  const remotePeers = useMemo(() => fleetMachines.filter((m) => !m.local && m.alias), [fleetMachines]);
  const remotePeersKey = useMemo(() => remotePeers.map((m) => `${m.id}:${m.online ? 1 : 0}`).join(','), [remotePeers]);
  const remotePeersRef = useRef(remotePeers);
  remotePeersRef.current = remotePeers;
  const renewDetails = useRef(() => {});
  const loadRemoteAccountsRef = useRef<(peers: FleetMachine[], forceRefresh?: boolean) => Promise<void>>(async () => {});

  const [pickedMachine, setPickedMachine] = useState<MachineScope | null>(null);
  const machineScope: MachineScope = useMemo(() => {
    if (!isMultiMachine) return THIS_MAC;
    if (pickedMachine === null) return ALL_MACHINES;
    if (pickedMachine === ALL_MACHINES || pickedMachine === THIS_MAC) return pickedMachine;
    return fleetMachines.some((m) => m.id === pickedMachine) ? pickedMachine : ALL_MACHINES;
  }, [isMultiMachine, pickedMachine, fleetMachines]);

  // Switch to Limits tab (and expand reset preferences + clear account filter when jumping to a reset field) once per unique focus trigger.
  useEffect(() => {
    if (!focus || focus === jumped.last) return;
    jumped.last = focus;
    const intent = focusIntent(focus);
    if (intent.limits) setMode('limits');
    if (intent.prefs) {
      setPrefsOpen(true);
      setAccount(ALL_ACCOUNTS);
    }
  }, [focus]);

  // The button that puts all providers back goes away with the press, so the focus returns to the provider's tile.
  const clearSpot = (from: ProviderId) => {
    setSpot(null);
    rootRef.current?.querySelector<HTMLElement>(`[data-spot="${from}"]`)?.focus();
  };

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
      clearSpot(spot);
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [spot]);

  // `tick`: the timer, a focus or the page opening; dropped while a read is out, so slow reads never queue more behind
  // them (OD28-01h Fix2). `changed`: something the reply shows changed (a finished Claude read, an allowed folder); one
  // read after the read in flight, from what the core keeps only (`cached`: it starts no `agy`). `refresh`: Refresh.
  const load = useCallback(async (why: 'tick' | 'changed' | 'refresh' = 'tick', cached = false) => {
    if (busy.current) {
      // A pending Refresh takes precedence over a notification's cached reread.
      if (why === 'refresh' || (why === 'changed' && !again.current)) again.current = why;
      return;
    }
    busy.current = true;
    try {
      const reply = await core.accountUsage(false, why === 'refresh', cached);
      const fresh = reply.rows as AccountUsage[];
      const freshAgy = reply.agy_limits ?? null;
      setRows(fresh);
      setAgyLimits(freshAgy);
      setLocalAccountsAt(Date.now());
      setNow(Date.now()); // the ages of the new numbers count from here
      keep({ rows: fresh, agyLimits: freshAgy });
      setRead(true);
      setError(false);
    } catch {
      setError(true);
    } finally {
      busy.current = false;
      if (again.current) {
        const pending = again.current;
        again.current = null;
        void load(pending, pending === 'changed');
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
    const tick = () => {
      if (document.visibilityState !== 'visible') return;
      setNow(Date.now());
      void load();
      if (remotePeersRef.current.length > 0) {
        void loadRemoteAccountsRef.current(remotePeersRef.current, false);
      }
      renewDetails.current();
    };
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
  const [account, setAccount] = useState<PickedAccount>(() => (initialFocus.prefs ? ALL_ACCOUNTS : ownAccount(usageAsk.account)));
  useEffect(() => {
    if (!usageAsk.account) return;
    setAccount(ownAccount(usageAsk.account));
    usageAsk.account = '';
  }, []);

  const [sessions, setSessions] = useState<Session[]>([]);
  const sessionsRef = useRef(sessions);
  sessionsRef.current = sessions;
  const [now, setNow] = useState(() => Date.now());
  const [resetsOn] = useResetsOn(core);
  const resets = useResets(core);
  const quota = useClaudeQuota(core);
  const pools = usePools(core);

  const localSessionIds = useMemo(
    () => [...new Set(sessions.filter((s) => !s.machine).flatMap((s) => (s.agent_session_id ? [s.agent_session_id, s.id] : [s.id])))],
    [sessions],
  );

  const query = JSON.stringify({
    days: Number(days),
    account: account.on[THIS_MAC],
    sessions: scope === 'nunchiro' ? localSessionIds : undefined,
  });
  const querySig = `${days}|${scope}|${account.key}`;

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
  const detailBusy = useRef<string | null>(null);
  /** The last try to read Cost and Tokens, also one that failed. */
  const tried = useRef({ q: '', at: 0 });

  const loadDetail = useCallback(
    async (q: string) => {
      activeQuery.current = q;
      const seq = ++reqSeq.current;
      detailBusy.current = q;
      tried.current = { q, at: Date.now() };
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
        keep((now) => ({ details: [[q, { detail: reply.detail, updated: at }] as [string, { detail: Detail; updated: number }], ...(now.details ?? []).filter(([k]) => k !== q)].slice(0, 4) }));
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
      } finally {
        if (reqSeq.current === seq) detailBusy.current = null;
      }
    },
    [core],
  );

  // Remote multi-machine parallel queries + offline cache hydration.
  const [remoteAccounts, setRemoteAccounts] = useState<Record<string, RemoteAccountState>>({});
  const [remoteDetails, setRemoteDetails] = useState<Record<string, RemoteDetailState>>({});
  const remoteAcctSeq = useRef(0);
  const remoteDetailSeq = useRef(0);
  // An answer that comes after the page closed keeps nothing: its Mac may be unlinked by then.
  useEffect(() => () => void (remoteAcctSeq.current++, remoteDetailSeq.current++), []);

  // Evict cached snapshots for any unlinked aliases whenever the linked fleet changes.
  useEffect(() => {
    if (!activeFleet?.loaded) return;
    const allowedIds = new Set(activeFleet.machines.filter((m) => !m.local).map((m) => m.id));
    pruneUnlinkedMachines(allowedIds);
    setRemoteAccounts((cur) => {
      const keys = Object.keys(cur);
      if (keys.every((k) => allowedIds.has(k))) return cur;
      const next: Record<string, RemoteAccountState> = {};
      for (const k of keys) if (allowedIds.has(k)) next[k] = cur[k]!;
      return next;
    });
    setRemoteDetails((cur) => {
      const keys = Object.keys(cur);
      if (keys.every((k) => allowedIds.has(k))) return cur;
      const next: Record<string, RemoteDetailState> = {};
      for (const k of keys) if (allowedIds.has(k)) next[k] = cur[k]!;
      return next;
    });
  }, [activeFleet]);

  const loadRemoteAccounts = useCallback(
    async (peers: FleetMachine[], forceRefresh = false) => {
      if (peers.length === 0) return;
      const seq = ++remoteAcctSeq.current;
      // Immediately seed from offline cache so offline peers and switches never flash $0 or empty limits.
      setRemoteAccounts((cur) => {
        const next = { ...cur };
        for (const m of peers) {
          if (!next[m.id]) {
            const cached = readCachedAccounts(m.id);
            if (cached) {
              next[m.id] = { rows: cached.rows, agyLimits: cached.agyLimits, freshness: 'cached', cachedAt: cached.cachedAt, fetchedAt: null };
            } else if (!m.online) {
              next[m.id] = { rows: [], agyLimits: null, freshness: 'offline', cachedAt: null, fetchedAt: null };
            } else {
              next[m.id] = { rows: [], agyLimits: null, freshness: 'loading', cachedAt: null, fetchedAt: null };
            }
          }
        }
        return next;
      });

      await Promise.allSettled(
        peers.map(async (m) => {
          const alias = m.alias!;
          if (!m.online) {
            const cached = readCachedAccounts(m.id);
            if (remoteAcctSeq.current !== seq || !isLinked(m.id)) return;
            setRemoteAccounts((cur) => ({
              ...cur,
              [m.id]: cached
                ? { rows: cached.rows, agyLimits: cached.agyLimits, freshness: 'cached', cachedAt: cached.cachedAt, fetchedAt: null }
                : { rows: [], agyLimits: null, freshness: 'offline', cachedAt: null, fetchedAt: null },
            }));
            return;
          }
          try {
            const reply = (await withTimeout(
              remoteCall(core, alias, 'account_usage', { limits: false, ...(forceRefresh ? { refresh: true } : {}) }),
              REMOTE_USAGE_TIMEOUT_MS,
            )) as { rows?: FleetAccountRow[]; agy_limits?: FleetAgyLimits | null };
            if (remoteAcctSeq.current !== seq || !isLinked(m.id)) return;
            const at = Date.now();
            const peerRows = Array.isArray(reply.rows) ? reply.rows : [];
            const peerAgy = reply.agy_limits ?? null;
            writeCachedAccounts(m.id, peerRows, peerAgy, at);
            setNow(at);
            setRemoteAccounts((cur) => ({
              ...cur,
              [m.id]: { rows: peerRows, agyLimits: peerAgy, freshness: 'live', cachedAt: at, fetchedAt: at },
            }));
          } catch {
            if (remoteAcctSeq.current !== seq || !isLinked(m.id)) return;
            const cached = readCachedAccounts(m.id);
            setRemoteAccounts((cur) => ({
              ...cur,
              [m.id]: cached
                ? { rows: cached.rows, agyLimits: cached.agyLimits, freshness: 'cached', cachedAt: cached.cachedAt, fetchedAt: null }
                : { rows: [], agyLimits: null, freshness: 'error', cachedAt: null, fetchedAt: null },
            }));
          }
        }),
      );
    },
    [core],
  );
  loadRemoteAccountsRef.current = loadRemoteAccounts;

  const loadRemoteDetails = useCallback(
    async (all: FleetMachine[], daysVal: Days, scopeVal: Scope, picked: PickedAccount, allSessions: Session[]) => {
      const peers = all.filter((m) => !picked.key || picked.on[m.id]);
      if (peers.length === 0) return;
      const sig = `${daysVal}|${scopeVal}|${picked.key}`;
      const seq = ++remoteDetailSeq.current;
      // Seed immediately from bounded localStorage cache for this (machineId, days, source, account).
      setRemoteDetails((cur) => {
        const next = { ...cur };
        for (const m of peers) {
          if (next[m.id]?.querySig === sig) continue;
          const cached = readCachedDetail(detailCacheKey(m.id, daysVal, scopeVal, picked.on[m.id]));
          if (cached) {
            next[m.id] = { querySig: sig, detail: cached.detail, freshness: 'cached', cachedAt: cached.cachedAt, fetchedAt: null };
          } else if (!m.online) {
            next[m.id] = { querySig: sig, detail: null, freshness: 'offline', cachedAt: null, fetchedAt: null };
          } else {
            next[m.id] = { querySig: sig, detail: null, freshness: 'loading', cachedAt: null, fetchedAt: null };
          }
        }
        return next;
      });

      await Promise.allSettled(
        peers.map(async (m) => {
          const alias = m.alias!;
          const accountVal = picked.on[m.id];
          const cKey = detailCacheKey(m.id, daysVal, scopeVal, accountVal);
          if (!m.online) {
            const cached = readCachedDetail(cKey);
            if (remoteDetailSeq.current !== seq || !isLinked(m.id)) return;
            setRemoteDetails((cur) => ({
              ...cur,
              [m.id]: cached
                ? { querySig: sig, detail: cached.detail, freshness: 'cached', cachedAt: cached.cachedAt, fetchedAt: null }
                : { querySig: sig, detail: null, freshness: 'offline', cachedAt: null, fetchedAt: null },
            }));
            return;
          }
          const body: Record<string, unknown> = { days: Number(daysVal) };
          if (accountVal) body.account = accountVal;
          if (scopeVal === 'nunchiro') {
            body.sessions = [
              ...new Set(
                allSessions
                  .filter((s) => s.machine === alias)
                  .flatMap((s) => (s.agent_session_id ? [s.agent_session_id, s.id] : [s.id])),
              ),
            ];
          }
          try {
            const reply = (await withTimeout(
              remoteCall(core, alias, 'usage_detail', body),
              REMOTE_USAGE_TIMEOUT_MS,
            )) as { detail: Detail };
            if (remoteDetailSeq.current !== seq || !isLinked(m.id)) return;
            const at = Date.now();
            writeCachedDetail(cKey, reply.detail, at);
            setRemoteDetails((cur) => ({
              ...cur,
              [m.id]: { querySig: sig, detail: reply.detail, freshness: 'live', cachedAt: at, fetchedAt: at },
            }));
          } catch {
            if (remoteDetailSeq.current !== seq || !isLinked(m.id)) return;
            const cached = readCachedDetail(cKey);
            setRemoteDetails((cur) => ({
              ...cur,
              [m.id]: cached
                ? { querySig: sig, detail: cached.detail, freshness: 'cached', cachedAt: cached.cachedAt, fetchedAt: null }
                : { querySig: sig, detail: null, freshness: 'error', cachedAt: null, fetchedAt: null },
            }));
          }
        }),
      );
    },
    [core],
  );

  const allow = async (target: string) => {
    setAllowError('');
    try {
      await core.request({ op: 'quit_settings', patch: { usage_allow_link: target } });
      void load('changed');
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

  useEffect(() => {
    if (!remotePeersKey) return;
    void loadRemoteAccounts(remotePeersRef.current, false);
  }, [remotePeersKey, loadRemoteAccounts]);

  const remoteNunchiroKey = useMemo(() => {
    if (scope !== 'nunchiro') return '';
    return sessions
      .filter((s) => Boolean(s.machine))
      .map((s) => `${s.machine}:${s.id}:${s.agent_session_id ?? ''}`)
      .sort()
      .join(',');
  }, [scope, sessions]);

  useEffect(() => {
    if (!first || !remotePeersKey) return;
    void loadRemoteDetails(remotePeersRef.current, days, scope, account, sessionsRef.current);
  }, [first, remotePeersKey, days, scope, account, remoteNunchiroKey, loadRemoteDetails]);

  const activeLocalDetail: DetailRecord = detailState.queryKey === query ? detailState : initialRecord(query);
  const localDetail = activeLocalDetail.data;
  const detailError = activeLocalDetail.error;
  const updated = activeLocalDetail.updatedAt;

  const loadSessions = useCallback(
    () =>
      core.request({ op: 'snapshot' }).then(
        (r) => setSessions((r as { sessions: Session[] }).sessions),
        () => {},
      ),
    [core],
  );
  useEffect(() => void loadSessions(), [loadSessions]);

  // An open page renews Cost and Tokens too, but only while it shows them, and never while a read is out.
  renewDetails.current = () => {
    if (mode === 'limits' || !first || detailBusy.current === query) return;
    if (tried.current.q === query && Date.now() - tried.current.at < RENEW_MS) return;
    if (scope === 'nunchiro') void loadSessions();
    void loadDetail(query);
    if (remotePeers.length > 0) void loadRemoteDetails(remotePeers, days, scope, account, sessions);
  };
  useEffect(() => renewDetails.current(), [mode]);

  const refresh = () => {
    setNow(Date.now());
    refreshFleet();
    void load('refresh');
    void loadSessions();
    void loadDetail(query);
    if (remotePeers.length > 0) {
      void loadRemoteAccounts(remotePeers, true);
      void loadRemoteDetails(remotePeers, days, scope, account, sessions);
    }
    if (resetsOn) void resets.refresh((rows ?? []).filter((r) => r.agent === 'codex').map((r) => r.id));
    const claude = barAccount(labels);
    if (quota.on && claude) void quota.refresh(claude.id); // OD28-01h: one Anthropic read, the bar's Claude account
  };
  // OD28-01h: a Claude read from Anthropic finished (here or in the status bar): the kept numbers again.
  useEffect(() => void (quota.done && load('changed')), [quota.done, load]);

  // Resolve per-peer detail & account entries (combining in-memory live state with bounded in-memory-synced cache fallback).
  const peerDetailOf = useCallback(
    (m: FleetMachine): RemoteDetailState => {
      const state = remoteDetails[m.id];
      if (state && state.querySig === querySig) {
        const eff = effectiveFreshness(state.freshness, state.fetchedAt, now);
        return eff === state.freshness ? state : { ...state, freshness: eff };
      }
      const cached = readCachedDetail(detailCacheKey(m.id, days, scope, account.on[m.id]));
      if (cached) return { querySig, detail: cached.detail, freshness: 'cached', cachedAt: cached.cachedAt, fetchedAt: null };
      return { querySig, detail: null, freshness: m.online ? 'loading' : 'offline', cachedAt: null, fetchedAt: null };
    },
    [remoteDetails, querySig, days, scope, account, now],
  );

  const peerAccountOf = useCallback(
    (m: FleetMachine): RemoteAccountState => {
      const state = remoteAccounts[m.id];
      if (state) {
        const eff = effectiveFreshness(state.freshness, state.fetchedAt, now);
        return eff === state.freshness ? state : { ...state, freshness: eff };
      }
      const cached = readCachedAccounts(m.id);
      if (cached) return { rows: cached.rows, agyLimits: cached.agyLimits, freshness: 'cached', cachedAt: cached.cachedAt, fetchedAt: null };
      return { rows: [], agyLimits: null, freshness: m.online ? 'loading' : 'offline', cachedAt: null, fetchedAt: null };
    },
    [remoteAccounts, now],
  );

  // Active detail snapshot according to selected machine scope (computed synchronously -> zero $0 flash on switch).
  const selectedPeer = useMemo(
    () => (machineScope !== ALL_MACHINES && machineScope !== THIS_MAC ? remotePeers.find((m) => m.id === machineScope) ?? null : null),
    [machineScope, remotePeers],
  );

  // A Mac is outside the chosen account only when a read of now shows that: one that was not read, or not fully, can have the
  // account too.
  const { open, cut } = useMemo(() => {
    const open = new Set<string>();
    const cut = new Set<string>();
    if (!account.key) return { open, cut };
    const reads = [
      { id: THIS_MAC, read: rows !== null && !error, rows: (rows ?? []) as FleetAccountRow[] },
      ...remotePeers.map((m) => ({ id: m.id, read: peerAccountOf(m).freshness === 'live', rows: peerAccountOf(m).rows })),
    ].map((m) => ({ ...m, rows: m.rows.map((row) => ({ machineId: m.id, row })) }));
    const chosen = reads.flatMap((m) => m.rows.filter(({ row }) => `${row.agent}:${row.id}` === account.on[m.id]));
    for (const m of reads.filter((m) => !account.on[m.id])) {
      const names = m.rows.flatMap((r) => incompleteReads(r, chosen));
      if (!m.read || names.length > 0) open.add(m.id);
      names.forEach((id) => cut.add(id));
    }
    return { open, cut };
  }, [account, peerAccountOf, rows, error, remotePeers]);

  // The answers of the chosen Macs, and how many Macs are chosen: one without an answer still counts there.
  const { answers, macs, detail, keptOn } = useMemo((): { answers: Detail[]; macs: number; detail: Detail | null; keptOn: (string | null)[] } => {
    const all = isMultiMachine && machineScope === ALL_MACHINES;
    const has = (id: string) => !account.key || Boolean(account.on[id]);
    const own = (all || !isMultiMachine || machineScope === THIS_MAC) && has(THIS_MAC);
    const peers = (all ? remotePeers : selectedPeer ? [selectedPeer] : []).filter((m) => has(m.id));
    const inputs: MachineDetailInput[] = [];
    if (own && localDetail) inputs.push({ machineId: THIS_MAC, machineName: thisMacLabel, local: true, detail: localDetail });
    for (const peer of peers) {
      const entry = peerDetailOf(peer);
      if (entry.detail) inputs.push({ machineId: peer.id, machineName: peer.name, local: false, detail: entry.detail });
    }
    return {
      answers: inputs.map((i) => i.detail),
      macs: peers.length + (own ? 1 : 0) + (all ? open.size : 0),
      detail: all ? mergeDetails(inputs) : inputs[0]?.detail ?? null,
      keptOn: inputs.map((i) => (i.local ? null : i.machineName)),
    };
  }, [isMultiMachine, machineScope, localDetail, thisMacLabel, remotePeers, peerDetailOf, selectedPeer, account, open]);

  const ownName = useCallback(
    (agent: string) => accountName(t, labels.find((a) => a.agent === agent && a.default) ?? { default: true, label: 'Default' }),
    [t, labels],
  );
  const name = useCallback(
    (r: AccountUsage) =>
      r.id === 'own' ? ownName(r.agent) : labels.find((a) => a.agent === r.agent && a.id === r.id)?.label ?? r.id.slice(0, 8),
    [ownName, labels],
  );

  const localAccountItems: UsageLimitAccountItem[] = useMemo(
    () =>
      AGENTS.flatMap(([agent, title]) =>
        (rows ?? []).filter((r) => r.agent === agent).map((r) => ({ r, agent, title, key: `${agent}:${r.id}`, local: true })),
      ),
    [rows],
  );

  // Account-deduped limits across selected machine scope.
  const fleetLimits = useMemo(() => {
    if (!isMultiMachine || machineScope === THIS_MAC) {
      return {
        accounts: localAccountItems,
        agyCards: undefined,
        showSource: false,
      };
    }
    const inputs: FleetLimitsInput[] = [];
    if (machineScope === ALL_MACHINES) {
      if (rows !== null || agyLimits) {
        inputs.push({
          machineId: THIS_MAC,
          machineName: thisMacLabel,
          local: true,
          freshness: 'live',
          cachedAt: localAccountsAt ?? now,
          rows: (rows ?? []) as FleetAccountRow[],
          agyLimits: agyLimits as FleetAgyLimits | null,
          labels,
        });
      }
      for (const peer of remotePeers) {
        const entry = peerAccountOf(peer);
        if ((entry.freshness === 'offline' || entry.freshness === 'loading' || entry.freshness === 'error') && entry.rows.length === 0 && !entry.agyLimits) continue;
        inputs.push({
          machineId: peer.id,
          machineName: peer.name,
          local: false,
          freshness: entry.freshness,
          cachedAt: entry.cachedAt,
          fetchedAt: entry.fetchedAt,
          rows: entry.rows,
          agyLimits: entry.agyLimits,
        });
      }
    } else if (selectedPeer) {
      const entry = peerAccountOf(selectedPeer);
      if (entry.rows.length > 0 || entry.agyLimits) {
        inputs.push({
          machineId: selectedPeer.id,
          machineName: selectedPeer.name,
          local: false,
          freshness: entry.freshness,
          cachedAt: entry.cachedAt,
          fetchedAt: entry.fetchedAt,
          rows: entry.rows,
          agyLimits: entry.agyLimits,
        });
      }
    }
    const deduped = dedupeFleetLimits(inputs, now);
    const accounts: UsageLimitAccountItem[] = deduped.accounts.map((item) => {
      const title = item.agent === 'claude' ? 'Claude' : 'Codex';
      const displayLabel =
        item.local && item.row.id === 'own' && item.displayLabel === 'Default'
          ? ownName(item.agent)
          : item.displayLabel === 'Default'
            ? t('usage.own')
            : item.displayLabel;
      return {
        r: item.row,
        agent: item.agent,
        title,
        key: item.key,
        displayLabel,
        machineId: item.machineId,
        machineName: item.machineName,
        machines: item.machines,
        on: item.on,
        local: item.local,
        freshness: item.freshness,
        cachedAt: item.cachedAt,
        partialAt: item.partialAt,
      };
    });
    const showSource = machineScope === ALL_MACHINES;
    return { accounts, agyCards: deduped.agy, showSource };
  }, [
    isMultiMachine,
    machineScope,
    localAccountItems,
    rows,
    agyLimits,
    thisMacLabel,
    localAccountsAt,
    now,
    labels,
    remotePeers,
    peerAccountOf,
    selectedPeer,
    ownName,
    t,
  ]);

  const accounts = fleetLimits.accounts;
  const activeAgyQuota: ActiveAgyQuota | null = useMemo(() => {
    const snapshotUpdatedMs = (limits: AgyLimits) => (limits.updated_at > 0 ? limits.updated_at * 1000 : null);
    if (!isMultiMachine || machineScope === THIS_MAC) {
      if (!agyLimits || summarizeAgyQuota(agyLimits, now).length === 0) return null;
      const updatedMs = snapshotUpdatedMs(agyLimits);
      const stale = updatedMs !== null && now - updatedMs > AGY_SNAPSHOT_STALE_MS;
      return {
        limits: agyLimits,
        machineId: THIS_MAC,
        machineName: thisMacLabel,
        showMachine: false,
        stale,
        staleAt: stale ? updatedMs : null,
      };
    }
    const cards = (fleetLimits.agyCards ?? []).filter((c) => summarizeAgyQuota(c.limits, now).length > 0);
    if (cards.length === 0) return null;
    if (selectedPeer) {
      const peerCard = cards.find((c) => c.machineId === selectedPeer.id);
      if (!peerCard) return null;
      const updatedMs = snapshotUpdatedMs(peerCard.limits);
      const staleByFreshness = peerCard.freshness !== 'live';
      const staleByTime = updatedMs !== null && now - updatedMs > AGY_SNAPSHOT_STALE_MS;
      const stale = staleByFreshness || staleByTime;
      return {
        limits: peerCard.limits,
        machineId: peerCard.machineId,
        machineName: peerCard.machineName,
        showMachine: false,
        stale,
        staleAt: stale ? (staleByFreshness ? (peerCard.cachedAt ?? updatedMs) : updatedMs) : null,
      };
    }
    // All machines scope: prefer the merged group that includes the local (home) machine; otherwise pick the freshest peer card and attribute it.
    const localCard = cards.find((c) => c.hasLocal || c.machineIds.includes(THIS_MAC) || c.local);
    const chosen =
      localCard ??
      [...cards].sort((a, b) => {
        const aLive = a.freshness === 'live' ? 1 : 0;
        const bLive = b.freshness === 'live' ? 1 : 0;
        if (aLive !== bLive) return bLive - aLive;
        const aTs = a.observedAt ?? a.cachedAt ?? 0;
        const bTs = b.observedAt ?? b.cachedAt ?? 0;
        return bTs - aTs;
      })[0]!;
    const updatedMs = snapshotUpdatedMs(chosen.limits);
    const staleByFreshness = chosen.freshness !== 'live';
    const staleByTime = updatedMs !== null && now - updatedMs > AGY_SNAPSHOT_STALE_MS;
    const stale = staleByFreshness || staleByTime;
    return {
      limits: chosen.limits,
      machineId: chosen.machineId,
      machineName: chosen.machineName,
      showMachine: !(chosen.hasLocal || chosen.local) && chosen.machines.length <= 1,
      stale,
      staleAt: stale ? (staleByFreshness ? (chosen.cachedAt ?? updatedMs) : updatedMs) : null,
    };
  }, [isMultiMachine, machineScope, agyLimits, thisMacLabel, now, fleetLimits.agyCards, selectedPeer]);
  const peerAccountsLoading = useMemo(() => {
    if (!isMultiMachine || machineScope === THIS_MAC) return false;
    if (selectedPeer) return peerAccountOf(selectedPeer).freshness === 'loading';
    return remotePeers.some((p) => peerAccountOf(p).freshness === 'loading');
  }, [isMultiMachine, machineScope, selectedPeer, remotePeers, peerAccountOf]);

  useEffect(() => {
    if (peerAccountsLoading) return;
    if (!rows || !account.key) return;
    // The choice follows the account: another Mac that has it too can answer later than this one.
    const item = accounts.find((a) => isPicked(a, account));
    const next = item ? accountOf(item) : ALL_ACCOUNTS;
    if (JSON.stringify(next) !== JSON.stringify(account)) setAccount(next);
  }, [rows, account, accounts, peerAccountsLoading]);

  const visibleAccounts = accounts.filter((a) => !account.key || isPicked(a, account));
  const accountLabel = (a: UsageLimitAccountItem) => `${a.title} · ${a.displayLabel ?? name(a.r)}`;
  const fullName = (a: UsageLimitAccountItem) => {
    // Only a name that two accounts share needs its Mac.
    const shared = accounts.some((b) => b.key !== a.key && accountLabel(b) === accountLabel(a));
    return shared && a.machineName ? `${accountLabel(a)} · ${a.local ? thisMacLabel : a.machineName}` : accountLabel(a);
  };
  const accountOptions = accounts.map((a) => ({ key: a.key, text: fullName(a) }));

  // Calm honest freshness cues for cached, offline, loading, or failed peers in active scope.
  const freshnessCues = useMemo(() => {
    if (!isMultiMachine || machineScope === THIS_MAC) return [];
    const cues: { machineId: string; kind: 'cached' | 'offline' | 'loading' | 'error' | 'partial'; text: string }[] = [];
    if (machineScope === ALL_MACHINES) {
      if (cut.has(THIS_MAC)) cues.push({ machineId: THIS_MAC, kind: 'partial', text: `${thisMacLabel}: ${t('usage.v4.partial')}` });
      // Only the Macs whose numbers are asked for, and the ones that may have them: another one says nothing about the account in view.
      for (const peer of remotePeers.filter((m) => !account.key || account.on[m.id] || open.has(m.id))) {
        const entry = mode === 'limits' || open.has(peer.id) ? peerAccountOf(peer) : peerDetailOf(peer);
        if (entry.freshness === 'cached' && entry.cachedAt != null) {
          cues.push({
            machineId: peer.id,
            kind: 'cached',
            text: t('usage.v5.fleet.cachedMachine', { machine: peer.name, age: formatCacheAge(entry.cachedAt, now, t) }),
          });
        } else if (entry.freshness === 'offline') {
          cues.push({
            machineId: peer.id,
            kind: 'offline',
            text: t('usage.v5.fleet.offlineMachineNoCache', { machine: peer.name }),
          });
        } else if (entry.freshness === 'loading') {
          cues.push({
            machineId: peer.id,
            kind: 'loading',
            text: t('usage.v5.fleet.loadingMachine', { machine: peer.name }),
          });
        } else if (entry.freshness === 'error') {
          cues.push({
            machineId: peer.id,
            kind: 'error',
            text: t('usage.v5.fleet.errorMachine', { machine: peer.name }),
          });
        } else if (cut.has(peer.id)) {
          cues.push({ machineId: peer.id, kind: 'partial', text: `${peer.name}: ${t('usage.v4.partial')}` });
        }
      }
      return cues;
    }
    if (selectedPeer) {
      const entry = mode === 'limits' ? peerAccountOf(selectedPeer) : peerDetailOf(selectedPeer);
      if (entry.freshness === 'cached' && entry.cachedAt != null) {
        cues.push({
          machineId: selectedPeer.id,
          kind: 'cached',
          text: t('usage.v5.fleet.cachedBadge', { age: formatCacheAge(entry.cachedAt, now, t) }),
        });
      } else if (entry.freshness === 'offline') {
        cues.push({
          machineId: selectedPeer.id,
          kind: 'offline',
          text: t('usage.v5.fleet.offlineNoCache'),
        });
      } else if (entry.freshness === 'loading') {
        cues.push({
          machineId: selectedPeer.id,
          kind: 'loading',
          text: t('usage.v5.fleet.loadingPeer'),
        });
      } else if (entry.freshness === 'error') {
        cues.push({
          machineId: selectedPeer.id,
          kind: 'error',
          text: t('usage.v5.fleet.errorPeer'),
        });
      }
    }
    return cues;
  }, [isMultiMachine, machineScope, remotePeers, selectedPeer, mode, account, open, cut, thisMacLabel, peerAccountOf, peerDetailOf, now, t]);

  const selectedPeerFreshness: MachineFreshness | null = selectedPeer
    ? mode === 'limits'
      ? peerAccountOf(selectedPeer).freshness
      : peerDetailOf(selectedPeer).freshness
    : null;

  const ranges: { id: Days; short: string; full: string }[] = [
    { id: '1', short: t('usage.v5.range1d'), full: t('usage.col.day') },
    { id: '7', short: t('usage.v5.range7d'), full: t('usage.col.week') },
    { id: '30', short: t('usage.v5.range30d'), full: t('usage.v4.d30') },
    { id: '90', short: t('usage.v5.range90d'), full: t('usage.v4.d90') },
  ];
  const rangeName = ranges.find((r) => r.id === days)!.full;

  const activeMachineName =
    machineScope === ALL_MACHINES
      ? t('usage.v5.fleet.allMachines')
      : machineScope === THIS_MAC
        ? thisMacLabel
        : selectedPeer?.name ?? thisMacLabel;

  const isCost = mode === 'cost';
  const showMetrics = mode === 'cost' || mode === 'tokens';
  const series = buildSeries(detail, days, isCost, t);

  const provGroup = (id: ProviderId) => detail?.agents.find((g) => g.key === id);
  const cGroup = provGroup('claude');
  const xGroup = provGroup('codex');
  const aGroup = provGroup('antigravity');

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
  const cacheLine =
    activeSum.tokens > 0
      ? isCost
        ? savedMicro > 0
          ? t('usage.v5.cacheSaved', { amount: dollars(savedMicro), pct: cacheHitPct })
          : t('usage.v5.cachePctOnly', { pct: cacheHitPct })
        : t('usage.v5.cacheHit', { tokens: fmtTok(activeSum.parts[3]), pct: cacheHitPct })
      : '';

  const active = activeDays(answers, macs, days, spot, localDay(now));
  const activeDaysText =
    days === '1'
      ? t('usage.v5.activeToday')
      : active
        ? `${active.atLeast ? `${t('usage.atLeast')} ` : ''}${t('usage.v5.activeDays', { n: active.n, days: Number(days) })}`
        : '';
  // Without a known number of days, their part of the line goes.
  const joined = (line: string) => line.split(' · ').filter(Boolean).join(' · ');

  const heroSub = !detail
    ? selectedPeerFreshness === 'offline'
      ? t('usage.v5.fleet.offlineNoCache')
      : selectedPeerFreshness === 'error'
        ? t('usage.v5.fleet.errorPeer')
        : selectedPeerFreshness === 'loading'
          ? t('usage.v5.fleet.loadingPeer')
          : activeLocalDetail.state === 'loading'
            ? t('usage.v4.loading')
            : ''
    : activeSum.tokens === 0
      ? t('usage.v4.noRange')
      : isCost
        ? joined(t(activeSessions === 1 ? 'usage.cost.heroCostOne' : 'usage.v5.heroSubCost', { tokens: fmtTok(activeSum.tokens), days: activeDaysText, sessions: activeSessions }))
        : joined(t(activeSessions === 1 ? 'usage.cost.heroTokensOne' : 'usage.cost.heroTokens', { cost: costFmt.text, days: activeDaysText, sessions: activeSessions }));

  const toggleSpot = (p: ProviderId) => setSpot((cur) => (cur === p ? null : p));

  const chartTitle = t(`usage.cost.${isCost ? 'cost' : 'tokens'}Per${days === '1' ? 'Hour' : days === '90' ? 'Week' : 'Day'}`);
  const empty = detail !== null && detail.total.tokens === 0;
  const listNames = (names: string[]) => new Intl.ListFormat(document.documentElement.lang || undefined).format(names);
  const cutShort = visibleAccounts.filter((a) => a.r.partial).map(fullName);
  // The records of a linked Mac are kept there.
  const kept = keptOn.some((m) => m !== null)
    ? t('usage.cost.footFleet', { machines: listNames(keptOn.map((m) => m ?? t('usage.cost.hereMac'))) })
    : t('usage.v5.localOnly');

  // Weeks with other limits are never added to these, so the page names the Mac that is missing in them.
  const weeksNote = detail?.weeks_without ? t(days === '90' ? 'usage.cost.weeksWithout' : 'usage.cost.partsWithout', { machines: listNames(detail.weeks_without) }) : '';

  const summaryParts: [string, string | number | null | undefined][] = isMultiMachine
    ? [[t('usage.v5.fleet.summaryMachine'), activeMachineName], [t('summary.range'), rangeName], [t('summary.accounts'), rows && accounts.length]]
    : [[t('summary.range'), rangeName], [t('summary.accounts'), rows && accounts.length]];

  const peerOptionLabel = (m: FleetMachine) => {
    if (m.online) return m.name;
    const dEntry = peerDetailOf(m);
    const aEntry = peerAccountOf(m);
    if (dEntry.freshness === 'cached' || aEntry.freshness === 'cached') {
      return t('usage.v5.fleet.optionCached', { machine: m.name });
    }
    return t('usage.v5.fleet.optionOffline', { machine: m.name });
  };

  return (
    <section id="s-usage" ref={rootRef} aria-label={t('usage.title')} className="accounts ssec usage4">
      <PageSummary parts={summaryParts} />

      <div className="u5-mode-bar">
        <div className="u5-seg" role="tablist" aria-label={t('usage.v5.viewAria')} data-usage-modes onKeyDown={tabKeys}>
          {(['limits', 'cost', 'tokens'] as Mode[]).map((m) => (
            <button
              key={m}
              type="button"
              role="tab"
              data-mode={m}
              aria-selected={mode === m}
              tabIndex={mode === m ? 0 : -1}
              onClick={() => setMode(m)}
            >
              {t(m === 'cost' ? 'usage.v5.tabCost' : m === 'tokens' ? 'usage.v5.tabTokens' : 'usage.v5.tabLimits')}
            </button>
          ))}
        </div>

        <div className="u5-mode-right">
          {isMultiMachine && (
            <span className="ssel">
              <select
                data-usage-machine-select
                aria-label={t('usage.v5.fleet.machineAria')}
                value={machineScope}
                onChange={(e) => setPickedMachine(e.target.value)}
              >
                <option value={ALL_MACHINES}>{t('usage.v5.fleet.allMachines')}</option>
                <option value={THIS_MAC}>{thisMacLabel}</option>
                {remotePeers.map((m) => (
                  <option key={m.id} value={m.id}>
                    {peerOptionLabel(m)}
                  </option>
                ))}
              </select>
              <Icon name="chevron-down" size={12} />
            </span>
          )}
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
              <Select label={t('usage.v4.scope')} value={scope} onChange={(v) => setScope(v as Scope)}>
                <option value="mac">{t('usage.v5.scopeMacShort')}</option>
                <option value="nunchiro">{t('usage.v5.scopeNunchiroShort')}</option>
              </Select>
            </>
          )}
          {(accounts.length > 2 || account.key !== '') && (
            <Select label={t('usage.v4.account')} value={accounts.find((a) => isPicked(a, account))?.key ?? ''} onChange={(key) => setAccount(key ? accountOf(accounts.find((a) => a.key === key)!) : ALL_ACCOUNTS)}>
              <option value="">{t('usage.v4.allAccounts')}</option>
              {accountOptions.map((o) => (
                <option key={o.key} value={o.key}>
                  {o.text}
                </option>
              ))}
            </Select>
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
              disabled={resets.busy || quota.busy}
              aria-busy={resets.busy || quota.busy || undefined}
              onClick={refresh}
            >
              {t('usage.v4.refresh')}
            </button>
          </div>
        </div>
      </div>

      {freshnessCues.length > 0 && (
        <div className="u5-fleet-strip" role="status" data-fleet-freshness>
          {freshnessCues.map((cue) => (
            <span
              key={cue.machineId}
              className={`u5-fleet-pill u5-fleet-pill-${cue.kind}`}
              data-machine-cue={cue.machineId}
              data-freshness={cue.kind}
            >
              {cue.text}
            </span>
          ))}
        </div>
      )}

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
      {(showMetrics ? detail?.partial : cutShort.length > 0) && <p className="dim u5-status">{showMetrics ? t('usage.v4.partial') : `${listNames(cutShort)}: ${t('usage.v4.partial')}`}</p>}

      {showMetrics && (
        <div className="u5-metrics">
          <div className="u5-card">
            <div className="u5-hero-top">
              <div className="u5-hero-left">
                <div className="u5-kicker">{kicker}</div>
                <div className="u5-headline-val" title={isCost ? costFmt.title : undefined}>
                  {headlineVal}
                </div>
                {heroSub && (
                  <p className="u5-headline-sub" role={!detail || activeSum.tokens === 0 ? 'status' : undefined}>
                    {heroSub}
                  </p>
                )}
                {cacheLine && <p className="u5-cache-line">{cacheLine}</p>}
              </div>
              <ProviderTiles t={t} splits={provSplits} isCost={isCost} spot={spot} known={detail !== null} onToggle={toggleSpot} />
            </div>

            <AgyQuotaLine t={t} quota={activeAgyQuota} now={now} scope={scope} onOpenLimits={() => setMode('limits')} />

            <div className="u5-chart-head">
              <h3 className="u5-h">{chartTitle}</h3>
              {spot && (
                <button type="button" className="btn sm u5-spot-clear" data-spot-clear title="Esc" aria-label={t('usage.cost.showAll')} onClick={() => clearSpot(spot)}>
                  {t('treeView.showAll')}
                </button>
              )}
              <span className="u5-gap" />
              {!empty && (days === '7' || days === '30') && (
                <span className="u5-wknd-key">
                  <i />
                  {t('usage.v5.weekend')}
                </span>
              )}
              <div className="u5-seg xs" role="tablist" aria-label={t('usage.v5.chartType')} data-chart-modes onKeyDown={tabKeys}>
                <button type="button" role="tab" data-chart="trend" aria-selected={chart === 'trend'} tabIndex={chart === 'trend' ? 0 : -1} onClick={() => setChart('trend')}>
                  <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                    <path d="M2 12.5 5.5 8.5 8.8 10 14 4" />
                  </svg>
                  <span>{t('usage.v5.chartTrend')}</span>
                </button>
                <button type="button" role="tab" data-chart="bars" aria-selected={chart === 'bars'} tabIndex={chart === 'bars' ? 0 : -1} onClick={() => setChart('bars')}>
                  <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
                    <rect x="2" y="8" width="2.6" height="5.5" rx=".7" />
                    <rect x="6.7" y="4" width="2.6" height="9.5" rx=".7" />
                    <rect x="11.4" y="6.2" width="2.6" height="7.3" rx=".7" />
                  </svg>
                  <span>{t('usage.v5.chartBars')}</span>
                </button>
              </div>
            </div>
            {series.length === 0 || empty ? (
              <div className="u5-chart-box u5-hold">{empty && t('usage.cost.noRecords')}</div>
            ) : (
              <UsageChart t={t} series={series} days={days} isCost={isCost} chart={chart} spot={spot} title={chartTitle} range={rangeName} lower={weeksNote !== ''} />
            )}
            {weeksNote && <p className="u5-foot-note" data-weeks-without>{weeksNote}</p>}
            {!isCost && <TokenMix t={t} sum={activeSum} />}
            {empty && <p className="u5-foot-note">{kept} · {t('usage.v5.footNote')}</p>}
          </div>

          {!empty && (
            <UsageBreakdown
              t={t}
              detail={detail}
              loading={selectedPeer ? selectedPeerFreshness === 'loading' : activeLocalDetail.state === 'loading'}
              days={days}
              range={rangeName}
              accounts={rows && (account.key ? 1 : accounts.length)}
              kept={kept}
              weeksNote={weeksNote}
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
              multiMachine={isMultiMachine && machineScope === ALL_MACHINES}
              singleRemoteAlias={selectedPeer?.alias ?? null}
            />
          )}
        </div>
      )}

      {mode === 'limits' && (
        <UsageLimits
          t={t}
          core={core}
          accounts={visibleAccounts}
          agyLimits={agyLimits}
          agyCards={fleetLimits.agyCards}
          showMachineSource={fleetLimits.showSource}
          rowsLoaded={rows !== null || error}
          claudeHere={!!rows?.some((r) => r.agent === 'claude')}
          filteredByAccount={account.key !== ''}
          nameOf={name}
          fullNameOf={fullName}
          now={now}
          pools={selectedPeer ? [] : pools}
          resetsOn={resetsOn}
          resets={resets}
          quota={quota}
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
