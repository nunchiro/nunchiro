// Ticket 355, mockup C: the parts of Settings > Accounts that are not Claude's or Codex's own accounts: the add tiles, the
// one form that checks and approves an ACP entry (it replaced the Agents page's setup sheet, V2-4b).
// The form's promises stay the sheet's: the exact command and env names are shown, the core's confined check runs
// before approval, and "Approve and add" compares what the core stored with what was shown before it grants that hash
// (threat 1). Only variable names are ever saved: a value typed into the name field is refused and cleared, never echoed.
import { PLAIN } from '../../plainText';
import { useCoreFeature } from '../useFeatureSetting';
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import type {
  AcpCheck,
  AcpEntry,
  AcpRow,
  AgentView,
  CoreClient,
  OpenrouterAuthPhase,
  OpenrouterHarness,
  OpenrouterOverflowCap,
  OpenrouterStatus,
} from '../../api';
import type { Key } from '../../i18n';
import { Icon } from '../../icons/Icon';
import { openExternal } from '../../sandbox/link';
import { AgentLogo } from '../../tree/AgentLogo';
import { ENV_NAME, escaped, hasControl, joinWords, splitWords, validAgentName } from '../agents/words';
import { ErrorDetails, ErrorLine, plainError, rawError } from '../../errors';
import { AcpLogin } from './acpSignIn';
import { validName } from './sections';

export type T = (key: Key, args?: Record<string, string | number>) => string;
const message = (e: unknown) => rawError(e);
const same = (a: AcpEntry, b: AcpEntry) => a.name === b.name && a.command === b.command && JSON.stringify(a.args) === JSON.stringify(b.args) && JSON.stringify(a.env) === JSON.stringify(b.env);
const composing = (e: KeyboardEvent) => e.nativeEvent.isComposing || e.keyCode === 229;

/** Brand vector mark for Claude, Codex and Antigravity; monochrome monogram tile for other entries (two letters where one would repeat). */
const MONOGRAM: Record<string, string> = { cursor: 'Cu', grok: 'Gk', hermes: 'He' };
export const Mark = ({ name, service, size = 'sm' }: { name: string; service?: boolean; size?: 'sm' | 'lg' }) => {
  const logoSize = size === 'lg' ? 16 : 14;
  const key = name.toLowerCase();
  const logo = service
    ? null
    : key === 'claude' || key === 'codex'
      ? <AgentLogo kind={key} size={logoSize} />
      : key === 'antigravity'
        ? <AgentLogo kind="acp" name={key} size={logoSize} />
        : null;
  return (
    <span className={`prv-mark${size === 'lg' ? ' lg' : ''}`} aria-hidden="true">
      {service ? (
        <svg className="mg-key" viewBox="0 0 16 16">
          <circle cx="5.5" cy="10.5" r="3" />
          <path d="M7.7 8.3 13.5 2.5M11 5l2 2" />
        </svg>
      ) : (
        (logo ?? MONOGRAM[name] ?? name.slice(0, 1).toUpperCase())
      )}
    </span>
  );
};
export const Chip = ({ word, tone = '' }: { word: string; tone?: '' | 'ok' | 'warn' | 'bad' | 'plain' | 'off' | 'run' }) => (
  <span className={`pchip${tone ? ` ${tone}` : ''}`} data-running={tone === 'run' ? '' : undefined}>
    {word}
  </span>
);
export const Ln = ({ k, children, sp, id, reset }: { k: ReactNode; children: ReactNode; sp?: boolean; id?: string; reset?: ReactNode }) => (
  <div className={`prv-ln${sp ? ' sp' : ''}`}>
    <span className="prv-k">
      <span id={id}>{k}</span>
      {reset}
    </span>
    <span className="prv-v">{children}</span>
  </div>
);

/** The ACP agent whose card is always shown, first among the ACP cards, also before it is added: it has no tile. */
export const PINNED_ACP = 'antigravity';
/** The short curated list (known.toml): any other ACP agent is added with the Custom command form. */
export const AGENT_TILES = ['cursor', 'hermes', 'grok'];
export const KEY_TILES = ['openrouter'];

/** The how-to is one true sentence: the core imports no shell environment (main.rs `core_command`; `login_path` only feeds the
 *  CLI install hint) and keeps the environment it started with, so the variable needs launchd and a full quit. */
export function MissingVars({ t, names, primary }: { t: T; names: string[]; primary?: boolean }) {
  const [open, setOpen] = useState(false);
  if (!names.length) return null;
  return (
    <div className="fx-wrap">
      <div className="prv-fx" data-field="env-missing">
        <span className="prv-tx">
          {names.map((n) => (
            <span key={n}>
              <code className="mono">{n}</code> {t('providers.missing')}{' '}
            </span>
          ))}
        </span>
        <button type="button" className={`btn${primary ? ' p' : ''}`} aria-expanded={open} onClick={() => setOpen(!open)}>
          {t('providers.howTo')}
        </button>
      </div>
      {open && (
        <p className="howto" data-field="env-howto">
          {t('providers.howToLine', { name: names[0], quit: t('settings.lifetime.quit') })}
        </p>
      )}
    </div>
  );
}

export const missingOf = (names: string[], set?: Record<string, boolean>) => names.filter((n) => set?.[n] === false);

const formatUsd = (microUsd: number) => `$${(microUsd / 1_000_000).toFixed(2)}`;

const capMicroUsd = (cap: OpenrouterOverflowCap): number | null => (cap.mode === 'off' ? null : cap.micro_usd);

/** Native OpenRouter provider card: 1-click OAuth PKCE connect/disconnect, live credits & key-limit line,
 *  harness selector (Claude Code / Codex / Hermes), and pre-authorized overflow cap (Off / $ per run / $ per day). */
export function OpenRouterCard({
  t,
  core,
  onClose,
}: {
  t: T;
  core: CoreClient;
  onClose?: () => void;
}) {
  const [status, setStatus] = useState<OpenrouterStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [details, setDetails] = useState('');
  const [auth, setAuth] = useState<{ attemptId: string; url: string; phase: OpenrouterAuthPhase } | null>(null);
  const [capMode, setCapMode] = useState<'off' | 'per_run' | 'per_day'>('off');
  const [limits, saveLimits, limitError, , limitsReady] = useCoreFeature<{
    enabled: boolean; per_run_micro_usd: number; per_day_micro_usd: number; harness?: OpenrouterHarness;
  }>('team.overflow', { enabled: false, per_run_micro_usd: 0, per_day_micro_usd: 0 }, core);
  const [run, setRun] = useState('');
  const [day, setDay] = useState('');
  useEffect(() => {
    if (!limitsReady) return;
    const enabled = limits.enabled && limits.per_run_micro_usd > 0 && limits.per_day_micro_usd > 0;
    setCapMode(enabled ? (status?.overflow_cap.mode === 'per_day' ? 'per_day' : 'per_run') : 'off');
    setRun(enabled ? String(limits.per_run_micro_usd / 1_000_000) : '');
    setDay(enabled ? String(limits.per_day_micro_usd / 1_000_000) : '');
  }, [limitsReady, limits, status?.overflow_cap.mode]);
  const mounted = useRef(true);
  const pollTimer = useRef<ReturnType<typeof setTimeout>>(undefined);

  const fail = (e: unknown) => {
    setError(plainError(t, e));
    setDetails(message(e));
  };

  const applyStatus = useCallback((next: OpenrouterStatus) => {
    setStatus(next);
  }, []);

  const loadStatus = useCallback(
    async (refresh: boolean) => {
      setLoading(true);
      setError('');
      setDetails('');
      try {
        const res = await core.openrouterStatus(refresh);
        if (mounted.current) applyStatus(res.status);
      } catch (e) {
        if (mounted.current) fail(e);
      } finally {
        if (mounted.current) setLoading(false);
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [core, applyStatus],
  );

  useEffect(() => {
    mounted.current = true;
    void loadStatus(false);
    return () => {
      mounted.current = false;
      clearTimeout(pollTimer.current);
    };
  }, [loadStatus]);

  const pollConnect = useCallback(
    async (attemptId: string, url: string) => {
      try {
        const res = await core.openrouterConnectState(attemptId);
        if (!mounted.current) return;
        if (res.phase === 'waiting' || res.phase === 'exchanging') {
          setAuth({ attemptId, url, phase: res.phase });
          pollTimer.current = setTimeout(() => void pollConnect(attemptId, url), 500);
          return;
        }
        setAuth(null);
        if (res.phase === 'connected') {
          await loadStatus(true);
        } else if (res.phase === 'failed' || res.phase === 'timed_out') {
          fail(res.error ?? 'OpenRouter sign-in timed out');
        }
      } catch (e) {
        if (!mounted.current) return;
        setAuth(null);
        fail(e);
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [core, loadStatus],
  );

  const connect = async () => {
    if (busy) return;
    setBusy(true);
    setError('');
    setDetails('');
    try {
      const cap = status ? capMicroUsd(status.overflow_cap) : null;
      const res = await core.openrouterConnect(cap ?? undefined);
      if (!mounted.current) return;
      setAuth({ attemptId: res.attempt_id, url: res.auth_url, phase: 'waiting' });
      void openExternal(res.auth_url);
      pollTimer.current = setTimeout(() => void pollConnect(res.attempt_id, res.auth_url), 500);
    } catch (e) {
      if (mounted.current) fail(e);
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  const cancelConnect = async () => {
    if (!auth) return;
    clearTimeout(pollTimer.current);
    const id = auth.attemptId;
    setAuth(null);
    await core.openrouterConnectCancel(id).catch(() => {});
  };

  const disconnect = async () => {
    if (busy) return;
    setBusy(true);
    setError('');
    setDetails('');
    try {
      const res = await core.openrouterDisconnect();
      if (mounted.current) applyStatus(res.status);
    } catch (e) {
      if (mounted.current) fail(e);
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  const selectHarness = async (harness: OpenrouterHarness) => {
    if (busy) return;
    setBusy(true);
    setError('');
    setDetails('');
    try {
      const res = await core.openrouterConfigure({ harness });
      if (limits.enabled) await saveLimits({ ...limits, harness });
      if (mounted.current) applyStatus(res.status);
    } catch (e) {
      if (mounted.current) fail(e);
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  const dollars = (amount: string) => /^\d+(?:\.\d{1,6})?$/.test(amount) ? Math.round(Number(amount) * 1_000_000) : 0;
  const perRun = dollars(run);
  const perDay = dollars(day);
  const valid = [perRun, perDay].every((v) => Number.isSafeInteger(v) && v > 0) && perRun <= perDay;
  const saveCap = async (mode: 'off' | 'per_run' | 'per_day') => {
    if (busy || !limitsReady || (mode !== 'off' && !valid)) return;
    setBusy(true);
    setError('');
    setDetails('');
    try {
      if (mode === 'off' && !(await saveLimits({ ...limits, enabled: false }))) return;
      const overflow_cap: OpenrouterOverflowCap = mode === 'off' ? { mode } : { mode, micro_usd: mode === 'per_run' ? perRun : perDay };
      const res = await core.openrouterConfigure({ overflow_cap });
      if (mode !== 'off') {
        await saveLimits({
          ...limits, enabled: true, harness: limits.enabled ? limits.harness ?? 'claude' : res.status.harness,
          per_run_micro_usd: perRun, per_day_micro_usd: perDay,
        });
      }
      if (mounted.current) applyStatus(res.status);
    } catch (e) {
      if (mounted.current) fail(e);
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  const connected = !!status?.connected;
  const configuredCap = status ? capMicroUsd(status.overflow_cap) : null;
  const keyLimitLine = (() => {
    if (!status?.connected) return null;
    if (status.key_limit_micro_usd == null) return t('providers.openrouter.keyLimitNone');
    const limit = formatUsd(status.key_limit_micro_usd);
    if (configuredCap !== null && configuredCap === status.key_limit_micro_usd) {
      return t('providers.openrouter.keyLimitMatches', { limit });
    }
    const remaining = formatUsd(status.key_limit_remaining_micro_usd ?? status.key_limit_micro_usd);
    return t('providers.openrouter.keyLimitSet', { limit, remaining });
  })();

  const harnesses: [OpenrouterHarness, Key][] = [
    ['claude', 'providers.openrouter.harnessClaude'],
    ['codex', 'providers.openrouter.harnessCodex'],
    ['hermes', 'providers.openrouter.harnessHermes'],
  ];

  return (
    <div className="prv-exp f" role="group" aria-label="OpenRouter" data-openrouter-card="">
      <p className="prv-note">{t('providers.openrouter.subtitle')}</p>

      <Ln k="OpenRouter">
        <span data-field="openrouter-status">
          {auth ? (
            <Chip
              word={t(auth.phase === 'exchanging' ? 'providers.openrouter.exchanging' : 'providers.openrouter.signingIn')}
              tone="run"
            />
          ) : connected ? (
            <Chip word={t('providers.openrouter.connected')} tone="ok" />
          ) : (
            <Chip word={t('providers.openrouter.notConnected')} />
          )}
        </span>
        <span className="prv-end">
          {auth ? (
            <>
              <button type="button" className="btn" onClick={() => void openExternal(auth.url)}>
                {t('providers.openrouter.openBrowser')}
              </button>
              <button type="button" className="btn" onClick={() => void cancelConnect()}>
                {t('providers.cancel')}
              </button>
            </>
          ) : connected ? (
            <>
              <button
                type="button"
                className="btn"
                disabled={loading || busy}
                onClick={() => void loadStatus(true)}
              >
                {t('providers.openrouter.refresh')}
              </button>
              <button
                type="button"
                className="btn"
                disabled={busy}
                onClick={() => void disconnect()}
              >
                {t('providers.openrouter.disconnect')}
              </button>
            </>
          ) : (
            <button
              type="button"
              className="btn p"
              disabled={busy}
              aria-busy={busy}
              onClick={() => void connect()}
            >
              {t('providers.openrouter.signIn')}
            </button>
          )}
        </span>
      </Ln>

      {connected && (
        <Ln k={t('providers.openrouter.credits')} sp>
          <span data-field="openrouter-credits">
            {status?.fresh &&
            status.credits_remaining_micro_usd !== undefined &&
            status.credits_total_micro_usd !== undefined
              ? t('providers.openrouter.creditsBalance', {
                  remaining: formatUsd(status.credits_remaining_micro_usd),
                  total: formatUsd(status.credits_total_micro_usd),
                })
              : t('providers.openrouter.creditsUnverified')}
          </span>
        </Ln>
      )}
      {keyLimitLine && (
        <p className="prv-note" data-field="openrouter-key-limit">
          {keyLimitLine}
        </p>
      )}
      {status?.credits_error && (
        <ErrorLine t={t} error={status.credits_error} className="prv-note bad" field="openrouter-credits-error" />
      )}

      <Ln k={t('providers.openrouter.harness')} sp>
        <div role="radiogroup" aria-label={t('providers.openrouter.harness')} className="acts2">
          {harnesses.map(([id, labelKey]) => {
            const active = (limits.enabled ? limits.harness ?? 'claude' : status?.harness ?? 'claude') === id;
            const unavailable = id === 'hermes' && status !== null && !status.hermes_installed;
            return (
              <button
                key={id}
                type="button"
                role="radio"
                aria-checked={active}
                className={`btn${active ? ' p' : ''}`}
                disabled={busy || !limitsReady || unavailable}
                onClick={() => void selectHarness(id)}
              >
                {t(labelKey)}
              </button>
            );
          })}
        </div>
      </Ln>
      {status !== null && !status.hermes_installed && (
        <p className="prv-note">{t('providers.openrouter.hermesMissing')}</p>
      )}

      <Ln k={t('providers.openrouter.overflowCap')} sp>
        <div role="radiogroup" aria-label={t('providers.openrouter.overflowCap')} className="acts2">
          {(
            [
              ['off', 'providers.openrouter.capOff'],
              ['per_run', 'providers.openrouter.capPerRun'],
              ['per_day', 'providers.openrouter.capPerDay'],
            ] as const
          ).map(([mode, labelKey]) => {
            const active = capMode === mode;
            return (
              <button
                key={mode}
                type="button"
                role="radio"
                aria-checked={active}
                className={`btn${active ? ' p' : ''}`}
                disabled={busy || !limitsReady}
                onClick={() => {
                  setCapMode(mode);
                  if (mode === 'off') void saveCap('off');
                }}
              >
                {t(labelKey)}
              </button>
            );
          })}
        </div>
      </Ln>

      {capMode !== 'off' && <>
        <Ln k={<label htmlFor="or-run">{t('providers.openrouter.capPerRun')}</label>}>
          <input {...PLAIN} id="or-run" className="prv-inp mono" type="number" min="0" step="0.01" value={run} onChange={(e) => setRun(e.target.value)} />
        </Ln>
        <Ln k={<label htmlFor="or-day">{t('providers.openrouter.capPerDay')}</label>}>
          <input {...PLAIN} id="or-day" className="prv-inp mono" type="number" min="0" step="0.01" value={day} onChange={(e) => setDay(e.target.value)} />
          <button type="button" className="btn p" disabled={busy || !limitsReady || !valid} onClick={() => void saveCap(capMode)}>
            {t('providers.openrouter.capSave')}
          </button>
        </Ln>
      </>}
      <ErrorLine t={t} error={limitError} />
      <p className="prv-note">{t('providers.openrouter.capNote')}</p>

      {error && (
        <div role="alert" className="prv-note bad" data-field="error">
          {error}
          <ErrorDetails t={t} details={details} />
        </div>
      )}

      {onClose && (
        <div className="acts2">
          <button type="button" className="btn" onClick={onClose}>
            {t('providers.cancel')}
          </button>
        </div>
      )}
    </div>
  );
}

/** `row` null is 직접 입력. An approved row is edited here and any
 *  change is added, checked and approved again; a row awaiting approval is shown as the file holds it and runs only on a click. */
export function ProviderForm(props: { t: T; core: CoreClient; row: AcpRow | null; taken: string[]; onClose: () => void; onApproved: (view: AgentView) => void }) {
  if (props.row?.name === 'openrouter' && props.row.state == null) {
    return <OpenRouterCard t={props.t} core={props.core} onClose={props.onClose} />;
  }
  return <AcpProviderForm {...props} />;
}

function AcpProviderForm({ t, core, row, taken, onClose, onApproved }: { t: T; core: CoreClient; row: AcpRow | null; taken: string[]; onClose: () => void; onApproved: (view: AgentView) => void }) {
  const review = row?.state != null && row.state !== 'approved';
  const preset = row?.state == null && !!row;
  const label = row?.label ?? t('providers.custom');
  const [name, setName] = useState(row?.name ?? '');
  const [display, setDisplay] = useState(row?.label ?? '');
  const [line, setLine] = useState(() => (row ? joinWords([row.found_path && !row.command.includes('/') ? row.found_path : row.command, ...row.args]) : ''));
  const [env, setEnv] = useState<string[]>(row?.env ?? []);
  const [envText, setEnvText] = useState('');
  const [envError, setEnvError] = useState('');
  const [check, setCheck] = useState<AcpCheck | null>(null);
  const [running, setRunning] = useState(false);
  const [error, setError] = useState('');
  const [details, setDetails] = useState(''); // ticket 476: a failure's raw reason, under Details
  const fail = (e: unknown) => (setError(plainError(t, e)), setDetails(message(e)));
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const box = useRef<HTMLTextAreaElement>(null);
  const root = useRef<HTMLDivElement>(null);

  const words = review ? null : splitWords(line);
  // Emptied, it is removed; left as the tool's own name, none is stored.
  const shownName = display.trim();
  const named = shownName && (shownName !== row?.label || row?.display) ? { display: shownName } : {};
  const entry: AcpEntry | null = review ? { name: row.name, command: row.command, args: row.args, env: row.env } : words?.length ? { name, command: words[0], args: words.slice(1), env, ...named } : null;
  const problem = (() => {
    if (review) return '';
    if (shownName && !validName(shownName)) return t('providersFailed.displayRule');
    if (words === null) return t('agents.sheet.unclosed');
    if (!row && taken.includes(name)) return t('providers.nameTaken');
    if (!words.length) return '';
    if (!words[0].startsWith('/')) return t('agents.sheet.fullPath');
    if (words.some(hasControl)) return t('agents.sheet.control');
    if (!validAgentName(name)) return name ? t('agents.sheet.nameRule') : '';
    return '';
  })();
  const ready = !!entry && !problem && validAgentName(entry.name);
  // The display name is left out: it is no part of what a check runs or an approval covers.
  const key = ready ? JSON.stringify({ ...entry, display: undefined }) : '';
  const nameOnly = ready && row?.state === 'approved' && same(entry, { ...row, display: undefined }) && (entry.display ?? '') !== (row.display ?? '');
  const seq = useRef(0);
  const run = useCallback(
    async (e: AcpEntry, confirmed: boolean) => {
      const id = ++seq.current;
      setRunning(true);
      for (let tries = 0; ; tries++) {
        try {
          const r = await core.acpCheck(e, confirmed);
          if (id !== seq.current) return;
          setCheck(r);
          break;
        } catch (err) {
          // The core runs one check at a time.
          if (/a check is running/.test(message(err)) && tries < 10 && id === seq.current) {
            await new Promise((r) => setTimeout(r, 700));
            continue;
          }
          if (id !== seq.current) return;
          setCheck({ found_path: null, version: null, acp_v1_ms: null, capabilities: [], signed_in: null, error: message(err) });
          break;
        }
      }
      if (id === seq.current) setRunning(false);
    },
    [core],
  );
  // A change drops the old result. A check runs only on the owner's click: nothing typed, unread or merely first on the PATH
  // (Cursor's command is the generic name `agent`) runs by itself.
  useEffect(() => {
    seq.current++;
    setCheck(null);
    setRunning(false);
  }, [key]);
  useEffect(() => {
    root.current?.scrollIntoView?.({ block: 'nearest' });
    if (!preset) root.current?.querySelector<HTMLElement>('input:not([readonly]), textarea:not([readonly])')?.focus();
  }, [preset]);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${el.scrollHeight + 2}px`;
  });

  /** A name is uppercase letters, digits and `_`. Anything else may be the key itself: refused, cleared, not repeated. */
  const addEnv = () => {
    const n = envText.trim();
    if (!n) return;
    setEnvText('');
    if (!ENV_NAME.test(n) || n.length > 128) return setEnvError(t('agents.sheet.envRule'));
    if (!env.includes(n)) setEnv([...env, n]);
    setEnvError('');
  };
  const approve = async () => {
    if (!entry || !ready || busy) return;
    const shown: AcpEntry = { ...entry, args: [...entry.args], env: [...entry.env] };
    setBusy(true);
    setError('');
    setDetails('');
    try {
      const view = review ? await core.acpStatus(shown.name) : await core.acpAdd(shown);
      if (!same(view.entry, shown)) return setError(t('agents.sheet.changed'));
      if (view.refused) return fail(view.refused);
      onApproved(await core.acpGrant(view.name, view.hash));
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };
  /** Only the display name changed: stored as it is, with no check and no new approval (the hash does not cover it). */
  const saveName = async () => {
    if (!entry || busy) return;
    setBusy(true);
    setError('');
    setDetails('');
    try {
      onApproved(await core.acpAdd(entry));
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };
  const login = async () => {
    setError('');
    setDetails('');
    setNote('');
    try {
      const sessions = ((await core.request({ op: 'snapshot' })) as { sessions: { project: string; attention: { last_activity: number } }[] }).sessions;
      const project = [...sessions].sort((a, b) => b.attention.last_activity - a.attention.last_activity)[0]?.project;
      if (!project) return setError(t('agents.sheet.startFirst'));
      if (!entry) return;
      const { session } = await core.acpLogin(entry.name, project);
      setNote(t('agents.sheet.loginOpened', { tab: session.label }));
    } catch (e) {
      if (/approve the agent first/.test(message(e))) setError(t('agents.sheet.approveFirst'));
      else fail(e);
    }
  };

  const done = !!check && !running;
  const spoke = done && !!check.found_path && check.acp_v1_ms !== null;
  const missing = done ? missingOf(entry?.env ?? [], check.env_set) : [];
  const refused = row?.refused ?? null;
  const signedOut = done && check.signed_in === false;
  // The check has to have run and spoken ACP; a missing variable or sign-in is shown, and the row keeps saying so once added.
  const canApprove = spoke && !refused && ready && !busy && !nameOnly;
  const commandLine = review && entry ? escaped(joinWords([entry.command, ...entry.args])) : line;
  const version = (check?.version ?? '').trim();
  return (
    <div
      ref={root}
      className="prv-exp f"
      role="group"
      aria-label={label}
      onKeyDown={(e) => {
        if (e.key === 'Escape' && !composing(e)) {
          e.preventDefault();
          e.stopPropagation();
          onClose();
        }
      }}
    >
      {row?.state === 'changed' && (
        <p role="status" className="prv-note">
          {t('agents.sheet.changedSince')}
        </p>
      )}
      <Ln k={<label htmlFor="pv-name">{t('providers.name')}</label>}>
        <input {...PLAIN} id="pv-name" className="prv-inp mono w" value={name} readOnly={!!row} autoComplete="off" spellCheck={false} onChange={(e) => setName(e.target.value)} />
      </Ln>
      <Ln k={<label htmlFor="pv-display">{t('providersFailed.displayName')}</label>}>
        <input {...PLAIN} id="pv-display" className="prv-inp w" value={display} readOnly={review} autoComplete="off" spellCheck={false} onChange={(e) => setDisplay(e.target.value)} />
      </Ln>
      <Ln k={<label htmlFor="pv-command">{t('providers.command')}</label>}>
        <textarea {...PLAIN}
          id="pv-command"
          ref={box}
          className="prv-inp mono w"
          rows={1}
          value={commandLine}
          readOnly={review}
          spellCheck={false}
          autoComplete="off"
          onKeyDown={(e) => e.key === 'Enter' && !composing(e) && e.preventDefault()}
          onChange={(e) => setLine(e.target.value.replace(/[\r\n]+/g, ' '))}
        />
      </Ln>
      <Ln k={t('providers.envNames')}>
        {env.map((n) => (
          <span key={n} className="prv-tag">
            {n}
            {!review && (
              <button type="button" aria-label={t('agents.sheet.remove', { name: n })} onClick={() => setEnv(env.filter((x) => x !== n))}>
                ×
              </button>
            )}
          </span>
        ))}
        {!review && (
          <input {...PLAIN}
            className="prv-inp mono envin"
            aria-label={t('providers.envNames')}
            placeholder={t('providers.envAdd')}
            value={envText}
            autoComplete="off"
            spellCheck={false}
            onChange={(e) => (setEnvText(e.target.value), setEnvError(''))}
            onBlur={addEnv}
            onKeyDown={(e) => {
              if ((e.key === 'Enter' || e.key === ',') && !composing(e)) (e.preventDefault(), addEnv());
            }}
          />
        )}
      </Ln>
      <div className="prv-note">{t('providers.envNote')}</div>
      {envError && (
        <p role="alert" className="prv-note bad" data-field="env-error">
          {envError}
        </p>
      )}
      <Ln k={t('providers.result')} sp>
        <span data-field="check-result">
          {running ? <Chip word={t('agents.sheet.testing')} /> : !check ? <Chip word={t('providers.unchecked')} /> : !spoke ? <Chip word={t('providers.failed')} tone="bad" /> : missing.length ? <Chip word={t('providers.varMissing')} tone="warn" /> : signedOut ? <Chip word={t('providers.needsLogin')} tone="warn" /> : <Chip word={t('providers.passed')} tone="ok" />}
        </span>
        {spoke && <small>{`${version ? `${version} · ` : ''}ACP v1`}</small>}
        <span className="prv-end">
          {signedOut && (
            <button type="button" className="btn" onClick={() => void login()}>
              {t('agents.sheet.loginTab')}
            </button>
          )}
          <button type="button" className="btn" disabled={running || !ready} onClick={() => entry && ready && void run(entry, review)}>
            {t(check ? 'providers.checkAgain' : 'providers.check')}
          </button>
        </span>
      </Ln>
      {/* The agent program's own output: never matched to a sentence about Nunchiro. */}
      {done && <ErrorLine t={t} error={check.error} className="prv-note" field="check-error" foreign />}
      <MissingVars t={t} names={missing} />
      {problem && (
        <p role="alert" className="prv-note bad" data-field="entry-problem">
          {problem}
        </p>
      )}
      {refused && (
        <p role="alert" className="prv-note bad" data-field="refused">
          {refused}
        </p>
      )}
      {note && (
        <p role="status" className="prv-note">
          {note}
        </p>
      )}
      {error && (
        <div role="alert" className="prv-note bad" data-field="error">
          {error}
          <ErrorDetails t={t} details={details} />
        </div>
      )}
      <div className="acts2">
        {nameOnly && (
          <button type="button" className="btn p" aria-busy={busy} onClick={() => void saveName()}>
            {t('providersFailed.save')}
          </button>
        )}
        {canApprove && (
          <button type="button" className={nameOnly ? 'btn' : 'btn p'} aria-busy={busy} onClick={() => void approve()}>
            {t('providers.approve')}
          </button>
        )}
        <button type="button" className="btn" onClick={onClose}>
          {t('providers.cancel')}
        </button>
      </div>
      {row && <AcpLogin t={t} core={core} row={row} />}
    </div>
  );
}

export const Chevron = ({ open, label, onClick }: { open: boolean; label: string; onClick: () => void }) => (
  <button type="button" className={`prv-chv${open ? ' up' : ''}`} aria-expanded={open} aria-label={label} onClick={onClick}>
    <Icon name="chevron-down" size={12} />
  </button>
);
