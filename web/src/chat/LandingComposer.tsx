// The composer of the start screen (no tab in front). With a project, its words start a session (landing.ts); with none,
// it offers the Add project chooser.
import { useLayoutEffect, useRef, type RefObject } from 'react';
import { ChromeIcon } from '../chrome/icons';
import type { CoreClient } from '../api';
import type { Note } from '../errors';
import type { T } from '../i18n';
import { IN_WORKTREE, knownProjects, type QuickKind } from '../NewSession';
import { PLAIN } from '../plainText';
import { AGENTS_OFF, agentOff, leadAgent } from '../settings/agents/newDefaults';
import { DEFAULT_AGENT } from '../settings/onboarding/state';
import { useFeatureSetting } from '../settings/useFeatureSetting';
import { basename } from '../tree';
import type { Session } from '../types';
import { addFolder, AgentChip, ModeChip, ProjectChip, useInRepo, useLandingMode, WorktreeChip } from './LandingChips';
import { setLanding, startFromLanding, useLandingBusy, useLandingDraft, useLandingPicks } from './landing';

/** What the window knows that the start screen needs. `projects` are this Mac's: a start runs here. */
export type Landing = {
  active: string | null;
  ready: boolean;
  projects: string[];
  selected: string | null;
  ordered: Session[];
  /** A worktree a start here made: its setup ask opens the sheet, as New tab's does. */
  onWorktree: (path: string) => void;
  open: (s: Session) => void;
  close: (ids: string[]) => void;
};

type Props = { first: boolean; landing: Landing; core: CoreClient; t: T; connected: boolean; composer: RefObject<HTMLTextAreaElement | null>; grow: (el: HTMLTextAreaElement) => void; setPaneNote: (note: Note) => void };

export function LandingComposer({ first, landing, core, t, connected, composer, grow, setPaneNote }: Props) {
  const { ready, projects, selected, ordered, open } = landing;
  const text = useLandingDraft();
  const busy = useLandingBusy();
  const box = useRef<HTMLTextAreaElement | null>(null);
  const [defaultAgent] = useFeatureSetting(DEFAULT_AGENT);
  useFeatureSetting(AGENTS_OFF); // drawn again when an agent is turned off or on
  const picks = useLandingPicks();
  const [inWorktree, setInWorktree] = useFeatureSetting(IN_WORKTREE);
  const picked = picks.project?.over === selected && projects.includes(picks.project.path) ? picks.project.path : undefined;
  const project = picked ?? (selected && projects.includes(selected) ? selected : (knownProjects(ordered).find((p) => projects.includes(p)) ?? projects[0]));
  // The agent New tab puts first (its default, else the one used last); with neither, the first one that is on.
  const kind = picks.kind && !agentOff(picks.kind) ? picks.kind : ((leadAgent(defaultAgent, ordered) ?? (agentOff('claude') ? 'codex' : 'claude')) as QuickKind);
  // A model, level or mode picked for an agent since turned off is not the next agent's.
  const mine = picks.for && picks.for !== kind ? { ...picks, model: undefined, effort: undefined, mode: undefined } : picks;
  const mode = useLandingMode(core, connected, kind === 'claude', project, mine.mode);
  // A folder under no repository has no worktree to start in: git says so now, or a session showed it.
  const inRepo = useInRepo(core, connected, project);
  const canWorktree = !!project && inRepo && !ordered.some((s) => s.project === project && !s.machine && s.start_commit?.kind === 'not_git');
  const worktree = canWorktree && inWorktree.includes(project);
  const toggleWorktree = () => project && setInWorktree(worktree ? inWorktree.filter((p) => p !== project) : [...inWorktree, project]);
  const live = connected && ready;
  const submit = () => {
    if (!live) return;
    if (!project) return addFolder(selected);
    const { model, effort } = mine;
    void startFromLanding({ core, ordered, kind, picked: { model, effort, args: mode.args }, check: () => mode.recheck((why) => setPaneNote(t(why))), worktree, onWorktree: landing.onWorktree, open, setNote: setPaneNote, t }, project);
  };
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || el.value === text) return;
    el.value = text;
    grow(el);
  }, [text]); // eslint-disable-line react-hooks/exhaustive-deps
  const label = t('composer.landing.label');
  return (
    <div className="composer" data-hint-region="composer" data-landing="">
      <div className="cbox">
        <label className="sr" htmlFor={first ? 'composer' : undefined}>
          {label}
        </label>
        <textarea
          {...PLAIN}
          id={first ? 'composer' : undefined}
          ref={(el) => {
            box.current = el;
            if (first) composer.current = el;
          }}
          aria-label={first ? undefined : label}
          aria-busy={busy || undefined}
          readOnly={busy}
          disabled={!live}
          placeholder={!ready ? '' : project ? t('composer.landing.placeholder', { project: basename(project) }) : t('composer.landing.noProject')}
          onInput={(e) => {
            setLanding(e.currentTarget.value);
            grow(e.currentTarget);
          }}
          onKeyDown={(e) => {
            // Enter that commits a Hangul syllable is the IME's, never a send.
            if (e.key !== 'Enter' || e.shiftKey || e.nativeEvent.isComposing || e.keyCode === 229) return;
            e.preventDefault();
            submit();
          }}
        />
        <div className="chips">
          {project ? (
            <>
              <ProjectChip t={t} projects={projects} project={project} selected={selected} disabled={busy} />
              {canWorktree && <WorktreeChip t={t} on={worktree} onToggle={toggleWorktree} disabled={busy} />}
            </>
          ) : (
            ready && (
              <button type="button" className="btn" onClick={() => addFolder(selected)}>
                {t('landing.addProject')}
              </button>
            )
          )}
          <span className="sp" />
          {project && <AgentChip core={core} connected={connected} t={t} ordered={ordered} project={project} kind={kind} picks={mine} disabled={!live || busy} />}
          <span className="tail">
            {project && kind === 'claude' && <ModeChip t={t} state={mode} disabled={!live || busy} />}
            <button type="button" className="send" aria-label={t('composer.send')} disabled={!live || busy || (!!project && !text.trim())} onClick={submit}>
              <ChromeIcon name="arrow-up" size={16} />
            </button>
          </span>
        </div>
      </div>
    </div>
  );
}
