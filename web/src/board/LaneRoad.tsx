import { Fragment, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import { Icon } from '../icons/Icon';
import type { WindowCtx } from '../layout/windows';
import { useFleet, type FleetMachine } from '../machines/fleet';
import type { Session } from '../types';
import type { T } from './Board';
import { LaneLeadExtras } from './ProjectLead';
import { StopRing, stopLabel } from './ProjectRoad';
import type { Stage, roadCards } from './road';
import type { Lane } from './tasks';
import type { AllPlanned, Roads } from './useRoads';
import { cardCount } from './WatchGrid';

type Progress = ReturnType<typeof roadCards>['progress'];

function macInfo(project: string, isLocal: boolean, machines: FleetMachine[], sessions: Session[]) {
  const localName = machines.find((m) => m.local)?.name;
  const remotes = machines.filter((m) => !m.local);
  if (isLocal) return { kind: 'local' as const, localName, others: remotes.filter((m) => Object.hasOwn(m.projects, project)) };
  const alias = sessions.find((s) => s.machine && !s.joined && (s.project === project || s.repo === project))?.machine;
  const machine =
    (alias && remotes.find((m) => m.alias === alias || m.id === alias)) ||
    remotes.find((m) => Object.values(m.projects).includes(project) || Object.hasOwn(m.folders, project)) ||
    null;
  return { kind: 'remote' as const, machine, alias };
}

/** One project's lane header in All projects: tree pin, fold toggle, project button, progress or card count, linked-Mac state and small road. */
export function LaneHead({
  t,
  laneKey,
  project,
  name,
  cards,
  open,
  pinned,
  isLocal,
  anyRoad,
  stages,
  progress,
  error,
  machines,
  sessions,
  relStages,
  dropStage,
  extra,
  onFold,
  onOpenProject,
}: {
  t: T;
  laneKey: string;
  project: string;
  name: string;
  cards: number;
  open: boolean;
  pinned: boolean;
  isLocal: boolean;
  anyRoad: boolean;
  stages: Stage[];
  progress?: Progress;
  error?: string;
  machines: FleetMachine[];
  sessions: Session[];
  relStages?: ReadonlySet<string>;
  dropStage?: string;
  extra?: ReactNode;
  onFold: () => void;
  onOpenProject: (project: string, stage?: string) => void;
}) {
  const stops = stages.filter((s) => s.kind !== 'safety');
  const main = stages.filter((s) => s.kind !== 'later');
  const landed = main.reduce((n, s) => n + s.landed, 0);
  const total = main.reduce((n, s) => n + s.cards.length, 0);
  const mac = macInfo(project, isLocal, machines, sessions);
  const summary = stages.length
    ? t('board.road.progress', { n: landed, total })
    : anyRoad && isLocal && !error
      ? t('board.road.noStages', { count: cardCount(t, cards) })
      : cardCount(t, cards);

  let badge: { text: string; title?: string; state: 'shared' | 'remote' | 'offline' | 'error' } | null = null;
  if (error) {
    badge = { text: t('board.road.unreadable'), title: error, state: 'error' };
  } else if (mac.kind === 'remote') {
    if (mac.machine) {
      badge = {
        text: t(mac.machine.online ? 'board.road.laneMac' : 'board.road.laneMacOffline', { mac: mac.machine.name }),
        title: t('board.road.laneRemoteNoStages', { mac: mac.machine.name }),
        state: mac.machine.online ? 'remote' : 'offline',
      };
    } else if (mac.alias) {
      badge = {
        text: t('board.road.laneMacOffline', { mac: mac.alias }),
        title: t('board.road.laneRemoteNoStages', { mac: mac.alias }),
        state: 'offline',
      };
    } else {
      badge = { text: t('board.road.laneOtherMac'), state: 'remote' };
    }
  } else if (mac.others.length > 0) {
    const here = mac.localName ?? t('machines.v25.thisMac');
    const others = mac.others.map((m) => m.name).join(', ');
    const offline = mac.others.some((m) => !m.online);
    badge = {
      text: t(offline ? 'board.road.laneMacSharedOffline' : 'board.road.laneMacShared', { mac: here, others }),
      title: t('board.road.macs', { mac: here, others }),
      state: offline ? 'offline' : 'shared',
    };
  }

  return (
    <div className="wlane road-lane" data-lane={laneKey} data-project={project}>
      {pinned && (
        <span className="road-pin" role="img" aria-label={t('tree.pinned')} title={t('board.road.pinnedHint')}>
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinejoin="round" aria-hidden focusable="false">
            <path d="M9 3h6l-1 6 4 4H6l4-4zM12 13v8" />
          </svg>
        </span>
      )}
      <button type="button" className="blfold" aria-expanded={open} aria-label={t(open ? 'board.road.fold' : 'board.road.unfold', { name })} onClick={onFold}>
        <Icon name="chevron-right" size={10} />
      </button>
      <button type="button" className="blname road-lane-name" title={t('board.road.openProject')} onClick={() => onOpenProject(project)}>
        {name}
      </button>
      <span className="road-lane-ct">{summary}</span>
      {badge && (
        <span className="road-lane-mac" data-state={badge.state} title={badge.title}>
          {badge.text}
        </span>
      )}
      {extra}
      {stops.length > 0 && (
        <div className="road-lane-stops" role="group" aria-label={t('board.road.stagesOf', { name })}>
          {stops.map((s, i) => {
            const p = progress?.get(s);
            const says = stopLabel(t, s, p?.attention ?? 0);
            return (
              <Fragment key={s.name}>
                {i > 0 && <i className={s.kind === 'later' ? 'road-lane-later' : undefined} aria-hidden />}
                <button
                  type="button"
                  data-stage={s.name}
                  data-project={project}
                  data-rel-stage={relStages?.has(s.name) ? 'true' : undefined}
                  data-road-drop={dropStage === s.name ? 'stage' : undefined}
                  aria-label={says}
                  title={says}
                  onClick={() => onOpenProject(project, s.name)}
                >
                  <StopRing stage={s} index={i} progress={p} />
                </button>
              </Fragment>
            );
          })}
        </div>
      )}
    </div>
  );
}

export const isProjectLane = (lane: Lane) => (lane.kind === 'project' || lane.kind === 'fallback') && lane.key.startsWith('p:');

/** Adapter for `WatchGrid`'s `laneHead` prop in All projects: reads fleet state and renders `LaneHead` for project lanes. */
export function ProjectLaneHead({
  t,
  core,
  lane,
  open,
  roots,
  pins,
  roads,
  allPlanned,
  leadState,
  sessions,
  wt,
  relStages,
  dropStage,
  onFold,
  onOpenProject,
  onOpenSession,
}: {
  t: T;
  core?: CoreClient;
  lane: Lane;
  open: boolean;
  roots?: readonly string[];
  pins: ReadonlySet<string>;
  roads: Roads;
  allPlanned: AllPlanned | null;
  leadState?: string;
  sessions: Session[];
  wt?: WindowCtx['wt'];
  relStages?: ReadonlySet<string>;
  dropStage?: string;
  onFold: () => void;
  onOpenProject: (project: string, stage?: string) => void;
  onOpenSession?: (id: string) => void;
}) {
  const { machines } = useFleet();
  if (!isProjectLane(lane)) return null;
  const project = lane.key.slice(2);
  const isLocal = !roots || roots.includes(project);
  return (
    <LaneHead
      t={t}
      laneKey={lane.key}
      project={project}
      name={lane.name}
      cards={lane.cards.length}
      open={open}
      pinned={pins.has(project)}
      isLocal={isLocal}
      anyRoad={!!allPlanned}
      stages={isLocal ? (roads.plans.get(project)?.stages ?? []) : []}
      progress={allPlanned?.progressByProject.get(project)}
      error={isLocal ? roads.errors.get(project) : undefined}
      machines={machines}
      sessions={sessions}
      relStages={relStages}
      dropStage={dropStage}
      extra={core ? <LaneLeadExtras t={t} core={core} project={project} isLocal={isLocal} leadState={leadState} sessions={sessions} wt={wt} onOpenSession={onOpenSession} /> : undefined}
      onFold={onFold}
      onOpenProject={onOpenProject}
    />
  );
}
