// Ticket 1031: the status bar's usage block and its popover (mockups docs/design/usage-home-1121/index.html part 1 and
// docs/design/bot-statusbar-1121/index.html 1-1; the shape is Orca's status-bar usage). Per provider its logo and two
// thin rows, "used % + time to reset" (chrome/UsageBar.tsx; which windows: chrome/usageWindows.ts); the popover shows
// every window. The numbers are the core's `account_usage`, read with `limits` (only the records that carry limits, so
// the timer never reads days of transcripts): the agents' own records on this Mac, no outbound call. Codex writes its
// limits there; Claude's come from what Claude Code hands its status line in a Nunchiro session (ticket 1036,
// `limits_at`), so Claude reads "no data" only before any Claude session ran. Antigravity's are the last snapshot the
// core kept. The timer renews an ageing snapshot and Refresh asks at once. A record older than `STALE` dims on the bar and
// says "as of <time>" in the popover. The Codex reset tickets are usage/CodexResets: off by default, read only on the
// owner's Refresh press, and every use confirms.
import { useCallback, useEffect, useRef, useState } from 'react';
import { accountName, type Account, type AccountAgent, type AccountUsage, type AgyLimits, type CoreClient } from '../api';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { ageText } from '../chat/PrChip';
import { openUsage, USAGE_POPOVER_EVENT } from '../settings/agents/open';
import { ACCOUNTS_CHANGED } from '../tree';
import { AgentLogo } from '../tree/AgentLogo';
import { barAccount, useClaudeQuota } from '../usage/ClaudeQuota';
import { ResetLineView, useResets, useResetsOn } from '../usage/CodexResets';
import { AgyBar, Meter, ProviderBar, tone } from './UsageBar';
import { accountWindows, agyGroups, allWindows, barRows, most, timeLeft, type AgyGroupView, type Window } from './usageWindows';
import './usage-block.css';

const AGENTS: [AccountAgent, string][] = [
  ['claude', 'Claude'],
  ['codex', 'Codex'],
];
// A codex is started by the owner's Refresh press alone (usage/CodexResets.tsx).
const READ_MS = 5 * 60_000;
const COMPACT = 'nunchiro.usage.compact';
// Ticket 1036: a record older than this (no session of the account wrote one since) says when it was made.
const STALE = 10 * 60;
const Refresh = () => (
  <svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
    <path d="M21 12a9 9 0 1 1-9-9c2.5 0 4.9 1 6.7 2.7L21 8M21 3v5h-5" />
  </svg>
);

/** The popover opens above the block's button. */
function above(b: HTMLElement) {
  const r = b.getBoundingClientRect();
  return { left: Math.max(4, r.left), bottom: window.innerHeight - r.top + 4 };
}

function Bars({ windows, left }: { windows: Window[]; left: (w: Window) => string }) {
  return (
    <div className="u-bars">
      {windows.map((w) => (
        <span className="u-m" key={w.key}>
          <span className="l">{w.label}</span>
          {w.off ? <span className="bar" /> : <Meter w={w} cls="bar" />}
          <span className="v" data-tone={w.off ? undefined : tone(w.used)}>
            {w.off ? '—' : `${w.used}%`}
          </span>
          <span className="w">{!w.off && w.resets_at > 0 && left(w)}</span>
        </span>
      ))}
    </div>
  );
}

/** Antigravity in the popover: each group by its full name, and when the kept snapshot was made. */
function AgyRow({ t, groups, asOf, compact, left }: { t: T; groups: AgyGroupView[]; asOf: string; compact: boolean; left: (w: Window) => string }) {
  return (
    <div className="u-row" data-usage-row="antigravity">
      <div className="u-top">
        <span className="u-ic">
          <AgentLogo kind="acp" name="Antigravity" size={12} />
        </span>
        <span className="u-name">Antigravity</span>
        <span className="u-reset">{t('usageBar.asOf', { time: asOf })}</span>
      </div>
      {groups.map((g) => {
        const windows = [g.h5, g.week].filter((w): w is Window => !!w);
        const top = most(windows.filter((w) => !w.off));
        return (
          <div className="u-group" key={g.name} data-agy-group={g.name}>
            <div className="u-gname">
              <span>{g.name}</span>
              {compact && top && (
                <span className="u-reset">
                  <span className="l">{top.resets_at > 0 && left(top)}</span> <b className="v" data-tone={tone(top.used)}>{top.used}%</b>
                </span>
              )}
            </div>
            {!compact && <Bars windows={windows} left={left} />}
          </div>
        );
      })}
    </div>
  );
}

export function UsageBlock({ t, core, connected, onManage }: { t: T; core: CoreClient; connected: boolean; onManage: () => void }) {
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [rows, setRows] = useState<AccountUsage[] | null>(null);
  const [agy, setAgy] = useState<AgyLimits | null>(null);
  const agyAt = useRef(0);
  const pausedAt = useRef(0);
  const [at, setAt] = useState<number | null>(null);
  const [now, setNow] = useState(Date.now());
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState({ left: 0, bottom: 0 });
  const [compact, setCompact] = useState(() => {
    try {
      return localStorage.getItem(COMPACT) === '1';
    } catch {
      return false;
    }
  });
  const [resetsOn, setResetsOn] = useResetsOn(core);
  const resets = useResets(core);
  const quota = useClaudeQuota(core);
  const root = useRef<HTMLSpanElement>(null);

  const read = useCallback(
    (kind: 'kept' | 'timer' | 'manual' = 'kept') => {
      const refresh = kind !== 'kept';
      // One automatic attempt per snapshot. A manual press or a different snapshot reopens the timer.
      if (refresh) pausedAt.current = kind === 'timer' ? agyAt.current : 0;
      void core.accounts(true).then((r) => setAccounts(r.accounts), () => {});
      void core.accountUsage(true, refresh).then((r) => {
        setRows(r.rows);
        // A kept read can finish after a fresh probe. Keep the newer snapshot.
        const updated = r.agy_limits?.updated_at ?? 0;
        if (refresh || updated >= agyAt.current || agyAt.current * 1000 > Date.now()) {
          if (updated !== agyAt.current) pausedAt.current = 0;
          agyAt.current = updated;
          setAgy(r.agy_limits ?? null);
        }
        setAt(Date.now());
        setNow(Date.now());
      }, () => {});
    },
    [core],
  );
  useEffect(() => {
    if (!connected) return;
    const seen = (tick = false) => {
      if (document.visibilityState !== 'visible') return;
      const age = Date.now() - agyAt.current * 1000;
      const renew = tick && agyAt.current > 0 && pausedAt.current !== agyAt.current && (age < 0 || age >= READ_MS);
      read(renew ? 'timer' : 'kept');
    };
    const changed = () => read(); // an event must not become `refresh`
    seen();
    const timer = setInterval(() => seen(true), READ_MS);
    const clock = setInterval(() => setNow(Date.now()), 60_000); // the time to reset counts down between reads
    window.addEventListener(ACCOUNTS_CHANGED, changed);
    return () => {
      clearInterval(timer);
      clearInterval(clock);
      window.removeEventListener(ACCOUNTS_CHANGED, changed);
    };
  }, [connected, read]);
  // OD28-01h: a Claude read from Anthropic finished: the kept numbers again.
  useEffect(() => void (quota.done && read()), [quota.done, read]);
  // The ask came from a text box: focus moves into the popover, so Escape closes it there and never reaches the composer.
  const asked = useRef(false);
  useEffect(() => {
    if (!open || !asked.current) return;
    asked.current = false;
    root.current?.querySelector<HTMLElement>('.usg-pop')?.focus();
  }, [open]);
  // OD28-01f: the composer's `/usage` asks for this popover; a block that is not shown leaves the ask to Settings.
  useEffect(() => {
    const ask = (e: Event) => {
      const b = root.current?.querySelector<HTMLElement>('button.usg');
      if (!b?.getClientRects().length) return;
      e.preventDefault();
      setPos(above(b));
      setOpen(true);
      const pop = root.current?.querySelector<HTMLElement>('.usg-pop');
      if (pop) pop.focus(); // already open: no open change runs the focus effect
      else asked.current = true;
    };
    window.addEventListener(USAGE_POPOVER_EVENT, ask);
    return () => window.removeEventListener(USAGE_POPOVER_EVENT, ask);
  }, []);
  const close = useCallback(() => {
    setOpen(false);
    root.current?.querySelector<HTMLElement>('button.usg')?.focus();
  }, []);
  useEffect(() => {
    if (!open) return;
    const off = (e: Event) => !root.current?.contains(e.target as Node) && setOpen(false);
    // WebKit (the app's webview) does not focus a clicked button, so the wrapper's onKeyDown never sees Escape: listen on the document too.
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && !root.current?.contains(document.activeElement) && (e.preventDefault(), close());
    document.addEventListener('pointerdown', off);
    document.addEventListener('keydown', esc);
    return () => (document.removeEventListener('pointerdown', off), document.removeEventListener('keydown', esc));
  }, [open, close]);

  const mine = (agent: AccountAgent) => accounts.filter((a) => a.agent === agent);
  const rowOf = (a: Account) => rows?.find((r) => r.agent === a.agent && r.id === a.id);
  const codexIds = mine('codex').map((a) => a.id);
  // OD28-01h: a failed Anthropic read hides that account's model lines (they may be out of date) and says why.
  const windowsOf = (a: Account) => {
    const limits = accountWindows(t, rowOf(a), now / 1000);
    return a.agent === 'claude' && quota.failed(a.id) ? { ...limits, extras: [] } : limits;
  };
  // The owner's press: the records again, and (only with the reset feature on) one codex per Codex account, and (only
  // with Claude usage from Anthropic on) one read for the bar's Claude account.
  const refresh = () => {
    read('manual');
    if (resetsOn) void resets.refresh(codexIds);
    const claude = barAccount(accounts);
    if (quota.on && claude) void quota.refresh(claude.id);
  };
  const density = (v: boolean) => {
    setCompact(v);
    try {
      localStorage.setItem(COMPACT, v ? '1' : '0');
    } catch {
      /* storage went away: the choice lasts until the window closes */
    }
  };
  const left = (w: Window) => timeLeft(t, w.resets_at - now / 1000);
  const stale = (at?: number) => !!at && now / 1000 - at > STALE;
  // With the date once the record is a day old: a time alone would read as today's.
  const stamp = (at: number) =>
    new Date(at * 1000).toLocaleString(document.documentElement.lang || undefined, { ...(now / 1000 - at > 86_400 ? { month: 'short', day: 'numeric' } : {}), hour: 'numeric', minute: '2-digit' });
  const asOf = (row?: AccountUsage) => (stale(row?.limits_at) ? t('usageBar.asOf', { time: stamp(row!.limits_at!) }) : '');
  const groups = agyGroups(t, agy, now / 1000);
  const refreshButton = (cls: string) => (
    <button type="button" className={cls} data-hint-quiet aria-label={t('usage.v4.refreshAria')} data-tip={t('usage.v4.refreshAria')} disabled={resets.busy || quota.busy} aria-busy={resets.busy || quota.busy || undefined} onClick={refresh}>
      <Refresh />
    </button>
  );

  return (
    <span className="usg-wrap" ref={root} onKeyDown={(e) => open && e.key === 'Escape' && (e.preventDefault(), e.stopPropagation(), close())}>
      <button
        type="button"
        id="usage-block"
        className={`it usg${open ? ' on' : ''}`}
        data-hint-quiet
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={(e) => {
          setPos(above(e.currentTarget));
          setOpen((o) => !o);
        }}
      >
        <span className="sr">{t('usageBar.used')}</span>
        {AGENTS.map(([agent, name]) => {
          const list = mine(agent);
          // One account per agent on the bar: the one new sessions start on (the account switch's pick).
          const a = list.find((x) => x.session_default) ?? list.find((x) => x.default) ?? list[0];
          if (!a) return null;
          const row = rowOf(a);
          const limits = windowsOf(a);
          const top = most(allWindows(limits));
          return (
            <ProviderBar
              key={agent}
              t={t}
              agent={agent}
              name={name}
              rows={compact ? (top ? [top] : []) : barRows(limits)}
              stale={stale(row?.limits_at)}
              now={now / 1000}
              reset={agent === 'codex' && resetsOn ? resets.lines[a.id]?.read : undefined}
            />
          );
        })}
        {agy && <AgyBar t={t} groups={groups} compact={compact} stale={stale(agy.updated_at)} now={now / 1000} />}
      </button>
      {refreshButton('it usg-ref')}
      {open && (
        <div className="usg-pop glass" role="dialog" aria-label={t('usage.title')} style={pos} tabIndex={-1}>
          <div className="u-head">
            <b>{t('usage.title')}</b>
            <span className="grow" />
            <span className="dim">{[t('usageBar.all'), at && ageText(new Date(at).toISOString(), now, t)].filter(Boolean).join(' · ')}</span>
            {refreshButton('u-refresh')}
          </div>
          <div className="u-seg">
            <span className="dseg" role="radiogroup" aria-label={t('usageBar.density')}>
              {([false, true] as const).map((v) => (
                <label key={String(v)}>
                  <input type="radio" name="usg-density" checked={compact === v} onChange={() => density(v)} />
                  {t(v ? 'usageBar.compact' : 'usageBar.detailed')}
                </label>
              ))}
            </span>
          </div>
          <div className="u-rows">
            {AGENTS.flatMap(([agent, name]) =>
              mine(agent).map((a, i) => {
                const row = rowOf(a);
                const ws = allWindows(windowsOf(a));
                const failed = agent === 'claude' ? quota.failed(a.id) : undefined;
                const top = most(ws);
                const soon = ws.reduce<Window | undefined>((x, w) => (!x || w.resets_at < x.resets_at ? w : x), undefined);
                const line = resets.lines[a.id] ?? {};
                return (
                  <div className="u-row" key={`${agent}:${a.id}`} data-usage-row={`${agent}:${a.id}`}>
                    <div className="u-top">
                      <span className="u-ic">
                        <AgentLogo kind={agent} size={12} />
                      </span>
                      <span className="u-name">
                        {name}
                        <span className="dim"> · {accountName(t, a)}</span>
                      </span>
                      {top &&
                        (compact ? (
                          <span className="u-reset">
                            <span className="l">{left(top)}</span> <b className="v" data-tone={tone(top.used)}>{top.used}%</b>
                          </span>
                        ) : (
                          <span className="u-reset">{t('usageBar.resetsIn', { time: left(soon!) })}</span>
                        ))}
                    </div>
                    {top && asOf(row) && <div className="u-line dim">{asOf(row)}</div>}
                    {!top && <div className="u-line dim">{row?.limit_resets ? t('settings.accounts.limit', { when: row.limit_resets }) : t('usage.v4.noRecords')}</div>}
                    {top && !compact && <Bars windows={ws} left={left} />}
                    {failed && (
                      <div className="u-line dim" role="status" data-claude-quota-error>
                        {t('claudeQuota.failed', { reason: failed })}
                      </div>
                    )}
                    {/* The reset tickets stay in Compact too: an action is never hidden by a density. */}
                    {agent === 'codex' && resetsOn && <ResetLineView t={t} line={line} onAsk={() => resets.confirm(a.id, true)} onUse={() => void resets.use(a.id).then(() => read())} onCancel={() => resets.confirm(a.id, false)} />}
                    {agent === 'codex' && !resetsOn && i === 0 && (
                      <>
                        <div className="rst">
                          <span className="dim">{t('usageBar.resetsOff')}</span>
                          <button type="button" className="btn" onClick={() => void setResetsOn(true)}>
                            {t('chat.pr.turnOn')}
                          </button>
                        </div>
                        <div className="u-hint">{t('usageBar.resetsNote')}</div>
                      </>
                    )}
                  </div>
                );
              }),
            )}
            {agy && <AgyRow t={t} groups={groups} asOf={stamp(agy.updated_at)} compact={compact} left={left} />}
          </div>
          <button type="button" className="u-foot" onClick={() => (setOpen(false), openUsage())}>
            <span>{t('usageBar.details')}</span>
            <Icon name="chevron-right" size={12} />
          </button>
          <button type="button" className="u-foot" onClick={() => (setOpen(false), onManage())}>
            <span>{t('accountSwitch.manage')}</span>
            <Icon name="chevron-right" size={12} />
          </button>
        </div>
      )}
    </span>
  );
}
