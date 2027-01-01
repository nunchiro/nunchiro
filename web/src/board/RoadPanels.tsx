import { useEffect, useMemo, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { DigestView } from '../digest/DigestView';
import { composing } from '../keys';
import { useTeam } from '../lead/lead';
import type { RoomMessage } from '../room/room';
import { RoomView, type RoomWorktrees } from '../room/RoomView';
import type { Session } from '../types';
import { clean } from '../widgets/output';
import type { T } from './Board';
import { isTypingTarget } from './shortcuts';
import type { RoadLog } from './useRoad';
import { ago } from './WatchGrid';

type RoomData = {
  messages: RoomMessage[];
  pins: string[];
  names: Record<string, string>;
  delivery: Record<string, number | null>;
  dropped: number;
  toggle: (id: string) => Promise<void>;
  refresh: () => Promise<void>;
};

type Props = {
  t: T;
  core: CoreClient;
  project: string | null;
  projectLabel?: string;
  kind: 'conv' | 'act';
  sessions: Session[];
  room: RoomData;
  log: RoadLog[];
  now: number;
  wt?: RoomWorktrees;
  onOpen: (id: string) => void;
  openDecisions?: (id?: string) => void;
  onOpenProject?: (project: string, task?: string) => void;
  onClose: () => void;
};

/** Full Activity (DigestView) and Conversation (RoomView) panels hosted inside the Board. */
export function RoadPanels({ t, core, project, projectLabel, kind, sessions, room, log, now, wt, onOpen, openDecisions, onOpenProject, onClose }: Props) {
  const team = useTeam(core, true);
  const [showAll, setShowAll] = useState(!project);
  const panelRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  useEffect(() => {
    setShowAll(!project);
  }, [project, kind]);
  useEffect(() => {
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || composing(e) || e.defaultPrevented || isTypingTarget(e.target) || isTypingTarget(document.activeElement)) return;
      if (document.querySelector('[role="menu"], [role="alertdialog"], dialog[open]')) return;
      if ([...document.querySelectorAll('[role="dialog"]')].some((d) => !d.contains(panelRef.current))) return;
      const inDetail = (e.target as HTMLElement | null)?.closest('.wdetail') ?? document.activeElement?.closest('.wdetail');
      if (inDetail && !panelRef.current?.contains(e.target as Node)) return;
      e.preventDefault();
      e.stopPropagation();
      onCloseRef.current();
    };
    window.addEventListener('keydown', esc, true);
    return () => window.removeEventListener('keydown', esc, true);
  }, []);

  const byId = useMemo(() => new Map(sessions.map((s) => [s.id, s])), [sessions]);
  const own = useMemo(
    () => log.map((e, i) => ({ key: `u${i}-${e.at}`, when: ago(t, now - e.at), text: t('board.road.act.you', { text: clean(e.text) }) })),
    [log, now, t],
  );
  const title = t(kind === 'conv' ? 'board.road.conv' : 'board.road.act');
  const heading = projectLabel && (!showAll || kind === 'conv') ? `${title} · ${projectLabel}` : title;
  return (
    <div ref={panelRef} className="road-panel" data-panel-kind={kind} role="region" aria-label={title}>
      <div className="road-panel-head">
        <b>{heading}</b>
        {kind === 'act' && project && (
          <button type="button" className="btn sm" data-act-scope aria-pressed={showAll} onClick={() => setShowAll((v) => !v)}>
            {t('board.allProjects')}
          </button>
        )}
      </div>
      {kind === 'conv' && project ? (
        <RoomView
          key={project}
          core={core}
          t={t}
          project={project}
          sessions={sessions}
          byId={byId}
          messages={room.messages}
          pins={room.pins}
          names={room.names}
          delivery={room.delivery}
          dropped={room.dropped}
          toggle={room.toggle}
          refresh={room.refresh}
          open={onOpen}
          wt={wt}
        />
      ) : (
        <>
          {own.length > 0 && (
            <ul className="road-log">
              {own.map((r) => (
                <li key={r.key}>
                  <span className="road-log-time">{r.when}</span>
                  <span>{r.text}</span>
                </li>
              ))}
            </ul>
          )}
          <DigestView
            core={core}
            t={t}
            home={team.home}
            project={showAll ? null : project}
            embedded
            openDecisions={openDecisions}
            onOpenProject={onOpenProject}
          />
          <p className="road-panel-note">{t('board.road.act.note')}</p>
        </>
      )}
    </div>
  );
}
