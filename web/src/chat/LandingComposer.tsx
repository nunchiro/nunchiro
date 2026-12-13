// The composer of the start screen (no tab in front). With a project, its words start a session (landing.ts); with none,
// it offers the Add project chooser.
import { useLayoutEffect, useRef, type RefObject } from 'react';
import { ChromeIcon } from '../chrome/icons';
import type { CoreClient } from '../api';
import type { Note } from '../errors';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { askAddProject, knownProjects, type QuickKind } from '../NewSession';
import { PLAIN } from '../plainText';
import { AGENTS_OFF, agentOff, leadAgent } from '../settings/agents/newDefaults';
import { DEFAULT_AGENT } from '../settings/onboarding/state';
import { useFeatureSetting } from '../settings/useFeatureSetting';
import { basename } from '../tree';
import type { Session } from '../types';
import { setLanding, startFromLanding, useLandingBusy, useLandingDraft } from './landing';

/** What the window knows that the start screen needs. `projects` are this Mac's: a start runs here. */
export type Landing = {
  active: string | null;
  ready: boolean;
  projects: string[];
  selected: string | null;
  ordered: Session[];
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
  const project = selected && projects.includes(selected) ? selected : (knownProjects(ordered).find((p) => projects.includes(p)) ?? projects[0]);
  // The agent New tab puts first (its default, else the one used last); with neither, the first one that is on.
  const kind = (leadAgent(defaultAgent, ordered) ?? (agentOff('claude') ? 'codex' : 'claude')) as QuickKind;
  const live = connected && ready;
  const submit = () => {
    if (!live) return;
    if (!project) return askAddProject();
    void startFromLanding({ core, ordered, kind, open, setNote: setPaneNote, t }, project);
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
            <span className="chip" title={project}>
              <Icon name="project" size={12} /> <span className="chip-t">{basename(project)}</span>
            </span>
          ) : (
            ready && (
              <button type="button" className="btn" onClick={askAddProject}>
                {t('landing.addProject')}
              </button>
            )
          )}
          <span className="sp" />
          <span className="tail">
            <button type="button" className="send" aria-label={t('composer.send')} disabled={!live || busy || (!!project && !text.trim())} onClick={submit}>
              <ChromeIcon name="arrow-up" size={16} />
            </button>
          </span>
        </div>
      </div>
    </div>
  );
}
