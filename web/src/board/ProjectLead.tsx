// Remaining Team-view functions moved into the Board before retiring TeamView:
// lead-waits/stall strip, project ⋯ menu (Project rules + Hand to lead), day-one WayCard, and broken-lead / Add a leader.
import { useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { rawError } from '../errors';
import { Icon } from '../icons/Icon';
import type { WindowCtx } from '../layout/windows';
import { askLeader } from '../lead/LeaderDialog';
import { hasLead, independent, leadOf, openSeat, seatNote, sitsHere, useTeam, type Teammate } from '../lead/lead';
import { Avatar, firstLine, hue } from '../lead/LeadHead';
import { daySentence, openPlace } from '../lead/place';
import type { Digest } from '../lead/homeDigest';
import { useRoles, useTasks, withMerges } from '../lead/tasks';
import { status, type Decision, type Session } from '../types';
import type { T } from './Board';
import { base } from './tasks';

const placeOfProject = (team: { home: string }, project: string) => (team.home && project === team.home ? '' : project);
const NO_OWNER: Decision[] = [];
type LeadRow =
  | { project: string; kind: 'broken'; lead: Teammate; failed: Session[]; missing: boolean }
  | { project: string; kind: 'none' };

const leadOff = () => {
  try {
    return localStorage.getItem('nunchiro.leadSuggestOff') === '1';
  } catch {
    return false;
  }
};

/** Non-closed seats of `lead` when all of them failed (matches HomeParts broken-lead rule). */
export function leadFailed(lead: Teammate | null, sessions: Session[]): Session[] {
  if (!lead) return [];
  const seats = sessions.filter((s) => sitsHere(s, lead.id) && s.state !== 'closed');
  return seats.length > 0 && seats.every((s) => status(s) === 'failed') ? seats : [];
}

/** Project ⋯ menu: opens Project rules (PlaceGear) and hands independent worktrees to this project's Lead. */
export function ProjectMenu({
  t,
  project,
  lead,
  wt,
}: {
  t: T;
  project: string;
  lead: Teammate;
  wt?: WindowCtx['wt'];
}) {
  const [open, setOpen] = useState(false);
  const [error, setError] = useState('');
  const wrap = useRef<HTMLSpanElement>(null);
  const btn = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const free = wt ? independent(wt.list, project) : [];

  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => !wrap.current?.contains(e.target as Node) && setOpen(false);
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [open]);

  useEffect(() => {
    if (open) menu.current?.querySelector<HTMLElement>('button:not(:disabled)')?.focus();
  }, [open]);

  const close = () => {
    setOpen(false);
    requestAnimationFrame(() => btn.current?.focus());
  };

  const hand = (path: string) => {
    if (!wt) return;
    setError('');
    void wt.team(path, lead.id).then(() => setOpen(false), (e: unknown) => setError(rawError(e)));
  };

  return (
    <span ref={wrap} className="board-proj-menu">
      <button
        ref={btn}
        type="button"
        className="bdbtn board-proj-more"
        aria-label={t('lead.band.actions', { name: base(project) })}
        aria-haspopup="menu"
        aria-expanded={open}
        data-project-menu={project}
        onClick={() => (setError(''), setOpen((v) => !v))}
      >
        <Icon name="kebab-horizontal" size={14} />
      </button>
      {open && (
        <div
          ref={menu}
          className="lead-menu"
          role="menu"
          onKeyDown={(e) => e.key === 'Escape' && (e.preventDefault(), e.stopPropagation(), close())}
        >
          <button type="button" role="menuitem" onClick={() => (setOpen(false), openPlace(project))}>
            {t('lead.place.title')}
          </button>
          {free.map((l) => (
            <button key={l.path} type="button" role="menuitem" onClick={() => hand(l.path)}>
              {t('lead.band.handOne', { name: l.label || l.branch || base(l.path) })}
            </button>
          ))}
          {error && (
            <p className="place-err" role="alert">
              {error}
            </p>
          )}
        </div>
      )}
    </span>
  );
}

function BrokenLeadButton({
  t,
  core,
  project,
  lead,
  failed,
  missing = false,
  onOpenSession,
}: {
  t: T;
  core: CoreClient;
  project: string;
  lead: Teammate;
  failed: Session[];
  missing?: boolean;
  onOpenSession?: (id: string) => void;
}) {
  const open = () => {
    void openSeat(core, lead.id).then(
      ({ session }) => onOpenSession?.(session.id),
      (e) => {
        if (failed[0]) onOpenSession?.(failed[0].id);
        seatNote(e);
      },
    );
  };
  const label = failed.length > 0 ? `${lead.name} ${t('mw.status.failed')}` : missing ? `${lead.name} · ${t('home.group.broken')}` : `${lead.name} ${t('mw.status.failed')}`;
  return (
    <button type="button" className="road-lane-mac road-lane-btn" data-state="error" data-broken-lead={project} onClick={open}>
      {label}
    </button>
  );
}

/** Single-project lead strip: broken-lead alert, what waits on the Lead (review, merge, stalled, seat), and the project ⋯ menu. */
export function ProjectLeadStrip({
  t,
  core,
  project,
  sessions,
  owner = NO_OWNER,
  wt,
  onOpenSession,
}: {
  t: T;
  core: CoreClient;
  project: string;
  sessions: Session[];
  owner?: Decision[];
  wt?: WindowCtx['wt'];
  onOpenSession: (id: string) => void;
}) {
  const team = useTeam(core, true);
  const lead = leadOf(team, placeOfProject(team, project));
  const tasks = withMerges(useTasks(core, lead ? project : null, !!lead, sessions).tasks, owner);
  if (!lead) return null;
  const openTasks = tasks.filter((x) => !x.closed);
  const waits = [
    ((n) => n > 0 && t(n === 1 ? 'lead.waits.review.one' : 'lead.waits.review.other', { n }))(openTasks.filter((x) => x.waits === 'review').length),
    ((n) => n > 0 && t('lead.waits.merge', { n }))(openTasks.filter((x) => x.waits === 'merge').length),
    ((n) => n > 0 && t('lead.waits.stalled', { n }))(openTasks.reduce((n, x) => n + (x.advance?.stalled?.length ?? 0), 0)),
    ((n) => n > 0 && t(n === 1 ? 'lead.waits.seat.one' : 'lead.waits.seat.other', { n }))(openTasks.filter((x) => x.advance?.review === 'waits').length),
  ].filter(Boolean);
  const failed = leadFailed(lead, sessions);
  return (
    <div className="board-lead-strip" data-lead-strip={project}>
      {failed.length > 0 && <BrokenLeadButton t={t} core={core} project={project} lead={lead} failed={failed} onOpenSession={onOpenSession} />}
      {waits.length > 0 && (
        <span className="board-lead-waits" data-waits>
          {waits.join(' · ')}
        </span>
      )}
      <ProjectMenu t={t} project={project} lead={lead} wt={wt} />
    </div>
  );
}

/** Day-one WayCard shown on a single-project Watch Board when the project has a Lead and zero tasks. */
export function ProjectWayCard({
  t,
  core,
  project,
  sessions,
  hasCards,
}: {
  t: T;
  core: CoreClient;
  project: string;
  sessions: Session[];
  hasCards: boolean;
}) {
  const team = useTeam(core, true);
  const lead = leadOf(team, placeOfProject(team, project));
  const { tasks, place, unread } = useTasks(core, lead ? project : null, !!lead, sessions);
  const empty = !!lead && !unread && !hasCards && tasks.length === 0;
  const roles = useRoles(core, empty);
  if (!empty) return null;
  return (
    <div className="way-card board-way" data-way-card>
      <p>{t('lead.day.intro', { name: lead.name })}</p>
      {place && (
        <p className="way-line" data-way-line>
          {daySentence(t, place.way)} ·{' '}
          <button type="button" className="way-change" onClick={() => openPlace(project)}>
            {t('lead.day.change')}
          </button>
        </p>
      )}
      {roles.length > 0 && (
        <ul className="way-roles" aria-label={t('lead.day.roles')}>
          {roles.map((r) => (
            <li key={r.name}>
              <Avatar letter={r.name} label={r.name} c={hue(r.name)} face={null} small />
              <b>{r.name}</b>
              <span>{firstLine(r.job)}</span>
              <i className="rc-pill">{r.kind === 'codex' ? 'Codex' : 'Claude'}{r.model ? ` ${r.model}` : ''}</i>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** All-projects lane extras: broken-lead alert + project ⋯ menu when a local project has a Lead, or "Add a leader" when none. */
export function LaneLeadExtras({
  t,
  core,
  project,
  isLocal,
  leadState,
  sessions,
  wt,
  onOpenSession,
}: {
  t: T;
  core: CoreClient;
  project: string;
  isLocal: boolean;
  leadState?: string;
  sessions: Session[];
  wt?: WindowCtx['wt'];
  onOpenSession?: (id: string) => void;
}) {
  const team = useTeam(core, isLocal);
  if (!isLocal) return null;
  const isHome = !!team.home && project === team.home;
  const lead = leadOf(team, isHome ? '' : project);
  if (!lead) {
    if (isHome || hasLead(team, project) || leadOff()) return null;
    return (
      <button type="button" className="road-lane-add" data-add-leader={project} onClick={() => askLeader(project)}>
        {t('lead.suggestAdd')}
      </button>
    );
  }
  const failed = leadFailed(lead, sessions);
  const missing = leadState === 'missing' || sessions.some((s) => sitsHere(s, lead.id) && s.state !== 'closed' && s.folder_gone);
  const showBroken = failed.length > 0 || missing || leadState === 'failed';
  return (
    <>
      {showBroken && <BrokenLeadButton t={t} core={core} project={project} lead={lead} failed={failed} missing={missing} onOpenSession={onOpenSession} />}
      <ProjectMenu t={t} project={project} lead={lead} wt={wt} />
    </>
  );
}

/** Compact All-projects lines for registered projects without a lane that have a broken/missing Lead or no Lead. */
export function AllProjectsLeadRows({
  t,
  core,
  projects,
  laned,
  digest,
  sessions,
  wt,
  nameOf,
  onOpenProject,
  onOpenSession,
}: {
  t: T;
  core: CoreClient;
  projects: readonly string[];
  laned: ReadonlySet<string>;
  digest: Digest | null;
  sessions: Session[];
  wt?: WindowCtx['wt'];
  nameOf: (p: string) => string;
  onOpenProject: (project: string) => void;
  onOpenSession: (id: string) => void;
}) {
  const team = useTeam(core, true);
  const byProject = new Map((digest?.projects ?? []).map((r) => [r.project, r]));
  const rows: LeadRow[] = projects
    .filter((p) => !laned.has(p) && (!team.home || p !== team.home))
    .flatMap<LeadRow>((p) => {
      const lead = leadOf(team, p);
      const state = byProject.get(p)?.lead_state;
      const failed = leadFailed(lead, sessions);
      const missing = !!lead && (state === 'missing' || sessions.some((s) => sitsHere(s, lead.id) && s.state !== 'closed' && s.folder_gone));
      if (lead && (failed.length > 0 || missing || state === 'failed')) return [{ project: p, kind: 'broken', lead, failed, missing }];
      if (!hasLead(team, p) && !leadOff()) return [{ project: p, kind: 'none' }];
      return [];
    });
  if (!rows.length) return null;
  return (
    <div className="board-lead-rows" data-lead-rows>
      {rows.map((r) => (
        <div key={r.project} className="board-lead-row" data-lead-row={r.project} data-kind={r.kind}>
          <button type="button" className="blname road-lane-name" onClick={() => onOpenProject(r.project)}>
            {nameOf(r.project)}
          </button>
          {r.kind === 'broken' ? (
            <>
              <BrokenLeadButton t={t} core={core} project={r.project} lead={r.lead} failed={r.failed} missing={r.missing} onOpenSession={onOpenSession} />
              <ProjectMenu t={t} project={r.project} lead={r.lead} wt={wt} />
            </>
          ) : (
            <>
              <span className="dim">{t('home.row.noLead')}</span>
              <button type="button" className="road-lane-add" data-add-leader={r.project} onClick={() => askLeader(r.project)}>
                {t('lead.suggestAdd')}
              </button>
            </>
          )}
        </div>
      ))}
    </div>
  );
}
