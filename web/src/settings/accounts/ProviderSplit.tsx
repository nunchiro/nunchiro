// PR 1A Commit 6 (§4.10): Providers fixed-height split card — left listbox of agents + "+ Add agent",
// right detail pane with header, diagnostics, stacked sections (Accounts, Models, Version, Limit resets / ACP sections),
// and searchable Agent catalogue.
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import {
  accountName,
  type Account,
  type AccountAgent,
  type AccountUsage,
  type AcpRow,
  type AcpTurn,
  type CommandView,
  type CoreClient,
  type TerminalAgent,
  type UpdateTool,
} from '../../api';
import { ageText } from '../../chat/PrChip';
import { ErrorLine, plainError } from '../../errors';
import { readCodexModels } from '../../picker/catalog';
import { openExternal } from '../../sandbox/link';
import { copyText } from '../../terminal/clipboard';
import type { Session } from '../../types';
import { CodexResetSettings } from '../../usage/CodexResets';
import { RefreshIcon } from '../git/logos';
import { DOCS, INSTALL } from '../onboarding/state';
import { StrokeIcon } from '../shell/NavIcon';
import { Row, Switch } from '../shell/Row';
import { useScope } from '../shell/scope';
import { useCoreFeature } from '../useFeatureSetting';
import { AcpLogin, AcpLoginChip } from './acpSignIn';
import { AcpTry, TryChip } from './acpTry';
import { AgentCommandRow } from './command';
import { FailedActions, loginDiagnostics } from './failed';
import type { OwnCheck } from './ownCheck';
import { Chip, Mark, MissingVars, PINNED_ACP, ProviderForm, missingOf, type T } from './providers';
import { AddAgentCatalogue, type AddForm } from './rows';
import {
  AccountsSection,
  AcpModelSection,
  CommandSection,
  ModelSection,
  PermissionRow,
  UseSwitch,
  shownSigned,
  usageAsk,
  type AgentPermissions,
} from './sections';
import type { AgentCli } from '../agents/newDefaults';
import { AcpSteps } from './steps';
import { AntigravityRuntimeRow, UpdateRow, poll as pollUpdates, providerHasUpdate, useUpdates } from './updateRow';
import { UpdateAll, UpdateMark } from './updates';
import './provider-split.css';

export const ADD_ID = '__add__';
const OWN = 'own';
const AGENTS: [AccountAgent, string][] = [
  ['claude', 'Claude'],
  ['codex', 'Codex'],
];

const versionOf = (v: string | null | undefined) => v?.match(/\d+(\.\d+)+/)?.[0] ?? '';
const accountKey = (a: Account) => `${a.agent}:${a.id}`;

type ListItem = {
  id: string;
  label: string;
  service?: boolean;
  defaultKey?: string;
  statusText: string;
  statusTone: 'neutral' | 'error' | 'off';
  hasUpdate?: boolean;
  isAdd?: boolean;
};

export type SplitProps = {
  t: T;
  core: CoreClient;
  accounts: Account[] | null;
  drawn: Account[] | null;
  terminal: TerminalAgent[] | null;
  rows: AcpRow[];
  turns: Record<string, AcpTurn>;
  sessions: Session[];
  usage: AccountUsage[] | null;
  listed: boolean;
  checkedAt: string | null;
  now: number;
  rechecking: boolean;
  recheck: () => Promise<void>;
  selected: string;
  setSelected: (id: string) => void;
  narrowDetail: boolean;
  setNarrowDetail: (v: boolean) => void;
  agentsOff: string[];
  defaultAgent: string;
  perms: AgentPermissions | null;
  permLoadError?: unknown;
  onSetPermission: (agent: AgentCli | 'acp', choice: string, acpAgent?: string) => Promise<void>;
  checks: Partial<Record<AccountAgent, OwnCheck>>;
  checking: (agent: AccountAgent) => boolean;
  checked: (agent: AccountAgent) => boolean;
  checkError: Partial<Record<AccountAgent, string>>;
  check: (agent: AccountAgent) => Promise<Account | undefined>;
  loginEnded: Set<string>;
  locked: boolean;
  signingIn: boolean;
  commands: Partial<Record<AccountAgent, CommandView>>;
  setCommands: (fn: (c: Partial<Record<AccountAgent, CommandView>>) => Partial<Record<AccountAgent, CommandView>>) => void;
  changing: string;
  setChanging: (v: string) => void;
  removing: string;
  setRemoving: (v: string) => void;
  form: AddForm;
  setForm: (f: AddForm) => void;
  file: string;
  pathNote: string;
  setPathNote: (s: string) => void;
  openFile: () => void;
  onHooks: () => void;
  onViewUsage: (agent: AccountAgent, id: string) => void;
  renderSheets: (agent: AccountAgent) => ReactNode;
  renderOtherSheets: (activeId: string) => ReactNode;
  renderSignIn: (agent: AccountAgent, name: string) => ReactNode;
  onAddBrowser: (agent: AccountAgent, name: string) => Promise<void>;
  onAddTerminal: (agent: AccountAgent, name: string) => Promise<boolean>;
  onOwnSignIn: (a: Account) => Promise<void>;
  onSignIn: (agent: AccountAgent, label: string, id?: string) => Promise<void>;
  onAskSignOut: (a: Account) => void;
  onRename: (a: Account, label: string) => Promise<void>;
  onAskRemove: (a: Account) => void;
  onPickDefault: (agent: AccountAgent, id: string) => Promise<void>;
  onRemoveEntry: (r: AcpRow) => Promise<void>;
  onApproved: (label: string, name?: string) => void;
  onStepsApproved: (r: AcpRow) => void;
  onRefresh: () => Promise<void>;
  onReadAgents: () => Promise<unknown>;
  onRecheckRows: () => void;
};

export function ProviderSplit(p: SplitProps) {
  const { project: scopeProject, isRemote, localCore } = useScope();
  const {
    t,
    core,
    accounts,
    drawn,
    terminal,
    rows,
    turns,
    sessions,
    usage,
    listed,
    checkedAt,
    now,
    rechecking,
    recheck,
    selected,
    setSelected,
    narrowDetail,
    setNarrowDetail,
    agentsOff,
    defaultAgent,
    perms,
    permLoadError,
    onSetPermission,
    checks,
    checking,
    checked,
    checkError,
    check,
    loginEnded,
    locked,
    signingIn,
    commands,
    setCommands,
    changing,
    setChanging,
    removing,
    setRemoving,
    form,
    setForm,
    file,
    pathNote,
    setPathNote,
    openFile,
    onHooks,
    onViewUsage,
    renderSheets,
    renderOtherSheets,
    renderSignIn,
  } = p;

  const updates = useUpdates(core);
  const [autoUpdateIdle, setAutoUpdateIdle, autoUpdateErr] = useCoreFeature<boolean>(
    'providers.auto_update_idle',
    false,
    isRemote && localCore ? localCore : undefined,
  );
  const [updatingTool, setUpdatingTool] = useState('');
  const [updateErr, setUpdateErr] = useState<unknown>('');
  const optionRefs = useRef<(HTMLDivElement | null)[]>([]);
  const splitRef = useRef<HTMLDivElement>(null);
  const detailRef = useRef<HTMLDivElement>(null);
  const backRef = useRef<HTMLButtonElement>(null);

  // Reload agent versions whenever any tool finishes updating (running -> idle) or reports a new installed version.
  // Tracking here ensures updates that clear `run` on completion or finish in unselected panes still refresh headers.
  const prevUpdatesRef = useRef<Map<UpdateTool, { running: boolean; installed: string | null }> | null>(null);
  useEffect(() => {
    if (!updates.length) return;
    const next = new Map(updates.map((u) => [u.tool, { running: u.run?.phase === 'running', installed: u.installed }]));
    const prev = prevUpdatesRef.current;
    prevUpdatesRef.current = next;
    if (!prev) return;
    let changed = false;
    for (const [tool, cur] of next) {
      const old = prev.get(tool);
      if (!old) continue;
      if ((old.running && !cur.running) || (old.installed !== null && cur.installed !== null && old.installed !== cur.installed)) {
        changed = true;
        break;
      }
    }
    if (!changed) {
      for (const [tool, old] of prev) {
        if (old.running && !next.has(tool)) {
          changed = true;
          break;
        }
      }
    }
    if (changed) {
      void p.onReadAgents().catch(() => {});
      readCodexModels(core, true);
    }
  }, [updates, p.onReadAgents, core]);

  // Ordered ACP entries: pinned first, then other ACP sorted by label, then custom agents sorted by label (§4.10).
  const entries = rows.filter((r) => r.state != null);
  const pinnedRow = rows.find((r) => r.name === PINNED_ACP);
  const otherAcp = entries
    .filter((r) => r.name !== PINNED_ACP && r.source !== 'custom')
    .sort((a, b) => a.label.localeCompare(b.label));
  const customAcp = entries
    .filter((r) => r.name !== PINNED_ACP && r.source === 'custom')
    .sort((a, b) => a.label.localeCompare(b.label));
  const acpOrdered: AcpRow[] = [...(pinnedRow ? [pinnedRow] : []), ...otherAcp, ...customAcp];

  // Build left-pane list items in §4.10 order.
  const cliItems: ListItem[] = AGENTS.map(([agent, name]) => {
    const mine = (drawn ?? []).filter((a) => a.agent === agent);
    const found = terminal?.find((x) => x.agent === agent);
    const own = mine.find((a) => a.default) ?? checks[agent]?.account ?? undefined;
    const states = mine.length ? mine.map((a) => shownSigned(sessions, a)) : own ? [shownSigned(sessions, own)] : [];
    const ended = mine.find((a) => loginEnded.has(accountKey(a)) && shownSigned(sessions, a) !== 'yes');
    const missing = !!found && !found.found;
    const isOff = agentsOff.includes(agent);
    const unknown = !missing && !ended && own?.signed_in === 'unknown' && !states.includes('yes');
    const failedCheck = unknown && checked(agent) && !!own && !!checks[agent] && !isOff;

    let statusText: string;
    let statusTone: ListItem['statusTone'] = 'neutral';
    if (isOff) {
      statusText = t('providersManage.off');
      statusTone = 'off';
    } else if (missing) {
      statusText = t('agents.page.stMissing');
    } else if (ended) {
      statusText = t('providers.accountFailed', { label: accountName(t, ended) });
      statusTone = 'error';
    } else if (failedCheck && !checking(agent)) {
      statusText = t('providers.couldNotCheck');
      statusTone = 'error';
    } else if (states.includes('yes')) {
      const countText =
        mine.length > 0
          ? t(mine.length === 1 ? 'providers.count.accounts.one' : 'providers.count.accounts.other', { n: mine.length })
          : '';
      statusText = countText ? `${t('settings.accounts.signedIn')} · ${countText}` : t('settings.accounts.signedIn');
    } else if (states.length && states.every((s) => s === 'no')) {
      statusText = t('providersPage.signInNeeded');
    } else if ((!own || own.signed_in === 'unknown') && checking(agent)) {
      statusText = t('agents.page.checking');
    } else if (!own) {
      statusText = '';
    } else if (own.signed_in === 'unknown' && !checked(agent)) {
      statusText = t('providers.unchecked');
    } else {
      statusText = t('providers.couldNotCheck');
    }
    const hasUpdate = !isOff && !missing && providerHasUpdate(updates, agent, found?.path);
    return { id: agent, label: name, defaultKey: agent, statusText, statusTone, hasUpdate };
  });

  const acpItems: ListItem[] = listed
    ? acpOrdered.map((r) => {
        const review = r.state !== 'approved';
        const missing = review ? [] : missingOf(r.env, r.env_set);
        const absent = !review && !r.found_path;
        const bad = !!r.refused || absent || missing.length > 0;
        let statusText: string;
        let statusTone: ListItem['statusTone'] = 'neutral';
        if (r.state == null) {
          statusText = t(r.found_path ? 'providers.installed' : 'providers.install');
        } else if (absent) {
          statusText = t('agents.page.stMissing');
          statusTone = 'error';
        } else if (bad) {
          statusText = t('providers.failed');
          statusTone = 'error';
        } else if (review) {
          statusText = t('providers.needsApproval');
        } else {
          statusText = t('providersPage.ready');
        }
        return {
          id: r.name,
          label: r.label,
          service: r.source === 'service',
          defaultKey: `acp:${r.name}`,
          statusText,
          statusTone,
          hasUpdate: !absent && providerHasUpdate(updates, r.name, r.found_path),
        };
      })
    : [];

  const allItems: ListItem[] = [
    ...cliItems,
    ...acpItems,
    { id: ADD_ID, label: t('providersPage.addAgent'), statusText: '', statusTone: 'neutral', isAdd: true },
  ];

  // Ensure selected always points at a valid option when items change (e.g. after removing an ACP agent).
  const activeId = allItems.some((item) => item.id === selected) ? selected : 'claude';
  const activeIdx = allItems.findIndex((item) => item.id === activeId);

  useEffect(() => {
    setUpdateErr('');
  }, [activeId]);

  const choose = (id: string, openNarrow = true) => {
    setChanging('');
    setRemoving('');
    if (id !== ADD_ID) setForm(null);
    setSelected(id);
    if (openNarrow) setNarrowDetail(true);
  };

  const onListKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const n = allItems.length;
    if (!n) return;
    let next = -1;
    if (e.key === 'ArrowDown') next = (activeIdx + 1) % n;
    else if (e.key === 'ArrowUp') next = (activeIdx - 1 + n) % n;
    else if (e.key === 'Home') next = 0;
    else if (e.key === 'End') next = n - 1;
    else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      if ((splitRef.current?.clientWidth ?? Infinity) <= 700) {
        choose(allItems[activeIdx].id, true);
        requestAnimationFrame(() => {
          const back = backRef.current;
          if (back && back.offsetParent !== null) back.focus();
          else detailRef.current?.focus();
        });
      }
      return;
    } else return;
    e.preventDefault();
    const target = allItems[next];
    choose(target.id, false);
    optionRefs.current[next]?.focus();
  };

  const onBack = () => {
    setNarrowDetail(false);
    requestAnimationFrame(() => optionRefs.current[activeIdx]?.focus());
  };

  const startUpdate = (tool: UpdateTool) => {
    setUpdatingTool(tool);
    setUpdateErr('');
    core
      .agentUpdateStart(tool)
      .then(() => pollUpdates(core), setUpdateErr)
      .finally(() => setUpdatingTool(''));
  };

  const renderVersionSection = (tool: string, version: string, path: string | null | undefined) => {
    const upd = updates.find((r) => r.tool === tool && r.path === path);
    const running = upd?.run?.phase === 'running';
    const canStart = !!upd?.newer && upd.can_update && !!upd.command && !running;
    const statusWord = running
      ? t('providerUpdate.updating')
      : upd?.newer
        ? t('providersPage.updateAvailable', { version: upd.latest ?? '' })
        : t('providersPage.upToDate');
    return (
      <div className="psplit-sec" data-detail-section="version">
        <div className="psplit-sec-hd">
          <h3>{t('providersPage.version')}</h3>
        </div>
        <div className="psplit-rows">
          <div className="psplit-row psplit-ver-row">
            <span className="psplit-ver-info">
              <span className="mono">{version || '—'}</span>
              <span className="psplit-ver-sep" aria-hidden="true">
                ·
              </span>
              <span className="psplit-ver-st">{statusWord}</span>
            </span>
            {canStart && (
              <button
                type="button"
                className="btn"
                disabled={updatingTool === upd.tool}
                aria-busy={updatingTool === upd.tool || undefined}
                onClick={() => startUpdate(upd.tool)}
              >
                {t('providersPage.update')}
              </button>
            )}
          </div>
          {upd?.run && (
            <div className="psplit-row psplit-upd" data-running={running ? '' : undefined}>
              <UpdateRow t={t} core={core} tool={tool} path={path} onChanged={p.onReadAgents} />
            </div>
          )}
        </div>
        {!!upd?.also?.length && (
          <p className="psplit-note" data-field="also-on-path">
            {t('providerUpdate.alsoOnPath', {
              list: upd.also.map((a) => (a.version ? t('providerUpdate.alsoItem', { path: a.path, version: a.version }) : a.path)).join(' · '),
            })}
          </p>
        )}
        {!!upd?.cask && (
          <p className="psplit-note" data-field="cask-hint">
            {t('providerUpdate.caskHint', { cask: upd.cask })}
          </p>
        )}
        {!!updateErr && <ErrorLine t={t} error={updateErr} className="psplit-note bad" />}
      </div>
    );
  };

  const renderCliDetail = (agent: AccountAgent, name: string) => {
    const mine = (drawn ?? []).filter((a) => a.agent === agent);
    const found = terminal?.find((x) => x.agent === agent);
    const own = mine.find((a) => a.default) ?? checks[agent]?.account ?? undefined;
    const states = mine.length ? mine.map((a) => shownSigned(sessions, a)) : own ? [shownSigned(sessions, own)] : [];
    const ended = mine.find((a) => loginEnded.has(accountKey(a)) && shownSigned(sessions, a) !== 'yes');
    const missing = !!found && !found.found;
    const isOff = agentsOff.includes(agent);
    const unknown = !missing && !ended && own?.signed_in === 'unknown' && !states.includes('yes');
    const last = checks[agent];
    const failedCheck = unknown && checked(agent) && !!own && !!last && !isOff;
    const failedWhy =
      failedCheck && !last.account && checkError[agent]
        ? t('providers.checkFail.error', { error: checkError[agent] })
        : t('providers.checkFail.noAnswer', { name });
    const checkedTime = last
      ? new Date(last.at).toLocaleTimeString(document.documentElement.lang || undefined, {
          hour: 'numeric',
          minute: '2-digit',
          second: '2-digit',
        })
      : '';
    const picked = mine.find((a) => a.session_default)?.id ?? OWN;
    const args = (commands[agent]?.approved?.args.length ?? 0) > 0;
    const version = versionOf(found?.version);
    const upd = updates.find((r) => r.tool === agent && r.path === found?.path);
    const isUpdating = upd?.run?.phase === 'running';

    const statusPill = isOff ? (
      <Chip word={t('providersManage.off')} tone="off" />
    ) : isUpdating ? (
      <Chip word={t('providerUpdate.updating')} tone="run" />
    ) : missing ? (
      <Chip word={t('agents.page.stMissing')} />
    ) : checking(agent) && (!own || own.signed_in === 'unknown') ? (
      <Chip word={t('agents.page.checking')} tone="run" />
    ) : ended ? (
      <Chip word={t('providers.accountFailed', { label: accountName(t, ended) })} tone="bad" />
    ) : failedCheck ? (
      <Chip word={t('providers.couldNotCheck')} tone="bad" />
    ) : states.includes('yes') ? (
      <Chip word={t('settings.accounts.signedIn')} />
    ) : states.length && states.every((s) => s === 'no') ? (
      <Chip word={t('providersPage.signInNeeded')} />
    ) : !own ? null : (
      <Chip word={t(own.signed_in === 'unknown' && !checked(agent) ? 'providers.unchecked' : 'providers.couldNotCheck')} />
    );

    const signInNode = renderSignIn(agent, name);

    return (
      <div key={agent} className="psplit-agent acct-agent" data-agent={agent} data-agent-detail={agent}>
        <div className="psplit-dhead">
          <Mark name={agent} size="lg" />
          <div className="psplit-dtitle">
            <span className="psplit-dname">{name}</span>
            <span className="psplit-dsub">
              {version && <span className="prv-ver">{version}</span>}
              <UpdateMark t={t} core={core} tool={agent} path={found?.path} inline />
            </span>
          </div>
          <span className="psplit-dpill">{statusPill}</span>
          <span className="psplit-dacts">
            {missing && (
              <button type="button" className="btn" onClick={() => void openExternal(INSTALL[agent])}>
                {t('providers.install')}
              </button>
            )}
            <button
              type="button"
              className="btn prv-ghost"
              aria-label={t('providers.checkName', { name })}
              disabled={checking(agent)}
              aria-busy={checking(agent)}
              onClick={() => void check(agent)}
            >
              {t(checking(agent) ? 'agents.page.checking' : 'providers.check')}
            </button>
            <UseSwitch t={t} agent={agent} name={name} onOff={() => {}} />
          </span>
        </div>

        {/* Diagnostics and active sign-in panels render directly under the detail header, inside the pane (§4.10). */}
        {failedCheck && !checking(agent) && (
          <div className="psplit-diag bad" role="note" data-field="check-fail">
            <div className="prv-fx prv-checkfail">
              <span className="prv-tx">
                {failedWhy} {t('providers.checkFail.next', { name })}
              </span>
              <small>{t('providers.checkFail.at', { time: checkedTime })}</small>
              {own && (
                <button
                  type="button"
                  className="btn"
                  aria-label={t('providersManage.signInAria', { name: `${name} · ${accountName(t, own)}` })}
                  disabled={locked}
                  onClick={() => void p.onOwnSignIn(own)}
                >
                  {t('settings.accounts.signIn')}
                </button>
              )}
            </div>
          </div>
        )}
        {ended && (
          <div className="psplit-diag bad" role="alert">
            <div className="prv-fx">
              <span className="prv-tx">{t('providers.loginEnded')}</span>
              <button
                type="button"
                className="btn p"
                disabled={locked}
                onClick={() => void (ended.default ? p.onOwnSignIn(ended) : p.onSignIn(agent, ended.label, ended.id))}
              >
                {t(ended.default ? 'providers.loginAgain' : 'providers.signInAgain')}
              </button>
            </div>
            <FailedActions
              t={t}
              core={core}
              diagnostics={loginDiagnostics(agent, found)}
              docs={DOCS[agent]}
              onRecheck={async () => void (ended.default ? await check(agent) : await p.onRefresh())}
            />
          </div>
        )}
        {signInNode && <div className="psplit-diag">{signInNode}</div>}
        {args && (
          <div className="psplit-diag">
            <button type="button" className="pchip prv-args" title={t('providersPage.argsChipAria', { name })} onClick={onHooks}>
              {t('providersPage.argsChip')}
            </button>
          </div>
        )}

        <div className="psplit-dbody">
          {accounts && (
            <AccountsSection
              t={t}
              agent={agent}
              name={name}
              accounts={mine}
              sessions={sessions}
              usage={usage}
              picked={picked}
              checked={checked(agent)}
              checking={checking(agent)}
              rowChecks={unknown}
              signingIn={signingIn}
              locked={locked}
              sheets={renderSheets(agent)}
              on={{
                check: () => void check(agent),
                reread: () => void p.onRefresh(),
                signIn: (a) => void (a.default ? p.onOwnSignIn(a) : p.onSignIn(agent, a.label, a.id)),
                signOut: (a) => p.onAskSignOut(a),
                rename: (a, label) => p.onRename(a, label),
                remove: (a) => p.onAskRemove(a),
                pickDefault: (a) => void p.onPickDefault(agent, a.id),
                viewUsage: (a) => {
                  usageAsk.account = `${agent}:${a.id}`;
                  onViewUsage(agent, a.id);
                },
                addBrowser: (n) => p.onAddBrowser(agent, n),
                addTerminal: (n) => p.onAddTerminal(agent, n),
              }}
            />
          )}

          <ModelSection t={t} kind={agent} />

          <div className="psplit-sec" data-detail-section="permission">
            <div className="psplit-sec-hd">
              <h3>{t('providersManage.permission')}</h3>
            </div>
            <PermissionRow
              t={t}
              agent={agent}
              name={name}
              perms={perms}
              loadError={permLoadError}
              onSet={(choice) => onSetPermission(agent, choice)}
            />
          </div>

          {renderVersionSection(agent, version, found?.path)}

          {agent === 'codex' && (
            <div className="psplit-sec" data-detail-section="limit-resets">
              <div className="psplit-sec-hd">
                <h3>{t('providersPage.limitResets')}</h3>
              </div>
              <CodexResetSettings t={t} core={core} />
            </div>
          )}

          {found && (
            <div className="psplit-sec" data-detail-section="command">
              <div className="psplit-sec-hd">
                <h3>{t('providers.command')}</h3>
              </div>
              <AgentCommandRow
                t={t}
                core={core}
                agent={agent}
                found={found.path ?? null}
                onView={(view) => setCommands((c) => ({ ...c, [agent]: view }))}
              />
            </div>
          )}
        </div>
      </div>
    );
  };

  const renderAcpDetail = (r: AcpRow) => {
    const review = r.state !== 'approved';
    const missing = review ? [] : missingOf(r.env, r.env_set);
    const absent = !review && !r.found_path;
    const bad = !!r.refused || absent || missing.length > 0;
    const tryable = r.acp && !review && !bad;
    const version = versionOf(r.version);
    const editingForm = review || changing === r.name || !!r.refused;
    const upd = updates.find((u) => u.tool === r.name && u.path === r.found_path);
    const isUpdating = upd?.run?.phase === 'running';
    const agRunning = r.name === PINNED_ACP && updates.some((u) => u.tool === 'antigravity_runtime' && u.run?.phase === 'running');

    const statusPill = isUpdating || agRunning ? (
      <Chip word={t('providerUpdate.updating')} tone="run" />
    ) : r.state == null ? (
      <Chip word={t(r.found_path ? 'providers.installed' : 'providers.install')} />
    ) : absent ? (
      <Chip word={t('agents.page.stMissing')} tone="bad" />
    ) : bad ? (
      <Chip word={t('providers.failed')} tone="bad" />
    ) : review ? (
      <Chip word={t('providers.needsApproval')} />
    ) : (
      <Chip word={t('providersPage.ready')} />
    );

    return (
      <div key={r.name} className="psplit-agent acct-agent" data-agent={r.name} data-agent-detail={r.name}>
        <div className="psplit-dhead">
          <Mark name={r.name} service={r.source === 'service'} size="lg" />
          <div className="psplit-dtitle">
            <span className="psplit-dname">{r.label}</span>
            <span className="psplit-dsub">
              <span>{r.name} · ACP</span>
              {version && <span className="prv-ver">{version}</span>}
              <UpdateMark t={t} core={core} tool={r.name} path={r.found_path} inline />
            </span>
          </div>
          <span className="psplit-dpill">{statusPill}</span>
          <span className="psplit-dacts">
            {absent && r.install_url && (
              <button type="button" className="btn" onClick={() => void openExternal(r.install_url!)}>
                {t('providers.install')}
              </button>
            )}
            <button
              type="button"
              className="btn prv-ghost"
              aria-label={t('providers.checkName', { name: r.label })}
              disabled={rechecking}
              aria-busy={rechecking}
              onClick={() => void p.onRecheckRows()}
            >
              {t('providers.check')}
            </button>
          </span>
        </div>

        {(r.refused || missing.length > 0 || bad) && (
          <div className="psplit-diag bad" role="alert">
            {r.refused && <div className="prv-tx">{r.refused}</div>}
            {missing.length > 0 && <MissingVars t={t} names={missing} primary />}
            {bad && <FailedActions t={t} core={core} diagnostics={r.diagnostics ?? ''} docs={r.docs_url} onRecheck={p.onReadAgents} />}
          </div>
        )}

        <div className="psplit-dbody">
          {(r.name === PINNED_ACP || !editingForm) && (
            <div className="psplit-sec" data-detail-section="sign-in">
              <div className="psplit-sec-hd">
                <h3>{t('providersPage.signIn')}</h3>
                <AcpLoginChip t={t} name={r.name} bad={bad} />
              </div>
              {r.name === PINNED_ACP && (
                <div data-running={agRunning ? '' : undefined}>
                  <AntigravityRuntimeRow t={t} core={core} acpRow={r} onChanged={p.onReadAgents} />
                </div>
              )}
              {!editingForm && <AcpLogin t={t} core={core} row={r} onSignedIn={p.onRecheckRows} />}
            </div>
          )}

          {!editingForm && tryable && (
            <div className="psplit-sec" data-detail-section="try">
              <div className="psplit-sec-hd">
                <h3>{t('providersPage.try')}</h3>
                <TryChip t={t} turn={turns[r.name]} version={r.version} />
              </div>
              <AcpTry t={t} core={core} name={r.name} label={r.label} turn={turns[r.name]} onDone={() => void p.onReadAgents().catch(() => {})} />
            </div>
          )}

          {!editingForm && <AcpModelSection t={t} row={r} />}

          {!editingForm && r.acp && r.state === 'approved' && (
            <div className="psplit-sec" data-detail-section="permission">
              <div className="psplit-sec-hd">
                <h3>{t('providersManage.permission')}</h3>
              </div>
              <PermissionRow
                t={t}
                agent="acp"
                acpAgent={r.name}
                name={r.label}
                perms={perms}
                loadError={permLoadError}
                onSet={(choice) => onSetPermission('acp', choice, r.name)}
              />
            </div>
          )}

          {renderVersionSection(r.name, version, r.found_path)}

          <div className="psplit-sec" data-detail-section="command">
            <div className="psplit-sec-hd">
              <h3>{t('providers.command')}</h3>
            </div>
            {r.state == null && r.setup && changing !== r.name ? (
              <AcpSteps
                key={r.name}
                t={t}
                core={core}
                row={r}
                onChange={() => setChanging(r.name)}
                onRecheck={p.onRecheckRows}
                onApproved={() => p.onApproved(r.label, r.name)}
              />
            ) : editingForm ? (
              <ProviderForm
                key={`${r.name}:${r.hash}`}
                t={t}
                core={core}
                row={r}
                taken={[]}
                onClose={() => setChanging('')}
                onApproved={() => p.onApproved(r.label, r.name)}
              />
            ) : (
              <CommandSection
                t={t}
                row={r}
                removing={removing === r.name}
                onRemove={() => (removing === r.name ? void p.onRemoveEntry(r) : setRemoving(r.name))}
                onChange={() => setChanging(r.name)}
              />
            )}
          </div>
        </div>
      </div>
    );
  };

  const renderAddDetail = () => (
    <div className="psplit-agent" data-agent-detail={ADD_ID}>
      <div className="psplit-dhead">
        <div className="psplit-dtitle">
          <span className="psplit-dname">{t('providersPage.catalogue')}</span>
        </div>
      </div>
      <div className="psplit-dbody">
        <AddAgentCatalogue
          t={t}
          core={core}
          rows={rows}
          entries={entries}
          form={form}
          setForm={setForm}
          onRecheck={p.onRecheckRows}
          onApproved={p.onApproved}
          onStepsApproved={p.onStepsApproved}
        />
      </div>
    </div>
  );

  const selectedCli = AGENTS.find(([id]) => id === activeId);
  const selectedAcp = !selectedCli && activeId !== ADD_ID ? acpOrdered.find((r) => r.name === activeId) : undefined;

  return (
    <div className="prv-sec" id="h-agents">
      <div className="prv-head">
        <h3>{t('providersPage.agents')}</h3>
        {scopeProject && <span className="sec-scope">{t('shell.scope.all')}</span>}
        <span className="prv-pr">
          <UpdateAll
            t={t}
            core={core}
            shown={[
              ...(terminal ?? []).map((x): [string, string | null | undefined] => [x.agent, x.path]),
              ...entries.map((r): [string, string | null] => [r.name, r.found_path]),
            ]}
          />
          <span role="status" data-field="agents-checked">
            {checkedAt ? t('providers.checked', { age: ageText(checkedAt, now, t) }) : ''}
          </span>
          <button
            type="button"
            className="btn withicon prv-ghost flush"
            aria-label={t('agents.page.recheck')}
            disabled={rechecking}
            aria-busy={rechecking}
            onClick={() => void recheck()}
          >
            <RefreshIcon />
            {t('agents.page.recheck')}
          </button>
        </span>
      </div>

      <div className="scard prv-card psplit-wrap" ref={splitRef}>
        <div className="psplit" data-narrow-detail={narrowDetail ? '' : undefined}>
          {!accounts || !listed ? (
            <div className="psplit-list">
              <p className="psplit-loading" role="status">
                {t('agents.page.checking')}
              </p>
            </div>
          ) : (
            <div className="psplit-list" role="listbox" aria-label={t('providersPage.agents')} onKeyDown={onListKeyDown}>
              {allItems.map((item, i) => {
                const isSelected = item.id === activeId;
                const isDefault = !!item.defaultKey && defaultAgent === item.defaultKey;
                if (item.isAdd) {
                  return (
                    <div key={item.id} className="psplit-add-wrap" role="presentation">
                      <div className="psplit-sep" role="presentation" />
                      <div
                        ref={(el) => void (optionRefs.current[i] = el)}
                        role="option"
                        aria-selected={isSelected}
                        aria-label={item.label}
                        tabIndex={isSelected ? 0 : -1}
                        className={`psplit-opt psplit-opt-add${isSelected ? ' on' : ''}`}
                        data-agent={item.id}
                        data-row={item.id}
                        onClick={() => choose(item.id, true)}
                      >
                        <span className="psplit-add-plus" aria-hidden="true">
                          ＋
                        </span>
                        <span className="psplit-row-name">{item.label}</span>
                      </div>
                    </div>
                  );
                }
                return (
                  <div
                    key={item.id}
                    ref={(el) => void (optionRefs.current[i] = el)}
                    role="option"
                    aria-selected={isSelected}
                    tabIndex={isSelected ? 0 : -1}
                    className={`psplit-opt${isSelected ? ' on' : ''}${item.statusTone === 'off' ? ' off' : ''}`}
                    data-agent={item.id}
                    data-row={item.id}
                    onClick={() => choose(item.id, true)}
                  >
                    <div className="psplit-row-top">
                      <Mark name={item.id} service={item.service} size="sm" />
                      <span className="psplit-row-name">{item.label}</span>
                      <span className="psplit-row-right">
                        {item.hasUpdate && (
                          <span className="psplit-upd-badge" data-field="provider-update-badge">
                            {t('providerUpdate.rowBadge')}
                          </span>
                        )}
                        {isDefault ? (
                          <span className="psplit-tag">{t('providers.default')}</span>
                        ) : item.statusTone === 'error' ? (
                          <span className="psplit-dot bad" aria-hidden="true" />
                        ) : item.statusTone === 'off' ? (
                          <span className="psplit-dot off" aria-hidden="true" />
                        ) : null}
                      </span>
                    </div>
                    <div className={`psplit-row-sub${item.statusTone === 'error' ? ' bad' : ''}`}>{item.statusText}</div>
                  </div>
                );
              })}
            </div>
          )}

          <div className="psplit-detail" ref={detailRef} tabIndex={-1}>
            <div className="psplit-backbar">
              <button ref={backRef} type="button" className="btn prv-ghost psplit-back" onClick={onBack}>
                <span aria-hidden="true">‹</span> {t('providersPage.agents')}
              </button>
            </div>
            <div className="psplit-dscroll">
              {renderOtherSheets(activeId)}
              {!accounts || !listed ? (
                <p className="psplit-loading" role="status">
                  {t('agents.page.checking')}
                </p>
              ) : activeId === ADD_ID ? (
                renderAddDetail()
              ) : selectedCli ? (
                renderCliDetail(selectedCli[0], selectedCli[1])
              ) : selectedAcp ? (
                renderAcpDetail(selectedAcp)
              ) : null}
            </div>
            <div className="psplit-autoupd">
              <Row
                setting="providers.auto_update_idle"
                label={t('providerUpdate.autoIdleLabel')}
                chip={isRemote ? <span className="sbar-local-tag">{t('settings.scope.thisMac')}</span> : undefined}
                desc={
                  autoUpdateErr ? (
                    <span role="alert" title={autoUpdateErr}>
                      {plainError(t, autoUpdateErr)}
                    </span>
                  ) : (
                    t('providerUpdate.autoIdleDesc')
                  )
                }
                control={
                  <Switch
                    label={t('providerUpdate.autoIdleLabel')}
                    checked={autoUpdateIdle}
                    disabled={isRemote}
                    onChange={(v) => void setAutoUpdateIdle(v ? true : null)}
                  />
                }
              />
            </div>
          </div>
        </div>

        {file && (
          <div className="psplit-filebar" data-row="agentsFile">
            <span className="psplit-filelabel">{t('settingsRef.agentsFile')}</span>
            <span className="psplit-filepath" data-field="agents-toml-path">
              <code className="mono prv-file" title={file}>
                <bdi>{file}</bdi>
              </code>
              {pathNote && <span role="status"> · {pathNote}</span>}
            </span>
            <span className="psplit-fileacts">
              <button
                type="button"
                className="btn prv-ghost"
                aria-label={t('settingsRef.copyPath')}
                onClick={() => void copyText(file).then((ok) => setPathNote(t(ok ? 'agents.page.copied' : 'about.copyFailed')))}
              >
                {t('agents.page.copy')}
              </button>
              <button type="button" className="btn prv-ghost withicon" aria-label={t('agents.page.openFile')} onClick={openFile}>
                <StrokeIcon name="ext" size={14} />
                {t('settingsRef.open')}
              </button>
            </span>
          </div>
        )}
      </div>
    </div>
  );
}
