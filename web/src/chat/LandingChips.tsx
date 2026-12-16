// The start screen's session controls: the project, a new worktree, the agent with its model and effort, and Claude's
// permission mode. A pick is for the next start only (landing.ts holds it); nothing is sent until that start.
import { useEffect, useRef, useState, type KeyboardEvent as ReactKey, type ReactNode } from 'react';
import type { AcpRow, CoreClient } from '../api';
import { Icon } from '../icons/Icon';
import { rawError } from '../errors';
import type { T } from '../i18n';
import { askAddProject, startChoice, type QuickKind } from '../NewSession';
import { CLAUDE_ORDER, efforts, idName, modelText, type Option, type Pick } from '../picker/catalog';
import { ModelPopover, shortName, useLevelName, type AgentTab } from '../picker/ModelPopover';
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
  const focusing = useRef(0);
  const items = () => [...(root.current?.querySelectorAll<HTMLElement>(ITEMS) ?? [])];
  // Focus comes back to the chip only when it was in the list: a pointer pick leaves it in the message box.
  const close = () => {
    if (root.current?.contains(document.activeElement)) trigger.current?.focus();
    clearTimeout(focusing.current);
    setOpen(false);
  };
  const show = (keyboard: boolean) => {
    setOpen(true);
    onOpen?.();
    if (keyboard) focusing.current = window.setTimeout(() => (root.current?.querySelector<HTMLElement>('[role="menuitemradio"][aria-checked="true"]') ?? items()[0])?.focus(), 0);
  };
  useEffect(() => () => clearTimeout(focusing.current), []);
  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => !root.current?.contains(e.target as Node) && setOpen(false);
    const esc = (e: KeyboardEvent) => {
      if (e.code !== 'Escape' || e.isComposing || e.defaultPrevented) return;
      e.preventDefault();
      e.stopPropagation(); // this Esc closes the list only, not what is behind it
      close();
    };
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

/** Add project from the start screen: the added folder becomes the one it starts in; the draft stays. */
export const addFolder = (selected: string | null) => askAddProject((path) => pickLanding({ project: { path, over: selected } }));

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
          <div role="menuitem" tabIndex={-1} onClick={() => (close(), addFolder(selected))}>
            <Icon name="plus" size={12} />
            <span className="pk-lab">{t('composer.landing.addFolder')}</span>
          </div>
        </>
      )}
    </ChipMenu>
  );
}

export function WorktreeChip({ t, on, onToggle, disabled }: { t: T; on: boolean; onToggle: () => void; disabled: boolean }) {
  return (
    <button type="button" className="chip pk-chip lc-worktree" aria-pressed={on} title={t('newtab.placeWorktreeTip')} disabled={disabled} onMouseDown={(e) => e.preventDefault()} onClick={onToggle}>
      <Icon name="git-branch" size={12} /> {t('composer.landing.worktree')}
    </button>
  );
}

/** False once git itself says `project` is under no repository. Any other failure keeps the worktree choice: a start
 *  must not move into the checkout because a read failed. */
export function useInRepo(core: CoreClient, connected: boolean, project: string | undefined) {
  const [no, setNo] = useState<string>();
  useEffect(() => {
    if (!connected || !project) return;
    let live = true;
    core.worktree({ operation: 'branches', project }).then(
      () => live && setNo((was) => (was === project ? undefined : was)),
      (e) => live && /not a git repository/i.test(rawError(e)) && setNo(project),
    );
    return () => void (live = false);
  }, [core, connected, project]);
  return no !== project;
}

type AgentProps = { core: CoreClient; connected: boolean; t: T; ordered: Session[]; project: string; kind: QuickKind; picks: LandingPicks; disabled: boolean };

const baseOf = (kind: QuickKind) => {
  const entry = kind.startsWith('acp:') ? kind.slice(4) : undefined;
  return { entry, base: (entry === undefined ? kind : 'acp') as AgentKind };
};

/** The agents a session can start on here, their models, and the levels of the chosen one (Default first). */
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
  const { entry, base } = baseOf(kind);
  const row = acp.find((r) => r.name === entry);
  const who = row?.label ?? (base === 'shell' ? '' : agentName(base, entry));
  const now = startChoice(ordered, null, kind, project, picks);
  const modelsOf = (k: QuickKind): Option[] => {
    const { entry, base } = baseOf(k);
    const own = acp.find((r) => r.name === entry);
    const listed = base === 'claude' ? modelChoices(base, custom) : null;
    // Claude's in the composer's order (Opus first), Default ahead and the owner's own ids after.
    const all: Option[] = listed
      ? [...listed.filter((o) => o.value === null), ...CLAUDE_ORDER.flatMap((a) => listed.filter((o) => o.value === a)), ...listed.filter((o) => o.value !== null && !CLAUDE_ORDER.includes(o.value))]
      : base === 'acp' ? [{ value: null, label: '' }, ...(own?.models ?? [])] : base === 'shell' ? [] : modelChoices(base, custom);
    return all.filter((o) => (k === kind && o.value === now.model) || !isOff(off, base, o.value, own?.name));
  };
  const levels: Option[] = base === 'acp' ? (row?.efforts?.length ? [{ value: null, label: '' }, ...row.efforts] : []) : base === 'shell' ? [] : efforts(base, now.model);
  const agents: { kind: QuickKind; label: string }[] = [
    ...(['claude', 'codex'] as const).filter((k) => !agentsOff.includes(k)).map((k) => ({ kind: k, label: agentName(k) })),
    ...acp.map((r) => ({ kind: `acp:${r.name}` as const, label: r.label })),
  ];
  return { agents, modelsOf, levels, now, base, who, reload: () => setOpened((n) => n + 1) };
}

export function AgentChip(props: AgentProps) {
  const { t, kind, disabled } = props;
  const { agents, modelsOf, levels, now, base, who: named, reload } = useAgentChoices(props);
  const [open, setOpen] = useState<{ keyboard: boolean } | null>(null);
  const anchor = useRef<HTMLSpanElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const levelName = useLevelName();
  const who = kind === 'shell' ? t('newtab.terminal') : named;
  const label = (o: Option) => (o.value === null ? t('mw.picker.defaultRow') : o.label);
  const word = (value: string) => (base === 'acp' ? (levels.find((o) => o.value === value)?.label ?? value) : levelName(value));
  const models = modelsOf(kind);
  const chosen = models.find((o) => o.value === now.model);
  const modelName = chosen?.label || (now.model ? idName(now.model) : '');
  const text = [base === 'acp' ? [who, modelName].filter(Boolean).join(' · ') : modelText(who, base, now.model, models), now.effort ? word(now.effort) : ''].filter(Boolean).join(' · ');
  const close = (refocus: boolean) => {
    setOpen(null);
    if (refocus) trigger.current?.focus();
  };
  const show = (keyboard: boolean) => {
    setOpen({ keyboard });
    reload();
  };
  const pickModel = (model: Pick) => {
    const keeps = base === 'acp' || base === 'shell' || props.picks.effort === undefined || efforts(base, model).some((o) => o.value === props.picks.effort);
    pickLanding({ for: kind, model, ...(keeps ? {} : { effort: undefined }) });
  };
  const logo = (k: QuickKind, size: number) => <AgentLogo kind={baseOf(k).base} name={baseOf(k).entry} size={size} />;
  const tabs: AgentTab[] = agents.map((a) => ({
    id: a.kind,
    name: a.label,
    logo: logo(a.kind, 18),
    rows: modelsOf(a.kind).map((o) => ({
      key: `${a.kind}:${o.value ?? ''}`,
      label: label(o),
      data: o.value ?? '',
      checked: a.kind === kind && o.value === now.model,
      // Another agent's model takes the agent with it; its level and mode start over (landing.ts).
      pick: () => (a.kind === kind ? pickModel(o.value) : pickLanding({ kind: a.kind, for: a.kind, model: o.value })),
    })),
  }));
  return (
    <span className="pk-anchor" ref={anchor}>
      <button
        ref={trigger}
        type="button"
        className="chip pk-chip lc-agent"
        aria-label={`${t('composer.landing.agentMenu')} · ${text}`}
        title={text}
        aria-haspopup="dialog"
        aria-expanded={!!open}
        disabled={disabled}
        onMouseDown={(e) => e.preventDefault()}
        onClick={(e) => (open ? close(!!document.activeElement?.closest('.pk-pop')) : show(e.detail === 0))}
        onKeyDown={(e) => (e.code === 'ArrowDown' || e.code === 'ArrowUp') && (e.preventDefault(), show(true))}
      >
        <span className="lc-name">{text}</span> <Icon name="triangle-down" size={12} />
      </button>
      {open && (
        <ModelPopover
          anchor={anchor}
          label={t('composer.landing.agentMenu')}
          tabs={tabs}
          agent={kind === 'shell' ? (agents[0]?.kind ?? 'fav') : kind}
          focus={open.keyboard}
          onClose={close}
          effort={{
            model: shortName(modelName || t('mw.picker.defaultRow')),
            levels: levels.map((o) => ({ key: o.value ?? '', data: o.value ?? '', label: o.value === null ? t('mw.picker.defaultRow') : word(o.value), checked: o.value === now.effort, pick: () => pickLanding({ for: kind, effort: o.value }) })),
          }}
        />
      )}
    </span>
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
  // The lock is read on mount and on opening the list, and Settings may have changed it since: a picked Full access is
  // checked again before its start. Locked (or unreadable, as above): the pick goes and the start waits for another press.
  const recheck = async (say: (why: 'mode.skipLocked' | 'mode.skipDisabled') => void) => {
    if (picked !== SKIP) return true;
    const now = await readPermissions<AgentPermissions>(core).catch(() => null);
    setPerms(now);
    const off = !now || now.allow_full_access === false ? ('mode.skipLocked' as const) : now.claude_bypass_disabled ? ('mode.skipDisabled' as const) : undefined;
    if (!off) return true;
    pickLanding({ mode: undefined });
    say(off);
    return false;
  };
  return { mode, own: perms?.claude === 'own', locked, why, recheck, args: picked ? MODE_ARGS[picked] : undefined, reload: () => setAsked((n) => n + 1) };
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
              <div key={m} role="menuitemradio" aria-checked={m === mode} aria-disabled={off || undefined} aria-describedby={off && why ? 'lc-mode-why' : undefined} tabIndex={-1} className={`pi${m === SKIP ? ' skip' : ''}`} data-mode={m} onClick={() => off || (pickLanding({ for: 'claude', mode: m }), close())}>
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
