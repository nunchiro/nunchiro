// Settings > Model routing, "Auto may use": one row for each account of this Mac. A check means that Auto may use it, and
// nothing that this list does not show decides anything. The plans are stored in `accounts.auto`; OpenRouter is
// `team.overflow.enabled`, the same value as on its page in Providers.
import { useCallback, useEffect, useId, useState, type CSSProperties, type ReactNode } from 'react';
import type { Account, AccountAgent, AccountUsage, CoreClient, OpenrouterStatus, UsageLimit } from '../api';
import { passed } from '../chrome/usageWindows';
import { ErrorLines, rawError } from '../errors';
import type { T } from '../i18n';
import { PINNED_ACP } from '../settings/accounts/providers';
import { checkOnOpen, useOwnChecks } from '../settings/accounts/ownCheck';
import { openAgents } from '../settings/agents/open';
import { Sec, WhyFix } from '../settings/shell/Row';
import { CHANGED, saveOn, useCoreFeature } from '../settings/useFeatureSetting';
import './auto-accounts.css';

const AGENTS: [AccountAgent, string][] = [
  ['claude', 'Claude'],
  ['codex', 'Codex'],
];
const OWN = 'own';
/** At this much room or less the words of a row turn to the warning colour. */
const LOW_PCT = 10;
/** From here on a gauge is amber (design book, --limit-at: 80 % used). */
const GAUGE_WARN_PCT = 20;
const ID = /^[A-Za-z0-9-]{1,80}$/; // the core's `valid_id`
const isPlan = (pool: string) => /^(?:claude|codex):/.test(pool);

type Limits = { enabled?: boolean; per_run_micro_usd?: number; per_day_micro_usd?: number };
type Plan = Pick<Account, 'agent' | 'id'> & Partial<Account>;
const poolOf = (a: Plan) => `${a.agent}:${a.id}`;

/** What is stored: a list, `unset` (the defaults count), or `unreadable` (nothing may start). */
type Stored = string[] | 'unset' | 'unreadable';
function storedList(raw: unknown): Stored {
  if (raw === null || raw === undefined) return 'unset';
  return Array.isArray(raw) ? (raw as string[]) : 'unreadable'; // the names in it are the core's to judge (`auto_unreadable`)
}

/** The window with the least room, as the router counts it; one whose reset has passed says nothing. */
function tightest(row: AccountUsage | undefined, now: number): UsageLimit | undefined {
  return [row?.session, row?.weekly].filter((l): l is UsageLimit => !!l && !passed(l.resets_at, now)).sort((a, b) => a.left_pct - b.left_pct)[0];
}
const DAY = 86_400;
/** "Tue", or the time when it is less than a day away. */
const resetWord = (at: number, now: number) =>
  new Date(at * 1000).toLocaleString(document.documentElement.lang || undefined, at - now < DAY ? { hour: 'numeric', minute: '2-digit' } : { weekday: 'short' });
const usd = (micro: number) => {
  if (micro > 0 && micro < 10_000) return '<$0.01'; // a start may still use it
  const dollars = Math.floor(micro / 10_000) / 100;
  return `$${Number.isInteger(dollars) ? dollars : dollars.toFixed(2)}`;
};

/** One line: the check, the name, then what the row says. The row is the check's label, except where it holds a link. */
function Line({ name, on, disabled, onChange, say, right, low, link, row }: { name: string; on?: boolean; disabled?: boolean; onChange?: (on: boolean) => void; say?: ReactNode; right?: ReactNode; low?: boolean; link?: ReactNode; row: string }) {
  const id = useId();
  const Tag = onChange && !link ? 'label' : 'div';
  return (
    <Tag className="auto-row" data-auto-row={row} data-off={(onChange && !on) || undefined} data-can={(onChange && !disabled) || undefined}>
      {onChange ? <input type="checkbox" aria-label={name} aria-describedby={id} checked={!!on} disabled={disabled} onChange={(e) => onChange(e.target.checked)} /> : <span />}
      <span className="auto-name">{name}</span>
      <span className="auto-info" id={id}>
        <span className="auto-say">
          {say}
          {link}
        </span>
        {right && (
          <span className="auto-right" data-low={low || undefined}>
            {right}
          </span>
        )}
      </span>
    </Tag>
  );
}

export function AutoAccounts({ core, t }: { core: CoreClient; t: T }) {
  const [, , autoError, autoRetry, autoRead, , , auto] = useCoreFeature<string[]>('accounts.auto', [], core);
  const [, , claudeError, claudeRetry, claudeRead, , , claude] = useCoreFeature<string>('accounts.default.claude', '', core);
  const [, , codexError, codexRetry, codexRead, , , codex] = useCoreFeature<string>('accounts.default.codex', '', core);
  const [, , paidError, paidRetry, paidRead, , , paid] = useCoreFeature<Limits>('team.overflow', {}, core);
  const [list, setList] = useState<Awaited<ReturnType<CoreClient['accounts']>> | null>(null);
  const [repairing, setRepairing] = useState(false); // a choice in place of the unreadable list is on its way
  const [listError, setListError] = useState('');
  const [usage, setUsage] = useState<AccountUsage[]>([]);
  const [router, setRouter] = useState<OpenrouterStatus | null>(null);
  const [agy, setAgy] = useState(false);
  const checks = useOwnChecks();
  const checking = !!checks.claude?.running || !!checks.codex?.running;

  const read = useCallback(
    () =>
      core.accounts().then(
        (r) => (setList(r), setListError('')),
        (e) => setListError(rawError(e)),
      ),
    [core],
  );
  // The built-in accounts are checked when a page asks for it. The list then says how each pays, so it is read again.
  useEffect(() => checkOnOpen(core, ['claude', 'codex']), [core]);
  useEffect(() => void read(), [read, checking]);
  useEffect(() => {
    let live = true;
    void core.accountUsage(true).then((r) => live && setUsage(r.rows), () => {});
    void core.acpAgents().then((r) => live && setAgy(r.acp.some((a) => a.name === PINNED_ACP && a.state === 'approved')), () => {});
    void core.openrouterStatus().then(
      (r) => {
        if (live) setRouter(r.status);
        // What is left counts only while OpenRouter confirmed it a moment ago.
        if (r.status.connected && !r.status.fresh) void core.openrouterStatus(true).then((n) => live && setRouter(n.status), () => {});
      },
      () => {},
    );
    return () => void (live = false);
  }, [core]);

  const ready = autoRead && claudeRead && codexRead;
  const broken = !!list?.auto_unreadable;
  const stored = broken && !repairing ? 'unreadable' : storedList(auto.old);
  const whole = !!list && !list.incomplete && !listError;
  // Claude and Codex are there without the registry, too.
  const plans: Plan[] = AGENTS.flatMap(([agent]) => {
    const rows = list?.accounts.filter((a) => a.agent === agent) ?? [];
    return rows.length ? rows : [{ agent, id: OWN }];
  });
  const picked = { claude: claude.old, codex: codex.old };
  const isDefault = (a: Plan) => {
    const id = picked[a.agent];
    return a.id === (typeof id === 'string' && ID.test(id) ? id : OWN);
  };
  const isOn = (a: Plan) => ready && (stored === 'unset' ? isDefault(a) : stored !== 'unreadable' && stored.includes(poolOf(a)));

  const limits = (paid.old && typeof paid.old === 'object' && !Array.isArray(paid.old) ? paid.old : null) as Limits | null;
  const limited = !!limits && (limits.per_run_micro_usd ?? 0) > 0 && (limits.per_day_micro_usd ?? 0) > 0;
  const paidOn = paidRead && limited && !!limits?.enabled && !broken && stored !== 'unreadable';
  const paidRow = !!router?.connected || (paidRead && paid.old !== null);

  /** Until the core took a choice, its word that the stored list cannot be read stands, and so paid use is off. */
  const choose = async (...save: Parameters<typeof saveOn>) => {
    setRepairing(broken);
    const saved = await saveOn(...save);
    if (!broken) return;
    if (saved) setList((l) => l && { ...l, auto_unreadable: false });
    setRepairing(false);
    void read();
  };
  /** The whole list as the page shows it, with one row changed. Entries of accounts without a row stay: they start
   *  nothing, and "no row" does not prove that the account is gone. */
  const pick = (row: Plan, on: boolean) => {
    if (!whole) return;
    const rows = plans.filter((a) => (a === row ? on : isOn(a))).map(poolOf);
    const known = new Set(plans.map(poolOf));
    const kept = Array.isArray(stored) ? stored.filter((pool) => isPlan(pool) && !known.has(pool)) : [];
    [claude, codex, paid].forEach((e) => e.clear(CHANGED)); // the refusal of an earlier save
    // The first list is built on the defaults: when one of them changed since, the core refuses it. In place of a list
    // that cannot be read, the core also turns paid use off: the reply then has its new value.
    const seen = stored === 'unset' ? [claude, codex] : broken ? [paid] : [];
    void choose([[auto, [...rows, ...kept]]], seen);
  };
  const pickPaid = (on: boolean) => {
    [auto, claude, codex].forEach((e) => e.clear(CHANGED));
    void choose([[paid, { ...limits, enabled: on }], ...(on && stored === 'unreadable' ? [[auto, []] as [typeof auto, unknown]] : [])]);
  };

  const now = Date.now() / 1000;
  const state = (a: Plan): string => {
    if (a.folder_unreadable) return t('autoUse.folder');
    if (a.signed_in === 'no') return t('autoUse.signedOut');
    if (a.billing === 'metered') return t('autoUse.metered');
    if (a.signed_in === 'yes' && a.billing === 'plan') return '';
    return checking || !(list || listError) ? t('agents.page.checking') : t('autoUse.unchecked');
  };
  const planLine = (a: Plan, name: string, several: boolean) => {
    const why = state(a);
    const limit = tightest(usage.find((u) => u.agent === a.agent && u.id === a.id), now);
    const left = limit && Math.max(0, Math.min(100, Math.round(limit.left_pct)));
    return (
      <Line
        key={poolOf(a)}
        row={poolOf(a)}
        name={several && a.label ? `${name} · ${a.label}` : name}
        on={isOn(a)}
        disabled={!ready || !whole}
        onChange={(on) => pick(a, on)}
        say={why || (left === undefined ? t('autoUse.noRoom') : <span className="auto-bar" aria-hidden data-low={left <= GAUGE_WARN_PCT || undefined} style={{ '--left': `${left}%` } as CSSProperties} />)}
        right={
          !why && limit && left !== undefined ? (
            <>
              {t('autoUse.left', { pct: left })}
              <span className="auto-mu"> · {t('autoUse.resets', { when: resetWord(limit.resets_at, now) })}</span>
            </>
          ) : undefined
        }
        low={left !== undefined && left <= LOW_PCT}
      />
    );
  };

  const nothingOn = ready && paidRead && whole && !broken && !paidOn && !plans.some(isOn);
  const onlyPaid = ready && whole && paidOn && !plans.some(isOn);
  const left = router?.overflow_left_micro_usd;
  const notes = [
    listError || list?.incomplete ? t('autoUse.incomplete') : '',
    autoRead && stored === 'unreadable' ? t('autoUse.unreadable') : nothingOn ? t('autoUse.nothing') : onlyPaid ? t('autoUse.onlyPaid') : '',
    paidOn && left === 0 ? t('autoUse.spent') : '',
  ].filter(Boolean);
  return (
    <Sec id="h-auto-use" title={t('autoUse.title')} lede={t('autoUse.desc')} className="auto-use">
      {AGENTS.map(([agent, name]) => {
        const rows = plans.filter((a) => a.agent === agent);
        return rows.map((a) => planLine(a, name, rows.length > 1));
      })}
      {agy && <Line row="antigravity" name="Antigravity" say={t('autoUse.antigravity')} />}
      {paidRow && (
        <Line
          row="openrouter"
          name="OpenRouter $"
          on={paidOn}
          disabled={!paidRead || !autoRead || !limited || !whole}
          onChange={pickPaid}
          say={limited ? t('autoUse.paid') : t('autoUse.limitFirst')}
          link={paidRead && !limited && <WhyFix label={t('autoUse.openLimit')} run={() => openAgents('openrouter')} />}
          right={
            limited && left !== undefined ? (
              <>
                {usd(left)} <span className="auto-mu">{t('autoUse.leftToday')}</span>
              </>
            ) : undefined
          }
          low={left === 0}
        />
      )}
      {notes.length > 0 && (
        <div className="auto-notes" role="status">
          {notes.map((n) => (
            <p key={n}>{n}</p>
          ))}
        </div>
      )}
      <ErrorLines
        t={t}
        className="auto-err"
        all={[
          [listError, () => void read()],
          [autoError, autoRetry],
          [claudeError, claudeRetry],
          [codexError, codexRetry],
          [paidError, paidRetry],
        ]}
      />
    </Sec>
  );
}
