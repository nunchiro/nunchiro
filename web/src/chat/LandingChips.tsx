// The start screen's session controls: the project, a new worktree, the agent with its model and effort, and Claude's
// permission mode. A pick is for the next start only (landing.ts holds it); nothing is sent until that start.
import { useEffect, useRef, useState, type KeyboardEvent as ReactKey, type ReactNode } from 'react';
import type { AcpRow, CoreClient } from '../api';
import { Icon } from '../icons/Icon';
import type { T } from '../i18n';
import { askAddProject, startChoice, type QuickKind } from '../NewSession';
import { effortLabel, efforts, modelText, type Option, type Pick } from '../picker/catalog';
import { acpRows } from '../picker/Picker';
import type { AgentPermissions } from '../settings/accounts/sections';
import { AGENTS_OFF, isOff, modelChoices, MODELS_OFF, newDefaults, readPermissions, useCustomModels, type AgentChoice } from '../settings/agents/newDefaults';
import { useFeatureSetting } from '../settings/useFeatureSetting';
import { AgentLogo } from '../tree/AgentLogo';
import { basename } from '../tree';
import type { AgentKind, Session } from '../types';
import { agentName } from './conversation';
import { pickLanding, type LandingPicks } from './landing';
import { MODES, SKIP, type Mode } from './perm-chip';
import './perm-chip.css';
import '../picker/picker.css';
import './landing-chips.css';

const ITEMS = '[role="menuitemradio"], [role="menuitem"]';

type MenuProps = {
  wrap: string;
  chip: string;
  menu: string;
  label: string;
  menuLabel: string;
  title: string;
  disabled: boolean;
  onOpen?: () => void;
  face: ReactNode;
  children: (close: () => void) => ReactNode;
};

/** A chip and the list above it, with the composer pickers' keys: arrows, Home and End move; Esc and Tab close. */
function ChipMenu({ wrap, chip, menu, label, menuLabel, title, disabled, onOpen, face, children }: MenuProps) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLSpanElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const items = () => [...(root.current?.querySelectorAll<HTMLElement>(ITEMS) ?? [])];
  // Focus comes back to the chip only when it was in the list: a pointer pick leaves it in the message box.
  const close = () => {
    if (root.current?.contains(document.activeElement)) trigger.current?.focus();
    setOpen(false);
  };
  const show = (keyboard: boolean) => {
    setOpen(true);
    onOpen?.();
    if (keyboard) setTimeout(() => (root.current?.querySelector<HTMLElement>('[role="menuitemradio"][aria-checked="true"]') ?? items()[0])?.focus(), 0);
  };
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => !root.current?.contains(e.target as Node) && setOpen(false);
    const esc = (e: KeyboardEvent) => e.code === 'Escape' && !e.isComposing && (e.preventDefault(), close());
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('keydown', esc);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      document.removeEventListener('keydown', esc);
    };
  }, [open]); // eslint-disable-line react-hooks/exhaustive-deps
  const keys = (e: ReactKey) => {
    const all = items();
    const at = all.indexOf(document.activeElement as HTMLElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: all.length - 1 }[e.code];
    if (to !== undefined) (e.preventDefault(), all[(to + all.length) % all.length]?.focus());
    else if (e.code === 'Tab') close();
    else if ((e.code === 'Enter' || e.code === 'NumpadEnter' || e.code === 'Space') && at >= 0) (e.preventDefault(), all[at].click());
  };
  return (
    <span className={wrap} ref={root}>
      <button
        ref={trigger}
        type="button"
        className={chip}
        aria-label={label}
        title={title}
        aria-haspopup="menu"
        aria-expanded={open}
        disabled={disabled}
        onMouseDown={(e) => e.preventDefault()}
        onClick={(e) => (open ? close() : show(e.detail === 0))}
        onKeyDown={(e) => (e.code === 'ArrowDown' || e.code === 'ArrowUp') && (e.preventDefault(), show(true))}
      >
        {face}
      </button>
      {open && (
        <div className={menu} role="menu" aria-label={menuLabel} onKeyDown={keys} onMouseDown={(e) => e.preventDefault()}>
          {children(close)}
        </div>
      )}
    </span>
  );
}

function Choice({ checked, onPick, children, data }: { checked: boolean; onPick: () => void; children: ReactNode; data?: string }) {
  return (
    <div role="menuitemradio" aria-checked={checked} tabIndex={-1} data-value={data} onClick={onPick}>
      {children}
      <span className="pk-tick" aria-hidden>
        {checked ? '✓' : ''}
      </span>
    </div>
  );
}

export function ProjectChip({ t, projects, project, selected, disabled }: { t: T; projects: string[]; project: string; selected: string | null; disabled: boolean }) {
  const name = basename(project);
  return (
    <ChipMenu
      wrap="pk-anchor"
      chip="chip pk-chip lc-project"
      menu="pk-menu lc-menu lc-left"
      label={`${t('composer.landing.project')} · ${name}`}
      menuLabel={t('composer.landing.project')}
      title={project}
      disabled={disabled}
      face={
        <>
          <Icon name="project" size={12} /> <span className="lc-name">{name}</span> <Icon name="triangle-down" size={12} />
        </>
      }
    >
      {(close) => (
        <>
          {projects.map((p) => (
            <Choice key={p} data={p} checked={p === project} onPick={() => (pickLanding({ project: { path: p, over: selected } }), close())}>
              <span className="pk-lab" title={p}>
                {basename(p)}
              </span>
            </Choice>
          ))}
          <div role="separator" className="pk-sep" />
          <div role="menuitem" tabIndex={-1} onClick={() => (close(), askAddProject())}>
            <Icon name="plus" size={12} />
            <span className="pk-lab">{t('composer.landing.addFolder')}</span>
          </div>
        </>
      )}
    </ChipMenu>
  );
}

export function WorktreeChip({ t, on, disabled }: { t: T; on: boolean; disabled: boolean }) {
  return (
    <button type="button" className="chip pk-chip lc-worktree" aria-pressed={on} title={t('newtab.placeWorktreeTip')} disabled={disabled} onMouseDown={(e) => e.preventDefault()} onClick={() => pickLanding({ worktree: !on })}>
      <Icon name="git-branch" size={12} /> {t('composer.landing.worktree')}
    </button>
  );
}

type AgentProps = { core: CoreClient; connected: boolean; t: T; ordered: Session[]; project: string; kind: QuickKind; picks: LandingPicks; disabled: boolean };

/** The agents a session can start on here, and the models and levels of the one chosen (Default first, as the pickers). */
function useAgentChoices({ core, connected, ordered, project, kind, picks }: AgentProps) {
  const [off] = useFeatureSetting(MODELS_OFF);
  const [agentsOff] = useFeatureSetting(AGENTS_OFF);
  const [opened, setOpened] = useState(0);
  const custom = useCustomModels(core, opened);
  const [acp, setAcp] = useState<AcpRow[]>([]);
  useEffect(() => {
    if (!connected) return;
    let live = true;
    // A failed listing leaves Claude and Codex; the next opening reads it again.
    acpRows(core, opened > 0).then((rows) => live && setAcp(rows), () => {});
    return () => void (live = false);
  }, [core, connected, opened]);
  const entry = kind.startsWith('acp:') ? kind.slice(4) : undefined;
  const row = acp.find((r) => r.name === entry);
  const base: AgentKind = entry === undefined ? (kind as AgentKind) : 'acp';
  const who = row?.label ?? (base === 'shell' ? '' : agentName(base, entry));
  const now = startChoice(ordered, null, kind, project, picks);
  const all: Option[] = base === 'acp' ? [{ value: null, label: '' }, ...(row?.models ?? [])] : base === 'shell' ? [] : modelChoices(base, custom);
  const models = all.filter((o) => o.value === now.model || !isOff(off, base, o.value, row?.name));
  const levels: Option[] = base === 'acp' ? (row?.efforts?.length ? [{ value: null, label: '' }, ...row.efforts] : []) : base === 'shell' ? [] : efforts(base, now.model);
  const agents: { kind: QuickKind; label: string }[] = [
    ...(['claude', 'codex'] as const).filter((k) => !agentsOff.includes(k)).map((k) => ({ kind: k, label: agentName(k) })),
    ...acp.map((r) => ({ kind: `acp:${r.name}` as const, label: r.label })),
  ];
  return { agents, models, levels, now, base, who, reload: () => setOpened((n) => n + 1) };
}

export function AgentChip(props: AgentProps) {
  const { t, kind, disabled } = props;
  const { agents, models, levels, now, base, who: named, reload } = useAgentChoices(props);
  const who = kind === 'shell' ? t('newtab.terminal') : named;
  const effortWord = now.effort ? (base === 'acp' ? (levels.find((o) => o.value === now.effort)?.label ?? now.effort) : effortLabel(base, now.model, now.effort)) : '';
  const text = [base === 'acp' ? [who, models.find((o) => o.value === now.model)?.label || now.model].filter(Boolean).join(' · ') : modelText(who, base, now.model, models), effortWord].filter(Boolean).join(' · ');
  const label = (o: Option) => (o.value === null ? t('mw.picker.defaultRow') : o.label);
  const pickModel = (model: Pick) => {
    const keeps = base === 'acp' || base === 'shell' || props.picks.effort === undefined || efforts(base, model).some((o) => o.value === props.picks.effort);
    pickLanding({ kind, model, ...(keeps ? {} : { effort: undefined }) });
  };
  return (
    <ChipMenu
      wrap="pk-anchor"
      chip="chip pk-chip lc-agent"
      menu="pk-menu lc-menu"
      label={`${t('composer.landing.agentMenu')} · ${text}`}
      menuLabel={t('composer.landing.agentMenu')}
      title={text}
      disabled={disabled}
      onOpen={reload}
      face={
        <>
          <span className="lc-name">{text}</span> <Icon name="triangle-down" size={12} />
        </>
      }
    >
      {() => (
        <>
          <div role="group" aria-label={t('composer.landing.agent')}>
            <div className="pk-group" aria-hidden="true">{t('composer.landing.agent')}</div>
            {agents.map((a) => (
              <Choice key={a.kind} data={a.kind} checked={a.kind === kind} onPick={() => a.kind !== kind && pickLanding({ kind: a.kind, model: undefined, effort: undefined, mode: undefined })}>
                <AgentLogo kind={a.kind.startsWith('acp:') ? 'acp' : (a.kind as 'claude' | 'codex')} name={a.kind.startsWith('acp:') ? a.label : undefined} />
                <span className="pk-lab">{a.label}</span>
              </Choice>
            ))}
          </div>
          {models.length > 0 && (
            <div role="group" aria-label={t('providers.modelOne')}>
              <div className="pk-group" aria-hidden="true">{t('providers.modelOne')}</div>
              {models.map((o) => (
                <Choice key={o.value ?? ''} data={o.value ?? ''} checked={o.value === now.model} onPick={() => pickModel(o.value)}>
                  <span className="pk-lab">{label(o)}</span>
                </Choice>
              ))}
            </div>
          )}
          {levels.length > 0 && (
            <div role="group" aria-label={t('composer.landing.effort')}>
              <div className="pk-group" aria-hidden="true">{t('composer.landing.effort')}</div>
              {levels.map((o) => (
                <Choice key={o.value ?? ''} data={o.value ?? ''} checked={o.value === now.effort} onPick={() => pickLanding({ kind, effort: o.value })}>
                  <span className="pk-lab">{label(o)}</span>
                </Choice>
              ))}
            </div>
          )}
        </>
      )}
    </ChipMenu>
  );
}

const MODE_ARGS: Record<Mode, string[]> = {
  manual: ['--permission-mode', 'manual'],
  'accept edits': ['--permission-mode', 'acceptEdits'],
  plan: ['--permission-mode', 'plan'],
  auto: ['--permission-mode', 'auto'],
  'bypass permissions': ['--dangerously-skip-permissions'],
};
const STORED_MODE: Record<AgentChoice, Mode | undefined> = { own: undefined, ask: 'manual', 'accept-edits': 'accept edits', auto: 'auto', 'full-access': SKIP };

/** Claude's mode for the next start: the pick, else what Settings gives it. Codex and ACP agents get none here: a Codex
 *  start with any argument loses Nunchiro's hooks, and an ACP start takes its agent's name only. The core checks again. */
export function useLandingMode(core: CoreClient, connected: boolean, claude: boolean, project: string | undefined, pick: Mode | undefined) {
  const [perms, setPerms] = useState<AgentPermissions | null>(null);
  const [asked, setAsked] = useState(0);
  useEffect(() => {
    if (!claude || !connected) return;
    let live = true;
    readPermissions<AgentPermissions>(core).then((r) => live && setPerms(r), () => live && setPerms(null));
    return () => void (live = false);
  }, [core, connected, claude, asked]);
  // Not read yet counts as locked: Full access is offered only once the core said it may be.
  const why = !perms ? undefined : perms.allow_full_access === false ? ('mode.skipLocked' as const) : perms.claude_bypass_disabled ? ('mode.skipDisabled' as const) : undefined;
  const locked = !perms || !!why;
  const picked = claude && pick && !(pick === SKIP && locked) ? pick : undefined;
  const legacy = project ? newDefaults('claude', project).args?.[1] : undefined;
  const stored = legacy === 'plan' ? 'plan' : legacy === 'acceptEdits' ? 'accept edits' : perms ? STORED_MODE[perms.claude] : undefined;
  // A stored Full access that is locked starts in Auto, as the core does.
  const mode = picked ?? (stored === SKIP && locked ? 'auto' : stored);
  return { mode, own: perms?.claude === 'own', locked, why, args: picked ? MODE_ARGS[picked] : undefined, reload: () => setAsked((n) => n + 1) };
}

export function ModeChip({ t, state, disabled }: { t: T; state: ReturnType<typeof useLandingMode>; disabled: boolean }) {
  const { mode, own, locked, why, reload } = state;
  const name = (m: Mode) => t(`mode.${m}` as 'mode.manual');
  const word = mode ? name(mode) : own ? t('agents.new.permOwn') : t('chat.perm.mode');
  return (
    <ChipMenu
      wrap="perm-wrap"
      chip={`ch perm lc-mode${mode === SKIP ? ' skip' : ''}`}
      menu="perm-menu"
      label={`${t('chat.perm.label')} · ${word}`}
      menuLabel={t('mode.list')}
      title={mode === SKIP ? t('mode.skipWarn') : t('mode.chipTitle', { mode: word })}
      disabled={disabled}
      onOpen={reload}
      face={
        <>
          <span className="pm-text">{word}</span> <span className="c" aria-hidden="true">▼</span>
        </>
      }
    >
      {(close) => (
        <>
          {MODES.map((m) => {
            const off = m === SKIP && locked;
            return (
              <div key={m} role="menuitemradio" aria-checked={m === mode} aria-disabled={off || undefined} aria-describedby={off && why ? 'lc-mode-why' : undefined} tabIndex={-1} className={`pi${m === SKIP ? ' skip' : ''}`} data-mode={m} onClick={() => off || (pickLanding({ kind: 'claude', mode: m }), close())}>
                <span className="ck">{m === mode && <Icon name="check" size={14} />}</span>
                <span className="nm-col">
                  <span className="nm">{name(m)}</span>
                  {m === SKIP && <span className="sub">{t('mode.fullSubtitle')}</span>}
                </span>
              </div>
            );
          })}
          {why && (
            <p id="lc-mode-why" className="perm-reason">
              {t(why)}
            </p>
          )}
        </>
      )}
    </ChipMenu>
  );
}
