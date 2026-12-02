// Phase 3 PR 2: the one default for new sessions, Provider then Model then Thinking (replaces the old Default agent select).
// Three radio columns with one tab stop each; arrow keys move inside a column (and pick, as native radios do), Left and Right
// move to the next column's checked option. Shape after T3 Code's provider/model picker (idea only; no code is copied).
// What it writes is what the old rows wrote: `onboarding.default_agent`, `agents.new_session_defaults.all[kind]` for Claude and
// Codex (ModelPick's rule: a model change drops an effort the new model lacks) and `agents.acp_new_defaults[name]` for ACP.
import { PLAIN } from '../../plainText';
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import type { AcpRow, CoreClient } from '../../api';
import type { Key } from '../../i18n';
import { efforts, effortLabel, modelLabel, models, reportedLabel } from '../../picker/catalog';
import { Reset, SourceTag } from '../shell/Row';
import { useFeatureSetting } from '../useFeatureSetting';
import { DEFAULT_AGENT } from '../onboarding/state';
import { ACP_NEW_DEFAULTS, AGENTS_OFF, isOff, MODEL_NAME, modelChoices, MODELS_OFF, NEW_DEFAULTS, useCustomModels, type AgentCli, type ModelDefault } from '../agents/newDefaults';
import { sourceOf } from './defaults';
import { PINNED_ACP } from './providers';
import { ensureCheck, useAcpSigned } from './acpSignIn';
import './picker3.css';

type T = (key: Key, args?: Record<string, string | number>) => string;
const CUSTOM = '__custom';
export type PickerPage = 'team' | 'assistants' | 'usage';

type Opt = { id: string; label: string; word?: string; disabled?: boolean; pick: () => void };

/** One radiogroup. `checked` is an option id, or none (the group still has one tab stop, on its first option). */
function Column({ col, title, label, opts, checked, reset, note, children }: { col: 'provider' | 'model' | 'thinking'; title: string; label: string; opts: Opt[]; checked: string | null; reset?: ReactNode; note?: string; children?: ReactNode }) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const enabled = opts.map((o, i) => (o.disabled ? -1 : i)).filter((i) => i >= 0);
  const stop = opts.findIndex((o) => o.id === checked) >= 0 ? opts.findIndex((o) => o.id === checked) : (enabled[0] ?? -1);
  const go = (i: number) => {
    opts[i].pick();
    refs.current[i]?.focus();
  };
  const keys = (e: KeyboardEvent<HTMLDivElement>) => {
    const at = refs.current.findIndex((r) => r === document.activeElement);
    if (at < 0 || !enabled.length) return;
    const pos = enabled.indexOf(at);
    // Focus on a disabled option (a stored default that is not ready): Down enters the list at its first live option, Up at its last.
    const to = e.key === 'ArrowDown' ? enabled[pos < 0 ? 0 : (pos + 1) % enabled.length] : e.key === 'ArrowUp' ? enabled[pos < 0 ? enabled.length - 1 : (pos - 1 + enabled.length) % enabled.length] : e.key === 'Home' ? enabled[0] : e.key === 'End' ? enabled[enabled.length - 1] : -1;
    if (to >= 0) {
      e.preventDefault();
      return go(to);
    }
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    // The neighbouring column that has options: its checked option (the one tab stop) takes focus; nothing is written.
    const cols = [...(e.currentTarget.closest('.pk3-cols')?.querySelectorAll<HTMLElement>('[role="radiogroup"]') ?? [])];
    const step = e.key === 'ArrowLeft' ? -1 : 1;
    for (let i = cols.indexOf(e.currentTarget) + step; i >= 0 && i < cols.length; i += step) {
      const target = cols[i].querySelector<HTMLElement>('[role="radio"][tabindex="0"]');
      if (target) {
        e.preventDefault();
        return target.focus();
      }
    }
  };
  return (
    <div className="pk3-col" data-col={col}>
      <div className="pk3-h">
        {title}
        {reset}
      </div>
      {opts.length > 0 ? (
        <div className="pk3-opts" role="radiogroup" aria-label={label} onKeyDown={keys}>
          {opts.map((o, i) => (
            <button
              key={o.id}
              ref={(el) => void (refs.current[i] = el)}
              type="button"
              role="radio"
              className="pk3-o"
              aria-checked={o.id === checked}
              aria-disabled={o.disabled || undefined}
              tabIndex={i === stop ? 0 : -1}
              onClick={o.pick}
            >
              <span className="pk3-l">{o.label}</span>
              {o.word && <small className="pk3-w">{o.word}</small>}
            </button>
          ))}
        </div>
      ) : (
        <p className="pk3-note">{note}</p>
      )}
      {children}
    </div>
  );
}

export function DefaultPicker({ t, core, acp, known, onOpenPage, onOpenRow }: { t: T; core: CoreClient; acp: AcpRow[]; known?: string[]; onOpenPage: (page: PickerPage) => void; onOpenRow: (name: string) => void }) {
  const [agent, setAgent] = useFeatureSetting(DEFAULT_AGENT);
  const [off] = useFeatureSetting(AGENTS_OFF);
  const [stored, setStored] = useFeatureSetting(NEW_DEFAULTS);
  const [acpStored, setAcpStored] = useFeatureSetting(ACP_NEW_DEFAULTS);
  const [modelsOff] = useFeatureSetting(MODELS_OFF);
  const custom = useCustomModels(core); // a Codex list that arrives after the first draw is not "typed" (ModelPick's rule)
  const antigravitySigned = useAcpSigned(PINNED_ACP);
  const [typed, setTyping] = useState<string | null>(null); // the agent id whose model name is being typed
  const [draft, setDraft] = useState('');

  const cli = agent === 'claude' || agent === 'codex' ? (agent as AgentCli) : null;
  const acpName = agent.startsWith('acp:') ? agent.slice(4) : null;
  const row = acpName ? acp.find((r) => r.name === acpName) : undefined;
  const cur: ModelDefault = (cli ? stored.all[cli] : acpName ? acpStored[acpName] : null) ?? {};
  const write = (v: ModelDefault) => (cli ? setStored({ ...stored, all: { ...stored.all, [cli]: v } }) : acpName ? setAcpStored({ ...acpStored, [acpName]: v }) : undefined);

  // Provider column
  const approved = acp.filter((r) => r.acp && r.state === 'approved');
  const pinned = acp.find((r) => r.name === PINNED_ACP);
  useEffect(() => {
    if (pinned?.acp && pinned.state === 'approved' && !pinned.refused) ensureCheck(core, pinned);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once per approval of the pinned row
  }, [core, pinned?.name, pinned?.state, pinned?.hash]);
  const waiting = pinned?.acp && pinned.found_path && (pinned.state !== 'approved' ? t('picker3.approve') : antigravitySigned === false ? t('picker3.signIn') : undefined);
  const acpOpts = [...approved].sort((a, b) => Number(b.name === PINNED_ACP) - Number(a.name === PINNED_ACP));
  const providers: Opt[] = [
    { id: '', label: t('agents.new.lastUsed'), pick: () => setAgent('') },
    ...(['claude', 'codex'] as const).filter((v) => !off.includes(v)).map((v): Opt => ({ id: v, label: v === 'claude' ? 'Claude' : 'Codex', pick: () => setAgent(v) })),
    ...(pinned && !approved.includes(pinned) && waiting ? [{ id: `acp:${pinned.name}`, label: pinned.label, word: waiting, disabled: true, pick: () => onOpenRow(pinned.name) } satisfies Opt] : []),
    ...acpOpts.map((r): Opt => (r.name === PINNED_ACP && waiting ? { id: `acp:${r.name}`, label: r.label, word: waiting, disabled: true, pick: () => onOpenRow(r.name) } : { id: `acp:${r.name}`, label: r.label, pick: () => setAgent(`acp:${r.name}`) })),
    { id: 'terminal', label: t('providersPage.shell'), pick: () => setAgent('terminal') },
  ];
  const listed = providers.some((o) => o.id === agent);
  if (!listed) {
    // A stored value the list lacks keeps its place as the one checked option (today's words) and is never rewritten.
    const named = cli ? `${cli === 'claude' ? 'Claude' : 'Codex'} (${t('providersManage.off')})` : null;
    providers.splice(1, 0, acpName ? { id: agent, label: row?.label ?? agent, word: t('picker3.notReady'), disabled: true, pick: () => onOpenRow(acpName) } : { id: agent, label: named ?? agent, pick: () => setAgent(agent) });
  }

  const ready = providers.some((o) => o.id === agent && !o.disabled);
  // Model and Thinking columns
  const unset = t('agents.new.agentDefault');
  const listedModel = (m?: string) => !!cli && models(cli).some((o) => o.value === m);
  const typing = !!cli && typed === agent ? !custom[cli]?.some((m) => m.id === cur.model) : !!cli && !!cur.model && !listedModel(cur.model) && !custom[cli]?.some((m) => m.id === cur.model);
  const bad = typing && draft !== '' && !MODEL_NAME.test(draft);
  const store = (model?: string) => write({ model, effort: cli ? (efforts(cli, model ?? null).some((e) => e.value === cur.effort) ? cur.effort : undefined) : cur.effort });
  const pickModel = (v: string) => {
    setTyping(v === CUSTOM ? agent : null);
    setDraft('');
    store(v === CUSTOM ? undefined : v || undefined);
  };
  const modelOpts: Opt[] = [];
  let modelNote = t('picker3.followsAgent');
  if (cli) {
    modelNote = '';
    modelOpts.push({ id: '', label: unset, pick: () => pickModel('') });
    for (const o of modelChoices(cli, custom)) {
      if (o.value === null || (isOff(modelsOff, cli, o.value) && o.value !== cur.model)) continue;
      modelOpts.push({ id: o.value, label: isOff(modelsOff, cli, o.value) ? t('providers.offTag', { label: o.label }) : o.label, pick: () => pickModel(o.value!) });
    }
    modelOpts.push({ id: CUSTOM, label: t('agents.new.custom'), pick: () => pickModel(CUSTOM) });
  } else if (acpName) {
    modelNote = '';
    const all = row?.models ?? [];
    const mine = all.filter((m) => !modelsOff.acp?.[acpName]?.includes(m.value));
    const shown = (v: string) => {
      const label = all.find((m) => m.value === v)?.label ?? v;
      return modelsOff.acp?.[acpName]?.includes(v) ? t('providers.offTag', { label }) : label;
    };
    // Nothing reported yet: a line, not a control. Everything turned off by the owner is a different case (the list is not empty).
    if (!all.length && !cur.model) modelNote = t('picker3.signInModels');
    else {
      modelOpts.push({ id: '', label: unset, pick: () => store(undefined) });
      for (const m of mine) modelOpts.push({ id: m.value, label: m.label, pick: () => store(m.value) });
      if (cur.model && !mine.some((m) => m.value === cur.model)) modelOpts.push({ id: cur.model, label: shown(cur.model), pick: () => store(cur.model) });
    }
  } else if (agent === 'terminal') modelNote = t('picker3.noModel');
  const effortList = cli ? efforts(cli, cur.model ?? null).filter((o) => o.value !== null).map((o) => ({ value: o.value!, label: o.label })) : (row?.efforts ?? []);
  const effortOpts: Opt[] = cli || acpName ? [{ id: '', label: unset, pick: () => write({ ...cur, effort: undefined }) }, ...effortList.map((e): Opt => ({ id: e.value, label: e.label, pick: () => write({ ...cur, effort: e.value }) }))] : [];
  if (acpName && cur.effort && !effortList.some((e) => e.value === cur.effort)) effortOpts.push({ id: cur.effort, label: cur.effort, pick: () => write({ ...cur, effort: cur.effort }) });
  const source = (field: keyof ModelDefault) => (cli ? <SourceTag t={t} source={sourceOf(stored, cli, field, null, known ?? [])} /> : null);

  // The preview: the words the composer's chips use.
  const modelWord = !cur.model ? unset : cli ? modelLabel(cli, cur.model, modelChoices(cli, custom)) || reportedLabel(cli, cur.model) || cur.model : (row?.models?.find((m) => m.value === cur.model)?.label ?? cur.model);
  const effortWord = !cur.effort ? unset : cli ? effortLabel(cli, cur.model ?? null, cur.effort) : (row?.efforts?.find((e) => e.value === cur.effort)?.label ?? cur.effort);
  const chosen = providers.find((o) => o.id === agent);
  const preview = cli || acpName ? [cli === 'claude' ? 'Claude' : cli === 'codex' ? 'Codex' : (row?.label ?? chosen?.label ?? agent), modelWord, effortWord].join(' › ') : (chosen?.label ?? agent);
  const label = t('agents.new.agent');

  return (
    <div className="pk3" data-row="newDefaultAgent">
      <div className="pk3-cols">
        <Column col="provider" title={t('picker3.provider')} label={label} opts={providers} checked={agent} reset={<Reset t={t} label={label} show={agent !== ''} run={() => setAgent('')} />} />
        <Column col="model" title={t('picker3.model')} label={t('agents.new.model')} opts={modelOpts} checked={typing ? CUSTOM : (cur.model ?? (modelOpts.some((o) => o.id === '') ? '' : null))} note={modelNote} reset={<Reset t={t} label={t('agents.new.model')} show={!!cur.model} run={() => pickModel('')} />}>
          {typing && <input {...PLAIN} className="prv-inp mono" aria-label={t('agents.new.customName', { agent: cli === 'codex' ? 'Codex' : 'Claude' })} aria-invalid={bad} autoComplete="off" spellCheck={false} value={typed === agent ? draft : (cur.model ?? '')} onChange={(e) => (setTyping(agent), setDraft(e.target.value), store(MODEL_NAME.test(e.target.value) ? e.target.value : undefined))} />}
          {bad && (
            <p className="conflict" role="alert">
              {t('agents.new.customBad')}
            </p>
          )}
          {source('model')}
        </Column>
        <Column col="thinking" title={t('picker3.thinking')} label={t('agents.new.effort')} opts={effortOpts} checked={cur.effort ?? ''} note={modelNote} reset={<Reset t={t} label={t('agents.new.effort')} show={!!cur.effort} run={() => write({ ...cur, effort: undefined })} />}>
          {source('effort')}
        </Column>
      </div>
      {!ready && <p className="pk3-note">{t('picker3.pending')}</p>}
      <p className="pk3-prev" aria-live="polite" data-pk3="preview">
        {preview}
      </p>
      <p className="pk3-links">
        <button type="button" onClick={() => onOpenPage('team')}>{t('picker3.linkTeam')}</button>
        <button type="button" onClick={() => onOpenPage('assistants')}>{t('picker3.linkAssistants')}</button>
        <button type="button" onClick={() => onOpenPage('usage')}>{t('picker3.linkUsage')}</button>
      </p>
    </div>
  );
}
