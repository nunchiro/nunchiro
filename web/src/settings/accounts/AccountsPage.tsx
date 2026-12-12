// Settings · Providers (PR 1A Commit 6, §4.10): New sessions card + fixed-height Agents split card
// (left listbox of agents + "+ Add agent", right detail pane with Accounts, Models, Version, Limit resets / ACP sections,
// and searchable Agent catalogue) + slim agents.toml footer.
// "Your own" is the agent's own config, always first and never removable; each added account has its own config folder,
// signed in through the agent's own login in a headless browser flow or a visible terminal tab.
import { PLAIN } from '../../plainText';
import { ErrorLine, rawError } from '../../errors';
import { useCallback, useEffect, useRef, useState, type KeyboardEvent } from 'react';
import {
  accountName,
  type Account,
  type AccountAgent,
  type AccountUsage,
  type AcpRow,
  type AcpTurn,
  type CommandView,
  type CoreClient,
  type SignInState,
  type TerminalAgent,
} from '../../api';
import type { Key } from '../../i18n';
import { copyText } from '../../terminal/clipboard';
import { ACCOUNTS_CHANGED, isAccountTab } from '../../tree';
import type { Session } from '../../types';
import type { WithLog } from '../../picker/Picker';
import { useMarkProviderReady } from '../onboarding/progress';
import { DEFAULT_AGENT } from '../onboarding/state';
import { useScope } from '../shell/scope';
import { PINNED_ACP } from './providers';
import { blockers, quoted, runningOn, shownSigned, usageAsk, type AgentPermissions } from './sections';
import { renameAccount } from './rename';
import { AGENTS_OFF, legacyChoice, NEW_DEFAULTS, type AgentCli } from '../agents/newDefaults';
import { useFeatureSetting } from '../useFeatureSetting';
import { checkOnOpen, checkOwn, getOwnChecks, LOCAL_SCOPE, ownLogin, sessionEnded, useOwnChecks, withOwnChecks } from './ownCheck';
import { NewSessionsCard, defaultAgentSummary } from './defaults';
import type { AddForm } from './rows';
import { ADD_ID, ProviderSplit } from './ProviderSplit';
import { PageSummary } from '../shell/PageActions';
import { reveal } from '../../files/open';
import { inApp } from '../lifetime/tauri';
import '../agents/agents.css';
import './accounts.css';

const AGENTS: [AccountAgent, string][] = [
  ['claude', 'Claude'],
  ['codex', 'Codex'],
];
type T = (key: Key, args?: Record<string, string | number>) => string;
// shortcut: refreshes on a timer and on window focus, not on the login tab's exit; a push from the core would end
// the polling once sessions carry their account (V2-2b).
const REFRESH_MS = 60_000;

/** 1234 reads `1.2k`, 3400000 `3.4M`: three significant figures at most, never a percentage. */
export function tokens(n: number) {
  const short = (v: number, unit: string) => `${v < 10 ? v.toFixed(1).replace(/\.0$/, '') : Math.round(v)}${unit}`;
  if (n < 1000) return String(n);
  return n < 999_500 ? short(n / 1e3, 'k') : n < 1e9 ? short(n / 1e6, 'M') : short(n / 1e9, 'B');
}
/** The confirm's loss line, with the count the core gave (V2-6: named, not undoable). */
export const lossLine = (t: T, n: number) => t(n === 1 ? 'settings.accounts.loss.one' : 'settings.accounts.loss.other', { n });
/** V2-2d: an account remove in progress: the confirm, the logout tab running, or logout's leftovers to confirm.
 * Ticket 178: `blocked` is a refusal whose only blockers are the account's own `tabs`. */
type Removal = { account: Account; sessions: number; phase: 'confirm' | 'logout' | 'leftovers' | 'blocked'; code?: number | null; tabs?: Session[] };
type RemoveStep = 'check' | 'logout' | 'move' | 'login';
const message = (e: unknown) => rawError(e);
/** Ticket 178 finding 20: a browser sign-in in progress; `state` is the core's, `error` a refused start. */
type SignIn = { agent: AccountAgent; label: string; id?: string; attempt?: string; state?: SignInState; error?: string };
/** Ticket 378: the attempt in progress (no link, state or code), kept while Settings shows another page; cleared on every end. */
const heldSignIn: { s: SignIn | null } = { s: null };
const FAIL: Record<NonNullable<SignInState['reason']>, Key> = {
  code_rejected: 'settings.accounts.fail.codeRejected',
  exited: 'settings.accounts.fail.exited',
  no_link: 'settings.accounts.fail.noLink',
  bad_link: 'settings.accounts.fail.badLink',
  timed_out: 'settings.accounts.fail.timedOut',
  not_signed_in: 'settings.accounts.fail.notSignedIn',
  start_failed: 'settings.accounts.fail.startFailed',
  unknown: 'settings.accounts.fail.unknown',
  not_saved: 'settings.accounts.fail.notSaved',
};
const SIGNIN_POLL_MS = 500;
/** This account's own Login or Logout tab: the tree's `isAccountTab` shape, in this folder, by this account's name. */
export const ownTab = (s: Session, a: Account) => isAccountTab(s) && s.project === a.folder && (s.label === `Login: ${a.label}` || s.label === `Logout: ${a.label}`);
// A refused read is retried this soon: the window runs at most 4 off-loop requests at once (http MAX_JOBS), so a read
// that lands while the sign-in probes or other pages hold them is refused, and the columns stayed "—" until the next minute.
const RETRY_MS = 2_000;
const RETRIES = 5;
/** The row another surface (a problem card's "Fix command", first run) asked to open; the page takes it when it opens. */
export const accountsAsk = { row: '' };
export { usageAsk };
// ponytail: module-level because the login tab sits behind this overlay, so the page is usually closed when the tab ends;
// lost on a window reload, when a push from the core about the login tab's outcome would replace it.
/** `agent:id` of accounts whose terminal login tab ended without a sign-in. */
const loginEnded = new Set<string>();
const accountKey = (a: Account) => `${a.agent}:${a.id}`;
/** Which agent detail a search hit or palette jump selects, by field key (FIELDS). */
const CARD_OF: Record<string, string> = { 'usage.codex_resets': 'codex', 'usage.codex_reset_agent': 'codex' };
const jumped: { last: object | null } = { last: null };
const dirOf = (p: string) => p.replace(/\/[^/]*$/, '') || '/';

export function AccountsPage({
  t,
  core,
  onViewUsage,
  open: asked,
  focus,
  projects,
  onHooks,
  onOpenPage: _onOpenPage,
  live,
}: {
  t: T;
  core: CoreClient;
  /** The window's live sessions (PageContext.sessions): what proves a sign-in, read at once and not at the page's next poll. */
  live?: Session[];
  onViewUsage: (agent: AccountAgent, id: string) => void;
  /** An agent's detail to select (the AGENTS event, `openAgents(name)`); `n` repeats it. */
  open?: { name: string; n: number } | null;
  /** A search hit or palette jump on this page: a field inside a detail pane selects that agent first. */
  focus?: { key: string; n: number } | null;
  /** Ticket 518: the window's project list; a stored override for any other path is a leftover and gets no tag. */
  projects?: string[];
  /** The custom-args hook chip: opens the hook switch wherever FIELDS holds it. */
  onHooks: () => void;
  /** Retained for SettingsView compatibility (unused since DefaultPicker removal). */
  onOpenPage?: (page: 'team' | 'assistants' | 'usage') => void;
}) {
  const [accounts, setAccounts] = useState<Account[] | null>(null);
  const [error, setError] = useState('');
  const [opened, setOpened] = useState('');
  const [terminal, setTerminal] = useState<TerminalAgent[] | null>(null);
  const [rows, setRows] = useState<AcpRow[]>([]);
  const [turns, setTurns] = useState<Record<string, AcpTurn>>({});
  const [checkedAt, setCheckedAt] = useState<string | null>(null);
  const [rechecking, setRechecking] = useState(false);
  const [now, setNow] = useState(Date.now);
  // Selected option in the split listbox: 'claude', 'codex', an ACP entry's name, or ADD_ID.
  const [selected, setSelected] = useState<string>(() => heldSignIn.s?.agent ?? 'claude');
  const [narrowDetail, setNarrowDetail] = useState(false);
  const [changing, setChanging] = useState('');
  const [removing, setRemoving] = useState('');
  const [form, setForm] = useState<AddForm>(null);
  const [, setEnded] = useState(0); // redraws when `loginEnded` changes
  const [agentsOff] = useFeatureSetting(AGENTS_OFF);
  const [defaultAgent] = useFeatureSetting(DEFAULT_AGENT);
  const { isRemote, machine: scopeMachine } = useScope();
  const scopeKey = isRemote ? scopeMachine : LOCAL_SCOPE;
  const [newDefaults] = useFeatureSetting(NEW_DEFAULTS);

  // Ticket 391: while an old stored permission is being moved into the core (features/new-session-defaults.tsx), the core's
  // value is about to change: wait and read it after the move, never showing the value from before it.
  const [perms, setPerms] = useState<AgentPermissions | null>(null);
  const [permLoadError, setPermLoadError] = useState<unknown>('');
  const movingPerms = !!legacyChoice(newDefaults);
  useEffect(() => {
    if (movingPerms) return;
    let live = true;
    (core.request({ op: 'agent_permission_get' }) as Promise<AgentPermissions>).then(
      (r) => {
        if (!live) return;
        setPerms(r);
        setPermLoadError('');
      },
      (e) => {
        if (live) setPermLoadError(e);
      },
    );
    return () => void (live = false);
  }, [core, movingPerms]);
  const setPermission = useCallback(
    async (agent: AgentCli | 'acp', choice: string, acpAgent?: string) => {
      const next = (await core.request({
        op: 'agent_permission_set',
        agent,
        choice,
        ...(acpAgent ? { acp_agent: acpAgent } : {}),
      })) as AgentPermissions;
      setPerms(next);
      setPermLoadError('');
    },
    [core],
  );

  /** Deep link from another surface: an unadded ACP entry opens its form in the catalogue; a pinned or approved one selects its detail. */
  const take = (acp: AcpRow[], name: string) => {
    read.current = true;
    if (!name) return;
    const row = acp.find((x) => x.name === name);
    if (row?.state == null && row?.acp && row.name !== PINNED_ACP) {
      setSelected(ADD_ID);
      setNarrowDetail(true);
      setForm({ row, id: row.name });
    } else {
      setSelected(name);
      setNarrowDetail(true);
      if (row?.state === 'approved') setChanging(name); // "Fix command": straight to its form
    }
  };

  const [file, setFile] = useState('');
  const [pathNote, setPathNote] = useState('');
  const [commands, setCommands] = useState<Partial<Record<AccountAgent, CommandView>>>({});
  const readAgents = useCallback(async () => {
    const r = await core.acpAgents();
    setFile(r.file);
    setTerminal(r.terminal);
    setRows(r.acp);
    setTurns(r.turns ?? {});
    setCheckedAt(new Date().toISOString());
    setNow(Date.now());
    return r;
  }, [core]);
  const recheckRows = useCallback(() => void readAgents().catch(() => {}), [readAgents]);

  // After the account list: the window runs at most 4 off-loop requests, and the listing runs every agent's --version, so
  // starting both at once starves the sign-in probes (an account then reads "unknown").
  const accountsRead = accounts !== null || error !== '';
  useEffect(() => {
    if (!accountsRead) return;
    // Round 2 (security review): a listing that lands after the page was left starts no probe.
    let cancelled = false;
    readAgents().then(
      (r) => {
        // Accounts probe 11-10: opening the page checks each found agent's "Your own" not known yet or older than a minute.
        if (!cancelled) checkOnOpen(core, r.terminal.filter((a) => a.found).map((a) => a.agent), scopeKey);
        setOpening(false);
        const queued = accountsAsk.row;
        accountsAsk.row = '';
        take(r.acp, queued);
      },
      (e) => (setOpening(false), setError(message(e))),
    );
    const age = setInterval(() => setNow(Date.now()), 30_000);
    return () => {
      cancelled = true;
      clearInterval(age);
    };
  }, [accountsRead, core, readAgents, scopeKey]);

  // Ticket 391: a later ask (the AGENTS event while the page is open) selects its agent; before the first read it waits.
  const read = useRef(false);
  useEffect(() => {
    if (!asked?.name) return;
    if (read.current) take(rows, asked.name);
    else accountsAsk.row = asked.name;
    // eslint-disable-next-line react-hooks/exhaustive-deps -- a new ask only
  }, [asked]);

  useEffect(() => {
    // Each jump once: Settings keeps its last one while the owner moves between pages.
    if (!focus || focus === jumped.last) return;
    jumped.last = focus;
    const card = CARD_OF[focus.key];
    if (card) {
      setChanging('');
      setRemoving('');
      setSelected(card);
      setNarrowDetail(true);
    }
  }, [focus]);

  // Check whether Claude's or Codex's command has arguments (shows the hooks-off chip inside the detail pane).
  useEffect(() => {
    if (isRemote) return;
    for (const agent of ['claude', 'codex'] as const) core.commandStatus(agent).then((view) => setCommands((c) => ({ ...c, [agent]: view })), () => {});
  }, [core, isRemote]);

  const [usage, setUsage] = useState<AccountUsage[] | null>(null);
  const [polled, setSessions] = useState<Session[]>([]);
  const allSessions = live ?? polled;
  const sessions = allSessions.filter((s) => (isRemote ? s.machine === scopeMachine : !s.machine));
  // Ticket 358: a just-started ACP agent reports its models after the page read the list; re-read when that happens.
  const acpReported = sessions.filter((s) => s.kind === 'acp' && (s as WithLog).model).map((s) => s.id).join();
  const reportedRead = useRef(acpReported);
  useEffect(() => {
    if (!accountsRead || acpReported === reportedRead.current) return;
    reportedRead.current = acpReported;
    readAgents().catch(() => {});
  }, [accountsRead, acpReported, readAgents]);

  const busy = useRef(false);
  const snapshot = useCallback(async () => {
    const { sessions } = (await core.request({ op: 'snapshot' })) as { sessions: Session[] };
    setSessions(sessions);
    return sessions;
  }, [core]);
  const refresh = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    try {
      if (!isRemote) void snapshot().catch(() => {});
      setAccounts(withOwnChecks((await core.accounts()).accounts, getOwnChecks(scopeKey)));
      setError('');
    } catch (e) {
      setError(rawError(e));
    } finally {
      busy.current = false;
    }
  }, [core, isRemote, scopeKey, snapshot]);

  // The totals read transcript files, so they have their own request: a slow count never holds the sign-in list.
  const counting = useRef(false);
  const retry = useRef<ReturnType<typeof setTimeout>>(undefined);
  const count = useCallback(
    async (tries = RETRIES) => {
      if (isRemote || counting.current) return;
      counting.current = true;
      clearTimeout(retry.current);
      try {
        setUsage((await core.accountUsage()).rows);
      } catch {
        if (tries > 0) retry.current = setTimeout(() => void count(tries - 1), RETRY_MS);
      } finally {
        counting.current = false;
      }
    },
    [core, isRemote],
  );
  useEffect(() => () => clearTimeout(retry.current), []);
  useEffect(() => {
    void refresh();
    void count();
    const tick = () => document.visibilityState === 'visible' && (void refresh(), void count());
    const timer = setInterval(tick, REFRESH_MS);
    window.addEventListener('focus', tick);
    return () => {
      clearInterval(timer);
      window.removeEventListener('focus', tick);
    };
  }, [refresh, count]);

  const checks = useOwnChecks(scopeKey);
  const [opening, setOpening] = useState(true);
  const checking = (agent: AccountAgent) => !!checks[agent]?.running || (opening && !checks[agent]?.done);
  const checked = (agent: AccountAgent) => !!checks[agent]?.done;
  const drawn = accounts && withOwnChecks(accounts, checks);
  useMarkProviderReady(
    !isRemote &&
      ((!!terminal && !!drawn && terminal.some((f) => f.found && drawn.some((a) => a.agent === f.agent && shownSigned(sessions, a) === 'yes'))) ||
        rows.some((r) => r.acp && r.found_path && r.source !== 'service' && r.state === 'approved')),
  );
  const [checkError, setCheckError] = useState<Partial<Record<AccountAgent, string>>>({});
  const check = async (agent: AccountAgent) => {
    setError('');
    setCheckError((m) => ({ ...m, [agent]: '' }));
    try {
      return (await checkOwn(core, agent, true, scopeKey)) ?? undefined;
    } catch (e) {
      const why = rawError(e);
      setError(why);
      setCheckError((m) => ({ ...m, [agent]: why }));
    }
  };

  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const recheck = async () => {
    setRechecking(true);
    setError('');
    try {
      const r = await readAgents();
      if (!mounted.current) return;
      await Promise.all(r.terminal.filter((a) => a.found).map((a) => check(a.agent)));
      void refresh();
    } catch (e) {
      setError(message(e));
    } finally {
      setRechecking(false);
    }
  };

  const add = async (agent: AccountAgent, name: string) => {
    setError('');
    try {
      const { account, session } = await core.addAccount(agent, name);
      setOpened(t('settings.accounts.loginOpened', { label: account.label, tab: session.label }));
      setAccounts((list) => list && [...list, account]);
      void refresh();
      void watchLogin(session.id, account);
      return true;
    } catch (e) {
      setError(rawError(e));
      return false;
    }
  };

  const watchLogin = async (tab: string, account: Account) => {
    await tabEnded(tab).catch(() => {});
    const nowAcc = (await core.accounts().catch(() => null))?.accounts.find((a) => a.agent === account.agent && a.id === account.id);
    if (nowAcc?.signed_in === 'yes' || !nowAcc) loginEnded.delete(accountKey(account));
    else loginEnded.add(accountKey(account));
    setEnded((n) => n + 1);
    void refresh();
  };

  const [signin, setSigninState] = useState<SignIn | null>(() => heldSignIn.s);
  const setSignin = (s: SignIn | null) => {
    heldSignIn.s = s?.attempt && !s.error && s.state?.phase !== 'failed' ? { agent: s.agent, label: s.label, id: s.id, attempt: s.attempt } : null;
    setSigninState(s);
  };
  const polling = useRef('');
  const poll = async (s: SignIn & { attempt: string }) => {
    const { agent, label, id, attempt } = s;
    polling.current = attempt;
    setSignin(s);
    try {
      while (polling.current === attempt && mounted.current) {
        const { state } = await core.signInState(attempt);
        if (polling.current !== attempt || !mounted.current) return;
        if (state.phase === 'signed_in' || state.phase === 'cancelled') {
          setSignin(null);
          setOpened(state.phase === 'cancelled' ? t('settings.accounts.signInCancelled') : t('settings.accounts.signedInDone', { label: state.account?.label ?? label }));
          void refresh();
          return;
        }
        setSignin({ agent, label, id, attempt, state });
        if (state.phase === 'failed') return void refresh();
        await new Promise((done) => setTimeout(done, SIGNIN_POLL_MS));
      }
    } catch (e) {
      setSignin({ agent, label, id, error: message(e) });
    }
  };
  useEffect(() => {
    const held = heldSignIn.s;
    if (held?.attempt) void poll({ ...held, attempt: held.attempt });
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const signIn = async (agent: AccountAgent, label: string, id?: string) => {
    setError('');
    setOpened('');
    if (id) loginEnded.delete(`${agent}:${id}`);
    setSignin({ agent, label, id });
    polling.current = '';
    try {
      const { attempt } = await core.signIn(agent, label, id);
      await poll({ agent, label, id, attempt });
    } catch (e) {
      setSignin({ agent, label, id, error: message(e) });
    }
  };
  const cancelSignIn = (s: SignIn) => {
    if (!s.attempt || s.state?.phase === 'failed') {
      polling.current = '';
      return setSignin(null);
    }
    core.signInCancel(s.attempt).catch((e) => setSignin({ ...s, error: message(e) }));
  };

  const [removal, setRemoval] = useState<Removal | null>(null);
  const step = (a: Account, step: RemoveStep, leftovers = false) => core.request({ op: 'account_remove', agent: a.agent, id: a.id, step, leftovers });
  const askRemove = async (account: Account) => {
    setError('');
    setOpened('');
    try {
      const { sessions } = (await step(account, 'check')) as { sessions: number };
      setRemoval({ account, sessions, phase: 'confirm' });
    } catch (e) {
      setRemoval(null);
      const blocking = blockers(await snapshot().catch(() => []), account);
      if (blocking.length && blocking.every((s) => ownTab(s, account))) setRemoval({ account, sessions: 0, phase: 'blocked', tabs: blocking });
      else setError(message(e));
    } finally {
      void count();
    }
  };
  const move = async (r: Removal, leftovers: boolean) => {
    const out = (await step(r.account, 'move', leftovers)) as { type: string; code?: number | null };
    if (out.type === 'account_leftovers') return setRemoval({ ...r, phase: 'leftovers', code: out.code ?? null });
    setRemoval(null);
    setOpened(t('settings.accounts.removed', { label: r.account.label }));
    setAccounts((list) => list && list.filter((a) => !(a.agent === r.account.agent && a.id === r.account.id)));
    void refresh();
    void count();
  };
  const logout = async (r: Removal) => {
    setError('');
    try {
      const { session } = (await step(r.account, 'logout')) as { session: Session };
      setRemoval({ ...r, phase: 'logout' });
      setOpened(t('settings.accounts.logoutOpened', { label: r.account.label, tab: session.label }));
      void snapshot().catch(() => {});
      for (;;) {
        await new Promise((done) => setTimeout(done, 500));
        if (!mounted.current) return;
        const { sessions } = (await core.request({ op: 'snapshot' })) as { sessions: Session[] };
        if (sessions.find((s) => s.id === session.id)?.state !== 'running') break;
      }
      await move(r, false);
    } catch (e) {
      setRemoval(null);
      setError(message(e));
    }
  };
  const closeAndRemove = async (r: Removal) => {
    setError('');
    try {
      for (const s of r.tabs ?? []) await core.request({ op: 'close', id: s.id });
      const { sessions } = (await step(r.account, 'check')) as { sessions: number };
      if (sessions) setRemoval({ account: r.account, sessions, phase: 'confirm' });
      else await logout({ account: r.account, sessions, phase: 'confirm' });
    } catch (e) {
      setRemoval(null);
      setError(message(e));
    }
  };
  const confirmLeftovers = async (r: Removal) => {
    setError('');
    try {
      await move(r, true);
    } catch (e) {
      setRemoval(null);
      setError(message(e));
    }
  };

  const pickDefault = async (agent: AccountAgent, id: string) => {
    setError('');
    try {
      await core.request({ op: 'quit_settings', patch: { features: { [`accounts.default.${agent}`]: id } } });
      setAccounts((list) => list && list.map((a) => (a.agent === agent ? { ...a, session_default: a.id === id } : a)));
      window.dispatchEvent(new Event(ACCOUNTS_CHANGED));
    } catch (e) {
      setError(message(e));
    }
  };

  const [signOut, setSignOut] = useState<{ account: Account; running: boolean } | null>(null);
  const tabEnded = (id: string) => sessionEnded(core, id);
  const runSignOut = async (account: Account) => {
    setError('');
    setSignOut({ account, running: true });
    try {
      const { session } = (await step(account, 'logout')) as { session: Session };
      await tabEnded(session.id);
      await core.request({ op: 'close', id: session.id });
      setOpened(t('accountCards.signedOutDone', { label: accountName(t, account) }));
      if (account.default) await check(account.agent);
      else void refresh();
    } catch (e) {
      setError(message(e));
    } finally {
      setSignOut(null);
    }
  };
  const ownSignIn = async (account: Account) => {
    setError('');
    try {
      await ownLogin(core, account);
      const after = await check(account.agent);
      if (after?.signed_in === 'yes') loginEnded.delete(accountKey(account));
      else loginEnded.add(accountKey(account));
      setEnded((n) => n + 1);
    } catch (e) {
      setError(message(e));
    }
  };
  const removeEntry = async (r: AcpRow) => {
    setError('');
    try {
      await core.request({ op: 'acp_agent_add', entry: { name: r.name, command: '', args: [], env: [] } });
      setSelected('claude');
      setRemoving('');
      await readAgents();
    } catch (e) {
      setError(message(e));
    }
  };
  const approved = (label: string, name?: string) => {
    setForm(null);
    setChanging('');
    if (name) setSelected(name);
    setOpened(t('agents.page.approvedNote', { label }));
    void readAgents().catch((e) => setError(message(e)));
  };

  const entries = rows.filter((r) => r.state != null);
  const listed = !opening;
  const locked = !!removal || !!signin || !!signOut;

  const openFile = () => {
    if (inApp() && file) void reveal(dirOf(file), file.split('/').pop()!).catch(() => setPathNote(t('settingsRef.noFile')));
  };

  const renderSheets = (agent: AccountAgent) => (
    <>
      {removal?.account.agent === agent && (
        <RemoveSheet
          t={t}
          removal={removal}
          onLogout={() => void (removal.phase === 'blocked' ? closeAndRemove(removal) : logout(removal))}
          onLeftovers={() => void confirmLeftovers(removal)}
          onCancel={() => setRemoval(null)}
        />
      )}
      {signOut?.account.agent === agent && (
        <SignOutSheet
          t={t}
          account={signOut.account}
          running={signOut.running}
          sessions={runningOn(sessions, signOut.account)}
          onConfirm={() => void runSignOut(signOut.account)}
          onCancel={() => setSignOut(null)}
        />
      )}
    </>
  );

  // Q9 ko-J9-1: switching to another agent in the split listbox while a confirm sheet is open must keep the sheet visible
  // because it locks every other action until answered or cancelled.
  const renderOtherSheets = (activeId: string) => (
    <>
      {removal && removal.account.agent !== activeId && (
        <div className="psplit-diag">
          <RemoveSheet
            t={t}
            removal={removal}
            onLogout={() => void (removal.phase === 'blocked' ? closeAndRemove(removal) : logout(removal))}
            onLeftovers={() => void confirmLeftovers(removal)}
            onCancel={() => setRemoval(null)}
          />
        </div>
      )}
      {signOut && signOut.account.agent !== activeId && (
        <div className="psplit-diag">
          <SignOutSheet
            t={t}
            account={signOut.account}
            running={signOut.running}
            sessions={runningOn(sessions, signOut.account)}
            onConfirm={() => void runSignOut(signOut.account)}
            onCancel={() => setSignOut(null)}
          />
        </div>
      )}
    </>
  );

  const renderSignIn = (agent: AccountAgent, name: string) =>
    signin?.agent === agent ? (
      <SignInPanel
        t={t}
        name={name}
        signin={signin}
        onCode={(code) =>
          core.signInCode(signin.attempt!, code).then(
            () => {},
            (e) => setSignin({ ...signin, error: message(e) }),
          )
        }
        onCancel={() => cancelSignIn(signin)}
        onRetry={() => void signIn(agent, signin.label, signin.id)}
        onTerminal={
          signin.id
            ? undefined
            : () => {
                setSignin(null);
                void add(agent, signin.label);
              }
        }
      />
    ) : null;

  return (
    <section id="s-accounts" aria-labelledby="h-accounts" className="accounts ssec">
      <h2 id="h-accounts" className="sr">
        {t('settings.page.providers')}
      </h2>
      <PageSummary
        parts={
          accounts && listed
            ? [
                [t('summary.agents'), AGENTS.filter(([agent]) => !agentsOff.includes(agent)).length + entries.length],
                [t('summary.accounts'), accounts.length],
                [t('providers.default'), defaultAgentSummary(t, defaultAgent, rows, agentsOff)],
              ]
            : []
        }
      />
      <ErrorLine t={t} error={error} />
      {!accounts && !error ? (
        <p className="lede" role="status">
          {t('settings.accounts.reading')}
        </p>
      ) : (
        opened && (
          <p className="lede" role="status">
            {opened}
          </p>
        )
      )}

      <NewSessionsCard
        t={t}
        core={core}
        acp={rows}
        known={projects}
        perms={perms}
        permLoadError={permLoadError}
        onSetPermission={setPermission}
      />

      <ProviderSplit
        t={t}
        core={core}
        accounts={accounts}
        drawn={drawn}
        terminal={terminal}
        rows={rows}
        turns={turns}
        sessions={sessions}
        usage={usage}
        listed={listed}
        checkedAt={checkedAt}
        now={now}
        rechecking={rechecking}
        recheck={recheck}
        selected={selected}
        setSelected={setSelected}
        narrowDetail={narrowDetail}
        setNarrowDetail={setNarrowDetail}
        agentsOff={agentsOff}
        defaultAgent={defaultAgent}
        perms={perms}
        permLoadError={permLoadError}
        onSetPermission={setPermission}
        checks={checks}
        checking={checking}
        checked={checked}
        checkError={checkError}
        check={check}
        loginEnded={loginEnded}
        locked={locked}
        signingIn={!!signin}
        commands={commands}
        setCommands={setCommands}
        changing={changing}
        setChanging={setChanging}
        removing={removing}
        setRemoving={setRemoving}
        form={form}
        setForm={setForm}
        file={file}
        pathNote={pathNote}
        setPathNote={setPathNote}
        openFile={openFile}
        onHooks={onHooks}
        onViewUsage={onViewUsage}
        renderSheets={renderSheets}
        renderOtherSheets={renderOtherSheets}
        renderSignIn={renderSignIn}
        onAddBrowser={(agent, n) => signIn(agent, n)}
        onAddTerminal={(agent, n) => add(agent, n)}
        onOwnSignIn={ownSignIn}
        onSignIn={signIn}
        onAskSignOut={(a) => setSignOut({ account: a, running: false })}
        onRename={(a, label) =>
          renameAccount(core, a, label).then(() => {
            setAccounts((list) => list && list.map((x) => (x.agent === a.agent && x.id === a.id ? { ...x, label } : x)));
            void snapshot().catch(() => {});
          })
        }
        onAskRemove={(a) => void askRemove(a)}
        onPickDefault={pickDefault}
        onRemoveEntry={removeEntry}
        onApproved={approved}
        onStepsApproved={(row) => {
          approved(row.label);
          setSelected(row.name);
        }}
        onRefresh={refresh}
        onReadAgents={readAgents}
        onRecheckRows={recheckRows}
      />
    </section>
  );
}

/** The remove confirm: names what goes (V2-6, not undoable), then the logout tab's progress, then its leftovers. */
function RemoveSheet({ t, removal, onLogout, onLeftovers, onCancel }: { t: T; removal: Removal; onLogout: () => void; onLeftovers: () => void; onCancel: () => void }) {
  const { account, sessions, phase, code, tabs } = removal;
  // Focus starts on the safe choice: Enter never removes by accident.
  const go = useRef<HTMLButtonElement>(null);
  // While logout runs both buttons are disabled, so focus moves to the progress line instead of falling to the page.
  const wait = useRef<HTMLParagraphElement>(null);
  useEffect(() => (phase === 'logout' ? wait : go).current?.focus(), [phase]);
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault(); // also during logout: the sheet ignores Esc then, but Settings must not close under it
      if (phase !== 'logout') onCancel();
    }
  };
  return (
    <div className="acct-add acct-remove" role="group" aria-label={t('settings.accounts.removeGroup', { label: account.label })} onKeyDown={keys}>
      {phase === 'leftovers' ? (
        <>
          <p>
            {t('settings.accounts.logout')} {code == null ? t('settings.accounts.didNotFinish') : t('settings.accounts.exited', { code })}. {account.agent === 'claude' ? t('settings.accounts.keychain') : t('settings.accounts.someLeft')}
            {t('settings.accounts.removeAnyway', { label: account.label })}
          </p>
          <button className="btn danger" onClick={onLeftovers}>
            {t('settings.accounts.removeAnywayBtn')}
          </button>
          <button ref={go} className="btn" onClick={onCancel}>
            {t('settings.accounts.keep')}
          </button>
        </>
      ) : phase === 'blocked' ? (
        <>
          <p>{t('settings.accounts.inUseByTab', { label: account.label, tabs: (tabs ?? []).map((s) => quoted(s.label)).join(', ') })}</p>
          <button className="btn danger" onClick={onLogout}>
            {t('settings.accounts.closeRemove')}
          </button>
          <button ref={go} className="btn" onClick={onCancel}>
            {t('settings.accounts.cancel')}
          </button>
        </>
      ) : (
        <>
          <p>{t('settings.accounts.confirm', { label: account.label, loss: lossLine(t, sessions) })}</p>
          {phase === 'logout' && (
            <p ref={wait} tabIndex={-1} className="cap">
              {t('settings.accounts.loggingOut')}
            </p>
          )}
          <button className="btn danger" disabled={phase === 'logout'} aria-busy={phase === 'logout'} onClick={onLogout}>
            {phase === 'logout' ? t('settings.accounts.loggingOutBtn') : t('settings.accounts.logoutRemove')}
          </button>
          <button ref={go} className="btn" disabled={phase === 'logout'} onClick={onCancel}>
            {t('settings.accounts.cancel')}
          </button>
        </>
      )}
    </div>
  );
}

/** Ticket 322: confirms a sign-out; focus starts on Cancel, and the sheet stays while the logout tab runs. */
function SignOutSheet({ t, account, running, sessions, onConfirm, onCancel }: { t: T; account: Account; running: boolean; sessions: number; onConfirm: () => void; onCancel: () => void }) {
  const stay = useRef<HTMLButtonElement>(null);
  useEffect(() => stay.current?.focus(), []);
  const label = accountName(t, account);
  return (
    <div
      className="acct-add acct-remove"
      role="group"
      aria-label={t('accountCards.signOutGroup', { label })}
      onKeyDown={(e) => {
        if (e.key !== 'Escape') return;
        e.preventDefault(); // Settings must not close under it
        if (!running) onCancel();
      }}
    >
      <p>
        {t('accountCards.signOutConfirm', { label })}
        {sessions > 0 && ` ${t(sessions === 1 ? 'accountCards.signOutLive.one' : 'accountCards.signOutLive.other', { n: sessions })}`}
      </p>
      <button className="btn p" disabled={running} aria-busy={running} onClick={onConfirm}>
        {running ? t('accountCards.signingOut') : t('accountCards.signOut')}
      </button>
      <button ref={stay} className="btn" disabled={running} onClick={onCancel}>
        {t('settings.accounts.cancel')}
      </button>
    </div>
  );
}

/** Ticket 178 finding 20: the sign-in in progress: the browser opening, Copy link, Paste code (Claude), Cancel; on a
 * failure one line, Retry and the terminal login. The link is only ever the one the core let through its allowlist. */
function SignInPanel({ t, name, signin, onCode, onCancel, onRetry, onTerminal }: { t: T; name: string; signin: SignIn; onCode: (code: string) => Promise<void>; onCancel: () => void; onRetry: () => void; onTerminal?: () => void }) {
  const { label, state, error } = signin;
  const [code, setCode] = useState('');
  const [copied, setCopied] = useState<boolean | null>(null);
  // Ticket 378: focus starts in the panel (as RemoveSheet), so Esc cancels right away and after coming back to the page.
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => box.current?.focus(), []);
  const failed = !!error || state?.phase === 'failed';
  const line = error ?? (state?.reason ? t(FAIL[state.reason], { name, label, code: state.code ?? '' }) : '');
  const link = state?.link ?? null;
  // The code leaves the field (and the page) as it is sent; it is never kept here.
  const submit = () => {
    const sent = code.trim();
    setCode('');
    if (sent) void onCode(sent);
  };
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      onCancel();
    }
  };
  return (
    <div ref={box} tabIndex={-1} className="acct-add acct-remove" role="group" aria-label={t('settings.accounts.signInGroup', { label })} onKeyDown={keys}>
      {failed ? (
        <>
          {/* Ticket 480: a refused sign-in step reads plainly, the core's words under Details. */}
          {error ? <ErrorLine t={t} error={error} className="" /> : <p role="alert">{line}</p>}
          <button className="btn p" onClick={onRetry}>
            {t('settings.accounts.retry')}
          </button>
          {onTerminal && (
            <button className="btn" onClick={onTerminal}>
              {t('settings.accounts.signInTerminal')}
            </button>
          )}
          <button className="btn" onClick={onCancel}>
            {t('settings.accounts.cancel')}
          </button>
        </>
      ) : (
        <>
          <p role="status">{link ? t('settings.accounts.browserOpened', { name }) : t('settings.accounts.opening')}</p>
          <button
            className="btn"
            disabled={!link}
            onClick={() => {
              if (!link) return;
              void copyText(link).then(setCopied);
            }}
          >
            {t(copied === null ? 'settings.accounts.copyLink' : copied ? 'settings.accounts.linkCopied' : 'about.copyFailed')}
          </button>
          {state?.paste && (
            <>
              <label>
                {t('settings.accounts.pasteCode')}{' '}
                <input
                  {...PLAIN}
                  value={code}
                  disabled={!link}
                  onChange={(e) => setCode(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.nativeEvent.isComposing || e.keyCode === 229) return;
                    if (e.key === 'Enter') {
                      e.preventDefault();
                      submit();
                    }
                  }}
                  autoComplete="off"
                  spellCheck={false}
                />
              </label>
              <button className="btn p" disabled={!link || !code.trim()} onClick={submit}>
                {t('settings.accounts.submitCode')}
              </button>
            </>
          )}
          <button className="btn" onClick={onCancel}>
            {t('settings.accounts.cancel')}
          </button>
        </>
      )}
    </div>
  );
}
