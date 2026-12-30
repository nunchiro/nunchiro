// Settings > Usage > Limits: the answer line and one table with a row for each limit, then the settings of the limits.
// Mockup: docs/internal/settings/usage-1223-final.html. Every figure comes from `account_usage`; this file asks for nothing.
import { useState, type ReactNode } from 'react';
import type { AccountAgent, AgyLimits, CoreClient } from '../api';
import { timeLeft } from '../chrome/usageWindows';
import { poolLabel, type PoolState } from '../features/SkillLibrary';
import type { Key } from '../i18n';
import { Icon } from '../icons/Icon';
import { THIS_MAC } from '../machines/fleet';
import { openExternal } from '../sandbox/link';
import { AgentLogo } from '../tree/AgentLogo';
import { ClaudeQuotaSettings, type useClaudeQuota } from './ClaudeQuota';
import { CodexResetSettings, ResetLineView, ResetLog, type useResets } from './CodexResets';
import { formatCacheAge, type DedupedAgyLimit, type MachineFreshness } from './fleetMerge';
import { RECENT_MS, accountLimits, agyWindows, judge, recent, type Judged, type LimitWindow } from './limitWindows';
import { shortAgyGroupLabel, type AccountUsage, type ProviderId } from './UsageDetail';
import './usage-limits.css';

type T = (key: Key, args?: Record<string, string | number>) => string;
const CLAUDE_USAGE_URL = 'https://claude.ai/settings/usage';
/** A no-break space keeps the name of an account in one piece. */
const NB = String.fromCharCode(160);

export interface UsageLimitAccountItem {
  r: AccountUsage;
  agent: AccountAgent;
  title: string;
  key: string;
  displayLabel?: string;
  machineId?: string;
  machineName?: string;
  machines?: string[];
  /** The account's own name on each of its Macs (fleetMerge.ts). */
  on?: Record<string, string>;
  local?: boolean;
  freshness?: MachineFreshness;
  cachedAt?: number | null;
  /** When the newest read that stopped early was made; absent for the rows of this Mac alone. */
  partialAt?: number | null;
}
type Source = Partial<Pick<UsageLimitAccountItem, 'machineId' | 'machineName' | 'machines' | 'freshness' | 'cachedAt'>>;

const lang = () => document.documentElement.lang || undefined;
const list = (names: string[]) => new Intl.ListFormat(lang()).format(names);
const resetTime = (seconds: number) => new Date(seconds * 1000).toLocaleString(lang(), { weekday: 'short', hour: 'numeric', minute: '2-digit' });
/** "Thursday night": the estimate is not better than a part of a day. English puts "at" or "in the" between the two. */
const roughly = (ms: number) => new Date(ms).toLocaleString(lang(), { weekday: 'long', dayPeriod: 'long' }).replace(/, (?:at|in the) /, ' ');

const shortName = (t: T, w: LimitWindow) => (w.kind === 'h5' ? t('usage.limit.w5') : w.kind === 'week' ? t('usage.limit.week') : t(w.span === 5 * 3600 ? 'usage.limit.extra5' : 'usage.limit.extra', { name: w.name ?? '' }));
const rowName = (t: T, w: LimitWindow) => {
  if (w.kind === 'h5') return t('usage.v5.window5h');
  if (w.kind === 'week' || !w.name) return t('usage.v5.windowWeekly');
  return w.span === 5 * 3600 ? `${t('usage.v5.window5h')} · ${w.name}` : t('usage.v5.windowWeeklyExtra', { name: w.name });
};

/** How old the numbers of an account are: one age, or an age for each group of limits that share it. */
function ageText(t: T, windows: LimitWindow[], now: number) {
  const ages = new Map<string, string[]>();
  for (const w of windows) {
    const age = w.at === null ? t('usage.limit.unknownTime') : formatCacheAge(w.at, now, t);
    ages.set(age, [...(ages.get(age) ?? []), shortName(t, w)]);
  }
  if (ages.size < 2) return [...ages.keys()][0] ?? '';
  return [...ages].map(([age, names]) => t('usage.limit.ageOf', { names: list(names), age })).join(' · ');
}

/** `partial`: a read of the last 10 minutes stopped early, so a newer number can be missing. */
type Unit = { key: string; provider: ProviderId; name: string; full: string; windows: LimitWindow[]; partial?: boolean };
type Hit = { unit: Unit; w: LimitWindow; j: Judged };

/** The sentence about the limits that run out before their reset, and one for each when they differ. */
function runOut(t: T, out: Hit[], names: string, units: Unit[]): [string, string] {
  const many = new Set(out.map((h) => h.unit)).size > 1;
  const whens = new Set(out.map((h) => roughly(h.j.when!)));
  const windows = new Set(out.map((h) => shortName(t, h.w)));
  if (whens.size > 1 || windows.size > 1) {
    const each = out.map((h) => t('usage.limit.outEach', { name: h.unit.name, window: shortName(t, h.w), when: roughly(h.j.when!) }));
    return [t(many ? 'usage.limit.outMixedMany' : 'usage.limit.outMixedOne', { names }), `${each.join('; ')}.`];
  }
  // "Both" only when the page has no third limit of this kind, also no old one.
  const both = out.length === 2 && units.flatMap((u) => u.windows).filter((w) => w.kind === out[0]!.w.kind).length === 2;
  return [t(!many ? 'usage.limit.outOne' : both ? 'usage.limit.outBoth' : 'usage.limit.outMany', { names, window: [...windows][0]!, when: [...whens][0]! }), ''];
}

/** What the recent numbers say together. Without one there is no line: an old number is no answer about now. After a read
 *  of one of these accounts that stopped early it only warns. */
function Answer({ t, units, now }: { t: T; units: Unit[]; now: number }) {
  const all = units.map((unit) => ({ unit, hits: unit.windows.filter((w) => !w.off && recent(w, now)).map((w): Hit => ({ unit, w, j: judge(w, now) })) })).filter((u) => u.hits.length > 0);
  if (!all.length) return null;
  const full = all.flatMap((u) => u.hits).filter((h) => h.j.state === 'full');
  const out = all.flatMap((u) => u.hits).filter((h) => h.j.state === 'out');
  if (!full.length && !out.length && all.some((u) => u.unit.partial)) return null;
  const names = (of: Hit[]) => {
    const each = [...new Map(of.map((h) => [h.unit.key, h.unit.name])).values()]; // by account: two can have one name
    return each.length > 3 ? t('usage.limit.accounts', { n: each.length }) : list(each);
  };
  const [outHead, outEach] = out.length ? runOut(t, out, names(out), units) : ['', ''];
  const head =
    full.length === 1
      ? t('usage.limit.fullOne', { name: full[0]!.unit.name, window: shortName(t, full[0]!.w) })
      : full.length
        ? t('usage.limit.fullMany', { names: names(full) })
        : outHead || t('usage.limit.noneOut');
  const lines = [
    ...full
      .filter((h) => h.w.limit.resets_at)
      .map((h) => {
        const time = resetTime(h.w.limit.resets_at!);
        return full.length === 1 ? t('usage.limit.fullIt', { time }) : t('usage.limit.fullReset', { name: h.unit.name, window: shortName(t, h.w), time });
      }),
    full.length && outHead ? `${outHead}.` : '',
    outEach,
    !full.length || out.length ? t('usage.limit.estimate') : '',
  ];
  return (
    <div className="u6-answer" data-limits-answer data-state={full.length ? 'full' : out.length ? 'warn' : 'ok'}>
      <Icon name={full.length || out.length ? 'alert' : 'check'} />
      <h2>{head}</h2>
      <p>{lines.filter(Boolean).join(' ')}</p>
      {/* In the order of the table, never ranked: the ages differ. */}
      <ul>
        {all.map(({ unit, hits }) => {
          const h = hits.reduce((a, b) => (b.j.used > a.j.used ? b : a));
          return (
            <li key={unit.key} data-p={unit.provider}>
              <Logo provider={unit.provider} />
              <span className="nm" title={unit.full}>{unit.full}</span>
              <b>{t('usage.limit.left', { pct: 100 - h.j.used })}</b>
              <span className="how">{shortName(t, h.w)} · {formatCacheAge(h.w.at!, now, t)}</span>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

const Logo = ({ provider }: { provider: ProviderId }) => (provider === 'antigravity' ? <AgentLogo kind="acp" name="Antigravity" size={14} /> : <AgentLogo kind={provider} size={14} />);

const VERDICT = { full: 'usage.limit.reached', ahead: 'usage.limit.aheadPace', ok: 'usage.limit.onPace' } as const;

/** A figure, short for the columns and with its word for a narrow page (usage-limits.css shows one of them). */
const Figure = ({ cls, short, long }: { cls: string; short: string; long: string }) => (
  <span role="cell" className={`${cls} n`}>
    <span className="u6-wide">{short}</span>
    <span className="u6-k">{long}</span>
  </span>
);

/** One limit. */
function LimitRow({ t, w, now, agy }: { t: T; w: LimitWindow; now: number; agy?: boolean }) {
  const ids = { 'data-window': w.id, ...(agy ? { 'data-agy-bucket': w.id } : {}) };
  if (w.off)
    return (
      <div role="row" className="u6-lrow off" data-disabled="true" {...ids}>
        <span role="rowheader" className="u6-w">{rowName(t, w)}</span>
        <span role="cell" className="u6-meter" />
        <span role="cell" className="u6-pace">{t('usage.v5.agyBucketDisabled')}</span>
      </div>
    );
  const j = judge(w, now);
  const over = j.pace !== null && j.used > j.pace && j.state !== 'ok';
  const end = over ? j.pace! : j.used;
  const elapsed = j.pace === null ? '' : t('usage.limit.elapsed', { pct: j.pace });
  const resets = w.limit.resets_at && w.limit.resets_at > 0 ? w.limit.resets_at : null;
  return (
    <div role="row" className="u6-lrow" data-j={j.state} {...ids}>
      <span role="rowheader" className="u6-w">{rowName(t, w)}</span>
      <span role="cell" className="u6-meter">
        <span className={`fill${over ? ' cut' : ''}`} style={{ width: `${end}%` }} />
        {over && <span className="over" style={{ left: `${end}%`, width: `${j.used - end}%` }} />}
        {j.pace !== null && <i style={{ left: `${j.pace}%` }} />}
        {elapsed && <span className="u6-mtip" aria-hidden="true">{elapsed}</span>}
      </span>
      <span role="cell" className="u6-elapsed n">
        {j.pace === null ? '—' : (
          <>
            <span className="u6-wide" aria-hidden="true">{j.pace}%</span>
            <span className="u6-k" aria-hidden="true">{t('usage.limit.elapsedShort', { pct: j.pace })}</span>
            <span className="sr">{elapsed}</span>
          </>
        )}
      </span>
      <Figure cls="u6-used" short={`${j.used}%`} long={t('usage.limit.used', { pct: j.used })} />
      <Figure cls="u6-left" short={`${100 - j.used}%`} long={t('usage.limit.left', { pct: 100 - j.used })} />
      <span role="cell" className="u6-resets">
        {resets === null ? t('usage.limit.noReset') : (
          <>
            <span className="u6-wide"><b>{resetTime(resets)}</b></span>
            <span className="u6-k"><b>{t('usage.limit.resets', { time: resetTime(resets) })}</b></span> · {timeLeft(t, resets - now / 1000)}
          </>
        )}
      </span>
      <span role="cell" className="u6-pace">
        {j.state !== 'plain' && <Icon name={j.state === 'ok' ? 'check' : 'alert'} size={12} />}
        {j.state === 'plain' ? '' : j.state === 'out' ? t('usage.limit.mayRunOut', { when: roughly(j.when!) }) : t(VERDICT[j.state])}
      </span>
    </div>
  );
}

/** Which Mac the numbers come from. "Cached" only for numbers from the cache. */
function sourceText(t: T, now: number, s: Source, show: boolean): { text: string; title?: string } | null {
  if (!s.machineName) return null;
  if (s.freshness === 'cached' && s.cachedAt != null) return { text: t('usage.v5.fleet.cachedMachine', { machine: s.machineName, age: formatCacheAge(s.cachedAt, now, t) }) };
  if (!show) return null;
  if (s.machines && s.machines.length > 1) return { text: t('usage.v5.fleet.allMachines'), title: s.machines.join(', ') };
  return { text: t('usage.v5.fleet.limitFrom', { machine: s.machineName }) };
}

type BlockProps = { id: string; provider: ProviderId; title: string; chip: string; chipTitle?: string; source?: Source; from?: ReturnType<typeof sourceText>; end: ReactNode; children: ReactNode };
/** The rows of one account under its name. */
const Block = ({ id, provider, title, chip, chipTitle, source, from, end, children }: BlockProps) => (
  <div role="rowgroup" className="u6-acct" data-p={provider} data-limit={id} data-limit-source={source?.machineId} data-limit-freshness={source?.freshness} data-limit-machines={source?.machines?.length} tabIndex={-1}>
    <div className="u6-who">
      <Logo provider={provider} />
      <h3 title={title}>{title}</h3>
      <span className="u6-meta" title={chipTitle}>{chip}</span>
      {from && <span className="u6-meta" data-limit-source-chip title={from.title}>{from.text}</span>}
      <span className="u6-meta end">{end}</span>
    </div>
    {children}
  </div>
);

type AgyCard = { key: string; limits: AgyLimits; accountLabel?: string; hasLocal: boolean; machineIds?: string[] } & Source;
/** The Mac that names a card: this Mac when it has the account, also when the numbers come from another one. */
const agyMac = (c: AgyCard) => c.machines?.[c.machineIds?.indexOf(THIS_MAC) ?? -1] ?? c.machineName;
function AgyBlock({ t, card, now, showSource, tokens }: { t: T; card: AgyCard; now: number; showSource: boolean; tokens: ReactNode }) {
  // A snapshot of an earlier day says its date: a time alone would read as today's.
  const updated = new Date(card.limits.updated_at * 1000);
  const today = updated.toDateString() === new Date(now).toDateString();
  const time = updated.toLocaleString(lang(), { ...(today ? {} : { month: 'short', day: 'numeric' }), hour: 'numeric', minute: '2-digit' });
  const groups = card.limits.groups.map((g) => ({ name: g.name, windows: agyWindows(g, card.limits.updated_at, now) })).filter((g) => g.windows.length > 0);
  return (
    <Block
      id={card.hasLocal ? 'antigravity:local' : card.key}
      provider="antigravity"
      title={card.accountLabel ? `Antigravity · ${card.accountLabel}` : 'Antigravity'}
      chip={t('usage.v5.agyCliChip')}
      chipTitle={t('usage.v5.agyCliHint')}
      source={card}
      from={sourceText(t, now, card, showSource)}
      end={<>{groups.length === 0 && `${t('usage.v4.noRecords')} · `}<span data-agy-updated>{t('usage.v4.updated', { time })}</span></>}
    >
      {groups.map((g) => (
        <div key={g.name} data-agy-group={g.name}>
          <div role="row" className="u6-group"><span role="rowheader">{g.name}</span></div>
          {g.windows.map((w) => <LimitRow key={w.id} t={t} w={w} now={now} agy />)}
        </div>
      ))}
      <div className="u6-agy">{tokens}</div>
    </Block>
  );
}

type Resets = ReturnType<typeof useResets>;
type Quota = ReturnType<typeof useClaudeQuota>;

/** What an account shows: its limits with their times, and for an account of this Mac its state and its controls. */
function accountRow(a: UsageLimitAccountItem, label: string, now: number, pools: PoolState[], resets: Resets, quota: Quota) {
  const local = a.local !== false;
  const own = `${a.agent}:${a.r.id}`;
  // OD28-01h: a failed Anthropic read hides the account's model lines and says why.
  const failed = a.agent === 'claude' && local ? quota.failed(a.r.id) : undefined;
  const line = a.agent === 'codex' && local ? resets.lines[a.r.id] : undefined;
  const read = line?.read && line.readAt ? { ...line.read, at: line.readAt } : undefined;
  return {
    a,
    // `key` names the Mac as soon as there are two; a link names an account of this Mac without it.
    id: local ? own : a.key,
    local,
    failed,
    line,
    read,
    title: `${a.title} · ${label}`,
    windows: accountLimits(failed ? { ...a.r, extra_limits: [] } : a.r, now, read),
    pool: local ? pools.find((p) => p.pool === own) : undefined,
  };
}

function AccountBlock({ t, now, row, showSource, resetsOn, resets, linkNote }: { t: T; now: number; row: ReturnType<typeof accountRow>; showSource: boolean; resetsOn: boolean; resets: Resets; linkNote: (r: AccountUsage) => ReactNode }) {
  const { a, id, local, failed, line, read, title, windows, pool } = row;
  const end = [
    windows.length ? ageText(t, windows, now) : t('usage.v4.noRecords'),
    pool && t('usage.limit.acctState', { state: t(`library.${pool.freshness}`) }),
    pool && t('library.running', { count: pool.running }),
  ];
  return (
    <Block
      id={id}
      provider={a.agent}
      title={title}
      chip={t(a.agent === 'claude' ? 'usage.v5.statuslineHook' : read?.session || read?.weekly ? 'usage.v5.appServerChip' : 'usage.v5.localRecordsChip')}
      source={a}
      from={sourceText(t, now, a, showSource)}
      end={end.filter(Boolean).join(' · ')}
    >
      {local && a.r.link && <div className="u5-link-note">{linkNote(a.r)}</div>}
      {windows.map((w) => <LimitRow key={w.id} t={t} w={w} now={now} />)}
      {failed && (
        <p className="u6-line" role="status" data-claude-quota-error>
          <Icon name="alert" size={12} />
          {t('claudeQuota.failed', { reason: failed })}
        </p>
      )}
      {a.agent === 'claude' && !windows.some((w) => w.kind === 'h5') && (
        <p className="u6-line u6-hint">
          <span>{t('usage.v5.claude5hAbsent')}</span>
          <a href={CLAUDE_USAGE_URL} target="_blank" rel="noopener noreferrer" onClick={(e) => (e.preventDefault(), void openExternal(CLAUDE_USAGE_URL))}>
            {t('usage.v5.openClaudeUsage')}
          </a>
        </p>
      )}
      {local && a.agent === 'codex' && resetsOn && (
        <div className="u6-line">
          <ResetLineView t={t} line={line ?? {}} onAsk={() => resets.confirm(a.r.id, true)} onUse={() => void resets.use(a.r.id)} onCancel={() => resets.confirm(a.r.id, false)} />
        </div>
      )}
    </Block>
  );
}

const Head = ({ t }: { t: T }) => (
  <div role="rowgroup">
    <div role="row" className="u6-lrow u6-lhead">
      <span role="columnheader">{t('usage.limit.colWindow')}</span>
      <span role="columnheader" className="u6-tickkey"><i className="over" />{t('usage.limit.keyOver')}</span>
      <span role="columnheader" className="n u6-tickkey"><i />{t('usage.limit.colElapsed')}</span>
      <span role="columnheader" className="n">{t('usage.limit.colUsed')}</span>
      <span role="columnheader" className="n">{t('usage.limit.colLeft')}</span>
      <span role="columnheader">{t('usage.limit.colResets')}</span>
      <span role="columnheader">{t('usage.limit.colPace')}</span>
    </div>
  </div>
);

export function UsageLimits(p: {
  t: T;
  core: CoreClient;
  accounts: UsageLimitAccountItem[];
  agyLimits?: AgyLimits | null;
  agyCards?: DedupedAgyLimit[];
  showMachineSource?: boolean;
  rowsLoaded: boolean;
  /** This Mac has a Claude account, whatever Mac or account is chosen above. */
  claudeHere: boolean;
  filteredByAccount?: boolean;
  nameOf: (r: AccountUsage) => string;
  /** The name in the account menu: with the Mac when two accounts share it. */
  fullNameOf: (a: UsageLimitAccountItem) => string;
  now: number;
  /** The accounts of this Mac as Auto sees them; none while another Mac is chosen. */
  pools: PoolState[];
  resetsOn: boolean;
  resets: Resets;
  quota: Quota;
  prefsOpen: boolean;
  onTogglePrefs: (open: boolean) => void;
  linkNote: (r: AccountUsage) => ReactNode;
  onSpotlightAgy: () => void;
}) {
  const { t, now, accounts, agyLimits, agyCards, showMachineSource = false, rowsLoaded, claudeHere, filteredByAccount, resetsOn, resets, quota } = p;
  const [brief, setBrief] = useState('');
  const rows = accounts.map((a) => accountRow(a, a.displayLabel ?? p.nameOf(a.r), now, p.pools, resets, quota));
  const ownAgy: AgyCard[] = agyLimits?.groups.length ? [{ key: 'antigravity:local', limits: agyLimits, hasLocal: true }] : [];
  const cards: AgyCard[] = filteredByAccount ? [] : (agyCards ?? ownAgy); // an empty result of the chosen Macs stays empty
  const single = (agent: AccountAgent) => accounts.filter((x) => x.agent === agent).length < 2;
  const units: Unit[] = [
    ...rows.map(({ a, id, windows }) => ({ key: id, provider: a.agent, name: single(a.agent) ? a.title : p.fullNameOf(a).replaceAll(' ', NB), full: p.fullNameOf(a), windows, partial: a.r.partial && now - (a.partialAt ?? now) <= RECENT_MS })),
    ...cards.flatMap((c) =>
      c.limits.groups.map((g) => {
        const label = shortAgyGroupLabel(g.name);
        const shared = cards.some((x) => x !== c && x.limits.groups.some((y) => shortAgyGroupLabel(y.name) === label));
        const full = ['Antigravity', label, shared && agyMac(c)].filter(Boolean).join(' · ');
        return { key: `${c.key}:${g.name}`, provider: 'antigravity' as const, name: full.replaceAll(' ', NB), full, windows: agyWindows(g, c.limits.updated_at, now) };
      }),
    ),
  ];
  const others = filteredByAccount ? [] : p.pools.filter((x) => !rows.some((r) => r.pool === x));
  const tokens = (
    <button type="button" className="btn sm" data-agy-spotlight onClick={p.onSpotlightAgy}>
      {t('usage.limit.agyTokens')}
    </button>
  );
  return (
    <div className="u6-limits" role="group" aria-label={t('usage.v4.limits')}>
      {(rowsLoaded || rows.length > 0 || cards.length > 0) && (
        <div className="u6-card">
          <Answer t={t} units={units} now={now} />
          <div role="table" aria-label={t('usage.v5.tabLimits')}>
            <Head t={t} />
            {rows.map((row) => <AccountBlock key={row.id} t={t} now={now} row={row} showSource={showMachineSource} resetsOn={resetsOn} resets={resets} linkNote={p.linkNote} />)}
            {cards.map((c) => <AgyBlock key={c.key} t={t} card={c} now={now} showSource={showMachineSource} tokens={tokens} />)}
            {!filteredByAccount && !cards.length && (
              <Block id="antigravity:local" provider="antigravity" title={t('usage.v5.agyTitle')} chip={t('usage.v5.acpLocalChip')} end={t('usage.v5.agyUnavailable')}>
                <div className="u6-agy"><p>{t('usage.v5.agyHonest')}</p>{tokens}</div>
              </Block>
            )}
          </div>
          {others.map((x) => (
            <p key={x.pool} className="u6-line" data-pool-line>
              {poolLabel(t, x.pool)} · {t(`library.${x.freshness}`)} · {t('library.running', { count: x.running })}
            </p>
          ))}
        </div>
      )}
      {(claudeHere || rowsLoaded) && (
        <div className="u6-opts">
          <h2>
            {t('usage.limit.settings')}
            {showMachineSource && <em>{t('usage.v5.fleet.thisMac')}</em>}
          </h2>
          <div className="scard">
            {claudeHere && <div data-limit-settings="claude"><ClaudeQuotaSettings t={t} quota={quota} /></div>}
            {rowsLoaded && (
              <div data-codex-reset-prefs tabIndex={-1}>
                <details className="u5-quiet-prefs" open={p.prefsOpen} onToggle={(e) => p.onTogglePrefs((e.currentTarget as HTMLDetailsElement).open)}>
                  <summary>
                    <span>{t('usage.v5.codexResetPrefs')}</span>
                    {brief && <span className="brief">{brief}</span>}
                    <Icon name="chevron-right" size={12} />
                  </summary>
                  <CodexResetSettings t={t} core={p.core} onBrief={setBrief} />
                  {resetsOn && <ResetLog t={t} log={resets.log} problem={resets.logProblem} />}
                </details>
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
