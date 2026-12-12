// Ticket 391 & PR 1A Commit 6 (§4.10): what a new session starts with on the Providers page.
// NewSessionsCard renders Block 1 (Default agent, conditional Model/Effort sub-rows, Permissions) using the shell Row kit.
// ModelDefaults remains exported for per-project overrides in features/projects.tsx.
import { PLAIN } from '../../plainText';
import { useState } from 'react';
import { effortLabel, efforts, modelLabel, models, reportedLabel } from '../../picker/catalog';
import { basename } from '../../tree';
import { Reset, Row, Sec, Seg, Select, SourceTag, Why, type Source } from '../shell/Row';
import { useScope, useScopeOverrides } from '../shell/scope';
import { useFeatureSetting } from '../useFeatureSetting';
import { DEFAULT_AGENT } from '../onboarding/state';
import {
  ACP_NEW_DEFAULTS,
  AGENTS_OFF,
  isOff,
  MODEL_NAME,
  modelChoices,
  MODELS_OFF,
  NEW_DEFAULTS,
  useCustomModels,
  type AgentChoice,
  type AgentCli,
  type Defaults,
  type ModelDefault,
  type Stored,
} from '../agents/newDefaults';
import type { AcpRow, CoreClient } from '../../api';
import { ErrorLine } from '../../errors';
import { Ln, PINNED_ACP, type T } from './providers';
import { supportsAcceptEdits, type AgentPermissions } from './sections';

const CUSTOM = '__custom';
const DEFAULT_PERMISSION: AgentChoice = 'full-access';

function permissionLabel(t: T, agent: AgentCli, choice: AgentChoice): string {
  const shown = agent === 'codex' && choice === 'accept-edits' ? 'ask' : choice;
  if (shown === 'own') return t('agents.new.permOwn');
  if (shown === 'ask') return t('agents.new.permAsk');
  if (shown === 'accept-edits') return t('agents.new.permEdits');
  if (shown === 'auto') return t('mode.auto');
  return t(agent === 'codex' ? 'agents.new.permYolo' : 'mode.bypass permissions');
}

/** Label shown for the currently selected default agent in PageSummary or previews. */
export function defaultAgentSummary(t: T, agent: string, acp: AcpRow[], off: string[]): string {
  if (!agent) return t('agents.new.lastUsed');
  if (agent === 'terminal') return t('providersPage.shell');
  if (agent === 'claude' || agent === 'codex') {
    const label = agent === 'claude' ? 'Claude' : 'Codex';
    return off.includes(agent) ? `${label} (${t('providersManage.off')})` : label;
  }
  if (agent.startsWith('acp:')) {
    const name = agent.slice(4);
    const row = acp.find((r) => r.name === name);
    return row?.label ?? name;
  }
  return agent;
}

/** Block 1 of Settings > Providers (§4.10): Default agent Select + conditional Model/Effort sub-rows + Permissions. */
export function NewSessionsCard({
  t,
  core,
  acp,
  known = [],
  perms,
  permLoadError,
  onSetPermission,
}: {
  t: T;
  core: CoreClient;
  acp: AcpRow[];
  known?: string[];
  perms: AgentPermissions | null;
  permLoadError?: unknown;
  onSetPermission: (agent: AgentCli, choice: string) => Promise<void>;
}) {
  const { project: scopeProject, setProject, announce, isRemote, machineReadOnly } = useScope();
  const [agent, setAgent] = useFeatureSetting(DEFAULT_AGENT);
  const [off] = useFeatureSetting(AGENTS_OFF);
  const [stored, setStored] = useFeatureSetting(NEW_DEFAULTS);
  const [acpStored, setAcpStored] = useFeatureSetting(ACP_NEW_DEFAULTS);
  const [modelsOff] = useFeatureSetting(MODELS_OFF);
  const custom = useCustomModels(core);
  const [typed, setTyping] = useState<string | null>(null);
  const [draft, setDraft] = useState('');
  const [permError, setPermError] = useState<unknown>('');

  const cli = agent === 'claude' || agent === 'codex' ? (agent as AgentCli) : null;
  const acpName = agent.startsWith('acp:') ? agent.slice(4) : null;
  const row = acpName ? acp.find((r) => r.name === acpName) : undefined;
  const scopedCli = !!(scopeProject && cli);
  const allVal: ModelDefault = cli ? (stored.all[cli] ?? {}) : {};
  const own: ModelDefault = scopedCli ? (stored.projects[scopeProject]?.[cli!] ?? {}) : {};
  const cur: ModelDefault = cli
    ? scopedCli
      ? { model: own.model ?? allVal.model, effort: own.effort ?? allVal.effort }
      : allVal
    : acpName
      ? (acpStored[acpName] ?? {})
      : {};

  const writeProjectCli = (next: ModelDefault) => {
    if (!scopeProject || !cli) return;
    const cleaned: ModelDefault = {
      ...(next.model ? { model: next.model } : {}),
      ...(next.effort ? { effort: next.effort } : {}),
    };
    const proj = stored.projects[scopeProject] ?? {};
    const { [cli]: _old, ...restCli } = proj;
    const nextProj = cleaned.model || cleaned.effort ? { ...restCli, [cli]: cleaned } : restCli;
    const { [scopeProject]: _oldP, ...restProjects } = stored.projects;
    setStored({
      ...stored,
      projects: Object.keys(nextProj).length ? { ...restProjects, [scopeProject]: nextProj } : restProjects,
    });
  };
  const write = (v: ModelDefault) => {
    if (scopedCli) writeProjectCli(v);
    else if (cli) setStored({ ...stored, all: { ...stored.all, [cli]: v } });
    else if (acpName) setAcpStored({ ...acpStored, [acpName]: v });
  };

  const projOverrides = scopeProject ? stored.projects[scopeProject] : undefined;
  const overrideCount = scopeProject
    ? (['claude', 'codex'] as const).reduce(
        (n, k) => n + Number(!!projOverrides?.[k]?.model) + Number(!!projOverrides?.[k]?.effort),
        0,
      )
    : 0;
  useScopeOverrides('providers.defaults', overrideCount, () => {
    if (!scopeProject || !stored.projects[scopeProject]) return;
    const { [scopeProject]: _gone, ...rest } = stored.projects;
    setStored({ ...stored, projects: rest });
  });

  // Agent select options: "Last used", enabled Claude/Codex, approved ACP (pinned first, then by label), Plain shell.
  const approvedAcp = [...acp.filter((r) => r.acp && r.state === 'approved')].sort(
    (a, b) => Number(b.name === PINNED_ACP) - Number(a.name === PINNED_ACP) || a.label.localeCompare(b.label),
  );
  const agentOptions: { value: string; label: string }[] = [
    { value: '', label: t('agents.new.lastUsed') },
    ...(['claude', 'codex'] as const)
      .filter((v) => !off.includes(v))
      .map((v) => ({ value: v, label: v === 'claude' ? 'Claude' : 'Codex' })),
    ...approvedAcp.map((r) => ({ value: `acp:${r.name}`, label: r.label })),
    { value: 'terminal', label: t('providersPage.shell') },
  ];
  // Preserve a stored value that is currently turned off or unapproved without rewriting localStorage.
  const storedMissing = agent !== '' && !agentOptions.some((o) => o.value === agent);
  if (storedMissing) {
    const label = cli
      ? `${cli === 'claude' ? 'Claude' : 'Codex'} (${t('providersManage.off')})`
      : acpName
        ? `${row?.label ?? agent} (${t('picker3.notReady')})`
        : agent;
    agentOptions.splice(1, 0, { value: agent, label });
  }

  // Model & effort options for a specific agent (hidden when "Last used" or "Plain shell").
  const unset = t(scopedCli ? 'agents.new.inherit' : 'agents.new.agentDefault');
  const typingKey = `${scopeProject}:${agent}`;
  const listedModel = (m?: string) => !!cli && models(cli).some((o) => o.value === m);
  const typing =
    !!cli &&
    (typed === typingKey
      ? !custom[cli]?.some((m) => m.id === cur.model)
      : !!cur.model && !listedModel(cur.model) && !custom[cli]?.some((m) => m.id === cur.model));
  const badCustom = typing && draft !== '' && !MODEL_NAME.test(draft);

  const storeModel = (model?: string) => {
    if (scopedCli && cli) {
      const effectiveModel = model ?? allVal.model ?? null;
      const keptEffort = own.effort && efforts(cli, effectiveModel).some((e) => e.value === own.effort) ? own.effort : undefined;
      writeProjectCli({ model, effort: keptEffort });
      return;
    }
    write({
      model,
      effort: cli
        ? efforts(cli, model ?? null).some((e) => e.value === cur.effort)
          ? cur.effort
          : undefined
        : cur.effort,
    });
  };
  const pickModel = (v: string) => {
    setTyping(v === CUSTOM ? typingKey : null);
    setDraft('');
    storeModel(v === CUSTOM ? undefined : v || undefined);
  };
  const resetModel = () => {
    pickModel('');
    if (scopedCli) announce(t('settings.scope.resetAnnounced', { label: t('providers.modelOne') }));
  };
  const storeEffort = (effort?: string) => {
    if (scopedCli) writeProjectCli({ model: own.model, effort });
    else write({ ...cur, effort });
  };
  const resetEffort = () => {
    storeEffort(undefined);
    if (scopedCli) announce(t('settings.scope.resetAnnounced', { label: t('agents.new.effort') }));
  };

  const cliModels = cli
    ? modelChoices(cli, custom).filter((o) => o.value !== null && (!isOff(modelsOff, cli, o.value) || o.value === cur.model))
    : [];
  const acpAllModels = row?.models ?? [];
  const acpShownModels = acpName
    ? acpAllModels.filter((m) => !modelsOff.acp?.[acpName]?.includes(m.value) || m.value === cur.model)
    : [];
  const showModelRow = !!cli || !!acpName;

  const rawEfforts = cli
    ? efforts(cli, cur.model ?? null)
        .filter((o) => o.value !== null)
        .map((o) => ({ value: o.value!, label: o.label }))
    : acpName
      ? (row?.efforts ?? [])
      : [];
  const effortChoices: [string, string][] = rawEfforts.length
    ? [
        ['', unset],
        ...rawEfforts.map((e): [string, string] => [e.value, e.label]),
        ...(acpName && cur.effort && !rawEfforts.some((e) => e.value === cur.effort)
          ? [[cur.effort, cur.effort] as [string, string]]
          : []),
      ]
    : [];
  const showEffortRow = showModelRow && effortChoices.length > 0;

  // Preview sentence under Default agent when a specific agent is chosen (§4.10).
  const agentName = cli === 'claude' ? 'Claude' : cli === 'codex' ? 'Codex' : (row?.label ?? agentOptions.find((o) => o.value === agent)?.label ?? agent);
  const modelWord = !cur.model
    ? t('agents.new.agentDefault')
    : cli
      ? modelLabel(cli, cur.model, modelChoices(cli, custom)) || reportedLabel(cli, cur.model) || cur.model
      : (row?.models?.find((m) => m.value === cur.model)?.label ?? cur.model);
  const effortWord = !cur.effort
    ? ''
    : cli
      ? effortLabel(cli, cur.model ?? null, cur.effort)
      : (row?.efforts?.find((e) => e.value === cur.effort)?.label ?? cur.effort);
  const previewValue =
    cli || acpName
      ? [agentName, modelWord, effortWord].filter(Boolean).join(' · ')
      : agentName;
  const agentDesc = agent === '' ? t('providersPage.lastUsedDesc') : t('providersPage.startsWith', { value: previewValue });

  const modelSource: Source | null = !cli
    ? null
    : scopedCli
      ? own.model
        ? { from: 'set', project: scopeProject }
        : sourceOf(stored, cli, 'model', scopeProject, known)
      : sourceOf(stored, cli, 'model', null, known);
  const effortSource: Source | null = !cli
    ? null
    : scopedCli
      ? own.effort
        ? { from: 'set', project: scopeProject }
        : sourceOf(stored, cli, 'effort', scopeProject, known)
      : sourceOf(stored, cli, 'effort', null, known);
  const ownNote = (src: Source | null) =>
    !scopeProject && src?.from === 'project' && src.paths.length > 0 ? (
      <div className="ns-own">
        <span>{t(src.paths.length === 1 ? 'settings.scope.ownValue.one' : 'settings.scope.ownValue.other', { n: src.paths.length })}</span>
        <button type="button" className="ns-own-go" onClick={() => setProject(src.paths[0])}>
          {basename(src.paths[0])}
        </button>
      </div>
    ) : null;

  // Permissions logic: only writes a single CLI agent when one is explicitly chosen as Default agent;
  // when "Last used", ACP, or Plain shell is chosen, shows a read-only per-agent summary (per-agent selects live in each agent's detail pane).
  const canAcceptEdits = cli ? supportsAcceptEdits(perms, cli) : true;
  const fullLocked = perms?.allow_full_access === false;
  const claudeBlocked = cli === 'claude' && !!perms?.claude_bypass_disabled;
  const bypassBlocked = fullLocked || claudeBlocked;
  const whyText = fullLocked ? t('providersManage.fullLocked') : claudeBlocked ? t('providersManage.bypassOff') : '';
  const permValue = cli && perms ? (!canAcceptEdits && perms[cli] === 'accept-edits' ? 'ask' : perms[cli]) : '';
  const writePerm = (choice: string) => {
    if (!cli) return;
    setPermError('');
    void onSetPermission(cli, choice).catch(setPermError);
  };
  const activePermError = permError || permLoadError;
  const permSummary = perms
    ? (['claude', 'codex'] as const)
        .filter((v) => !off.includes(v))
        .map((v) => `${v === 'claude' ? 'Claude' : 'Codex'}: ${permissionLabel(t, v, perms[v])}`)
        .join(' · ')
    : '';

  const modelExtra = (
    <>
      {typing && (
        <div className="ns-custom">
          <input
            {...PLAIN}
            className="sinp mono"
            aria-label={t('agents.new.customName', { agent: cli === 'codex' ? 'Codex' : 'Claude' })}
            aria-invalid={badCustom}
            autoComplete="off"
            spellCheck={false}
            value={typed === typingKey ? draft : (cur.model ?? '')}
            onChange={(e) => {
              const v = e.target.value;
              setTyping(typingKey);
              setDraft(v);
              storeModel(MODEL_NAME.test(v) ? v : undefined);
            }}
          />
          {badCustom && (
            <p className="conflict" role="alert">
              {t('agents.new.customBad')}
            </p>
          )}
        </div>
      )}
      {ownNote(modelSource)}
    </>
  );

  return (
    <Sec id="h-new-sessions" title={t('providersPage.newSessions')} scopeTag={scopeProject && !cli ? t('shell.scope.all') : undefined}>
      <Row
        setting="newDefaultAgent"
        label={t('agents.new.agent')}
        desc={agentDesc}
        chip={
          isRemote ? (
            <span className="sbar-local-tag">{t('settings.scope.thisMac')}</span>
          ) : scopeProject && cli ? (
            <span className="ssrc" data-source="all">{t('shell.scope.all')}</span>
          ) : undefined
        }
        reset={!isRemote && <Reset t={t} label={t('agents.new.agent')} show={agent !== ''} run={() => setAgent('')} />}
        control={
          <Select label={t('agents.new.agent')} value={agent} disabled={isRemote} onChange={setAgent}>
            {agentOptions.map((o) => (
              <option key={o.value || '__last'} value={o.value}>
                {o.label}
              </option>
            ))}
          </Select>
        }
      />
      {showModelRow && (
        <Row
          setting="newDefaultModel"
          sub
          label={t('providers.modelOne')}
          desc={acpName && !acpAllModels.length && !cur.model ? t('picker3.signInModels') : undefined}
          chip={isRemote ? <span className="sbar-local-tag">{t('settings.scope.thisMac')}</span> : cli ? <SourceTag t={t} source={modelSource} /> : undefined}
          reset={!isRemote && <Reset t={t} label={t('providers.modelOne')} show={scopedCli ? !!own.model : !!cur.model} run={resetModel} />}
          control={
            cli ? (
              <Select label={t('providers.modelOne')} value={typing ? CUSTOM : (cur.model ?? '')} disabled={isRemote} onChange={pickModel}>
                <option value="">{unset}</option>
                {cliModels.map((o) => (
                  <option key={o.value!} value={o.value!}>
                    {isOff(modelsOff, cli, o.value) ? t('providers.offTag', { label: o.label }) : o.label}
                  </option>
                ))}
                <option value={CUSTOM}>{t('agents.new.custom')}</option>
              </Select>
            ) : acpAllModels.length > 0 || cur.model ? (
              <Select label={t('providers.modelOne')} value={cur.model ?? ''} disabled={isRemote} onChange={(v) => storeModel(v || undefined)}>
                <option value="">{unset}</option>
                {acpShownModels.map((m) => (
                  <option key={m.value} value={m.value}>
                    {modelsOff.acp?.[acpName!]?.includes(m.value) ? t('providers.offTag', { label: m.label }) : m.label}
                  </option>
                ))}
                {cur.model && !acpShownModels.some((m) => m.value === cur.model) && (
                  <option value={cur.model}>{cur.model}</option>
                )}
              </Select>
            ) : null
          }
          extra={typing || (!scopeProject && modelSource?.from === 'project') ? modelExtra : undefined}
        />
      )}
      {showEffortRow && (
        <Row
          setting="newDefaultEffort"
          sub
          label={t('agents.new.effort')}
          chip={isRemote ? <span className="sbar-local-tag">{t('settings.scope.thisMac')}</span> : cli ? <SourceTag t={t} source={effortSource} /> : undefined}
          reset={
            !isRemote && (
              <Reset
                t={t}
                label={t('agents.new.effort')}
                show={scopedCli ? !!own.effort : !!cur.effort}
                run={resetEffort}
              />
            )
          }
          control={
            effortChoices.length <= 4 ? (
              <Seg
                name="new-default-effort"
                label={t('agents.new.effort')}
                value={cur.effort ?? ''}
                options={effortChoices}
                disabled={isRemote}
                onChange={(v) => storeEffort(v || undefined)}
              />
            ) : (
              <Select
                label={t('agents.new.effort')}
                value={cur.effort ?? ''}
                disabled={isRemote}
                onChange={(v) => storeEffort(v || undefined)}
              >
                {effortChoices.map(([v, lbl]) => (
                  <option key={v || '__default'} value={v}>
                    {lbl}
                  </option>
                ))}
              </Select>
            )
          }
          extra={ownNote(effortSource) ?? undefined}
        />
      )}
      {cli ? (
        <Row
          setting="newDefaultPermissions"
          label={t('providersManage.permission')}
          desc={t('providersManage.permissionNote')}
          chip={
            isRemote ? (
              <span className="sbar-local-tag">{t('settings.scope.thisMac')}</span>
            ) : scopeProject ? (
              <span className="ssrc" data-source="all">{t('shell.scope.all')}</span>
            ) : undefined
          }
          why={whyText ? <Why id="why-new-bypass" reason={whyText} /> : undefined}
          reset={
            perms && !isRemote && !machineReadOnly ? (
              <Reset
                t={t}
                label={t('providersManage.permission')}
                show={!bypassBlocked && permValue !== DEFAULT_PERMISSION}
                run={() => writePerm(DEFAULT_PERMISSION)}
              />
            ) : undefined
          }
          control={
            perms ? (
              <Select
                label={t('providersManage.permission')}
                describedBy={bypassBlocked ? 'why-new-bypass' : undefined}
                value={permValue}
                disabled={isRemote || machineReadOnly}
                onChange={writePerm}
              >
                <option value="own">{t('agents.new.permOwn')}</option>
                <option value="ask">{t('agents.new.permAsk')}</option>
                {canAcceptEdits && <option value="accept-edits">{t('agents.new.permEdits')}</option>}
                <option value="auto">{t('mode.auto')}</option>
                <option value="full-access" disabled={bypassBlocked}>
                  {t('agents.new.permYolo')}
                </option>
              </Select>
            ) : null
          }
          extra={activePermError ? <ErrorLine t={t} error={activePermError} /> : undefined}
        />
      ) : (
        <Row
          setting="newDefaultPermissions"
          label={t('providersManage.permission')}
          desc={t('providersPage.permissionPerAgent')}
          control={
            permSummary ? (
              <span className="psplit-perm-summary" data-field="permission-summary">
                {permSummary}
              </span>
            ) : null
          }
          extra={permLoadError ? <ErrorLine t={t} error={permLoadError} /> : undefined}
        />
      )}
    </Sec>
  );
}

/** 모델 and 생각 수준 of one agent's 새 세션 기본값: for all projects (Providers), or for `project` (ticket 1040: its page on
 *  Settings > Projects, which draws one reset for the pair and no source tags). */
export function ModelDefaults({ t, core, kind, name, project = null, known = [] }: { t: T; core: CoreClient; kind: AgentCli; name: string; project?: string | null; known?: string[] }) {
  const [stored, setStored] = useFeatureSetting(NEW_DEFAULTS);
  const here: Defaults = (project ? stored.projects[project] : stored.all) ?? {};
  const write = (next: Defaults) => setStored(project ? { ...stored, projects: { ...stored.projects, [project]: next } } : { ...stored, all: next });
  // shortcut: a project cannot force "the agent's own default" over an all-projects model; add a value for it when someone asks.
  const unset = t(project ? 'agents.new.inherit' : 'agents.new.agentDefault');
  const source = (field: keyof ModelDefault) => (project ? null : sourceOf(stored, kind, field, project, known));
  return <ModelPick key={`${project ?? ''}:${kind}`} t={t} core={core} kind={kind} name={name} value={here[kind] ?? {}} unset={unset} tag={project ? '' : t('providersPage.perProject')} sources={{ model: source('model'), effort: source('effort') }} onChange={(v) => write({ ...here, [kind]: v })} />;
}

/** Ticket 518: where `kind`'s `field` comes from with `project` (null: All projects) in view; null when set right here.
 *  Under All projects an unset field shows nothing, as its select already says "Agent default". `known`: the window's
 *  projects; a leftover override of a removed project is left out (its scope cannot be opened) but never deleted. */
export function sourceOf(stored: Stored, kind: AgentCli, field: keyof ModelDefault, project: string | null, known: string[]): Source | null {
  if (project) return stored.projects[project]?.[kind]?.[field] ? null : stored.all[kind]?.[field] ? { from: 'all' } : { from: 'default' };
  const paths = Object.keys(stored.projects).filter((p) => known.includes(p) && stored.projects[p][kind]?.[field]);
  return paths.length ? { from: 'project', paths } : null;
}

/** One agent's model and effort, and the name field when the model is typed. */
function ModelPick({ t, core, kind, name, value, unset, tag, sources, onChange }: { t: T; core: CoreClient; kind: AgentCli; name: string; value: ModelDefault; unset: string; tag: string; sources: Record<keyof ModelDefault, Source | null>; onChange: (v: ModelDefault) => void }) {
  const [off] = useFeatureSetting(MODELS_OFF);
  const listed = (m?: string) => models(kind).some((o) => o.value === m);
  const custom = useCustomModels(core); // ticket 358
  const [typed, setTyping] = useState(!!value.model && !listed(value.model));
  // The stored ids arrive after the first draw: one of them is a row of the list, not a typed name.
  const typing = typed && !custom[kind]?.some((m) => m.id === value.model);
  const [draft, setDraft] = useState(value.model ?? '');
  const bad = typing && draft !== '' && !MODEL_NAME.test(draft);
  const store = (model?: string) => onChange({ model, effort: efforts(kind, model ?? null).some((e) => e.value === value.effort) ? value.effort : undefined });
  // An empty or refused name clears what was stored: the field and the next launch must say the same thing.
  const pick = (v: string) => {
    setTyping(v === CUSTOM);
    setDraft('');
    store(v === CUSTOM ? undefined : v || undefined);
  };
  const type = (v: string) => {
    setDraft(v);
    store(MODEL_NAME.test(v) ? v : undefined);
  };
  const scoped = tag && <span className="prv-scope">{tag}</span>;
  return (
    <>
      <div data-row="newDefaultModel">
        <Ln k={t('providers.modelOne')} reset={<Reset t={t} label={`${t('agents.new.model')} · ${name}`} show={!!tag && !!value.model} run={() => pick('')} />}>
          <Select label={`${t('agents.new.model')} · ${name}`} value={typing ? CUSTOM : (value.model ?? '')} onChange={pick}>
            <option value="">{unset}</option>
            {/* Ticket 357: a model turned off leaves this list, except the one stored here: it keeps working, marked, until changed. */}
            {modelChoices(kind, custom)
              .filter((o) => o.value !== null && (!isOff(off, kind, o.value) || o.value === value.model))
              .map((o) => (
                <option key={o.value} value={o.value!}>
                  {isOff(off, kind, o.value) ? t('providers.offTag', { label: o.label }) : o.label}
                </option>
              ))}
            <option value={CUSTOM}>{t('agents.new.custom')}</option>
          </Select>
          {typing && <input {...PLAIN} className="prv-inp mono" aria-label={t('agents.new.customName', { agent: name })} aria-invalid={bad} autoComplete="off" spellCheck={false} value={draft} onChange={(e) => type(e.target.value)} />}
          {scoped}
          <SourceTag t={t} source={sources.model} />
        </Ln>
        {bad && (
          <p className="conflict" role="alert">
            {t('agents.new.customBad')}
          </p>
        )}
      </div>
      <div data-row="newDefaultEffort">
        <Ln k={t('agents.new.effort')} reset={<Reset t={t} label={`${t('agents.new.effort')} · ${name}`} show={!!tag && !!value.effort} run={() => onChange({ ...value, effort: undefined })} />}>
          <Select label={`${t('agents.new.effort')} · ${name}`} value={value.effort ?? ''} onChange={(e) => onChange({ ...value, effort: e || undefined })}>
            <option value="">{unset}</option>
            {efforts(kind, value.model ?? null)
              .filter((o) => o.value !== null)
              .map((o) => (
                <option key={o.value} value={o.value!}>
                  {o.label}
                </option>
              ))}
          </Select>
          {scoped}
          <SourceTag t={t} source={sources.effort} />
        </Ln>
      </div>
    </>
  );
}
