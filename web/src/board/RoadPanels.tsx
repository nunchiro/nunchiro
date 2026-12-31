import { useEffect, useMemo, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { fetchDaily, type Daily } from '../digest/digest';
import { lineError } from '../errors';
import { composing } from '../keys';
import { PERSON, type RoomMessage } from '../room/room';
import { sessionName } from '../Sidebar';
import { clock } from '../tree/finished';
import { withResumed, type Session } from '../types';
import { clean } from '../widgets/output';
import type { T } from './Board';
import { isTypingTarget } from './shortcuts';
import type { RoadLog } from './useRoad';
import { ago } from './WatchGrid';

const MAX_ROWS = 6;

type Props = {
  t: T;
  core: CoreClient;
  project: string;
  projectLabel?: string;
  kind: 'conv' | 'act';
  sessions: Session[];
  messages: RoomMessage[];
  names: Record<string, string>;
  log: RoadLog[];
  now: number;
  onClose: () => void;
};

/** Project-level Conversation and Activity panels for a roadmap Board. */
export function RoadPanels({ t, core, project, projectLabel, kind, sessions, messages, names, log, now, onClose }: Props) {
  const [daily, setDaily] = useState<Daily | null>(null);
  const [error, setError] = useState('');
  const panelRef = useRef<HTMLDivElement>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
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
  useEffect(() => {
    if (kind !== 'act') return;
    let live = true;
    const dayStart = new Date(new Date().setHours(0, 0, 0, 0)).getTime();
    setError('');
    void fetchDaily(core, dayStart).then(
      (d) => live && setDaily(d),
      (e: unknown) => live && setError(lineError(t, e)),
    );
    return () => {
      live = false;
    };
  }, [core, kind, project, t]);

  const byId = useMemo(() => withResumed(new Map(sessions.map((s) => [s.id, s])), sessions), [sessions]);
  const nameOf = (id: string) => {
    if (id === PERSON) return t('room.you');
    const s = byId.get(id);
    return clean(s ? sessionName(s) : (names[id] ?? '')).trim() || id.slice(0, 6);
  };
  const convRows = useMemo(
    () =>
      messages.slice(-MAX_ROWS).reverse().map((m) => {
        const from = m.created_by === 'person' ? t('room.you') : m.created_by === 'core' ? t('home.origin.core') : nameOf(m.from);
        const body = clean(m.body);
        const text = m.created_by === 'core' || m.kind === 'team' ? `${from}: ${body}` : t('board.road.conv.line', { from, to: nameOf(m.to), text: body });
        return { key: m.id, when: ago(t, now - m.ts), text };
      }),
    [messages, byId, names, now, t], // eslint-disable-line react-hooks/exhaustive-deps
  );
  const actRows = useMemo(() => {
    const own = log.map((e, i) => ({ key: `u${i}-${e.at}`, when: ago(t, now - e.at), text: t('board.road.act.you', { text: clean(e.text) }) }));
    const seen = new Set<string>();
    const coreRows = [...(daily?.lines ?? []), ...(daily?.receipts ?? [])]
      .filter((x) => x.place === project)
      .sort((a, b) => b.at - a.at)
      .filter((x) => {
        const k = `${x.at}:${x.text}`;
        return seen.has(k) ? false : (seen.add(k), true);
      })
      .map((x, i) => ({ key: `d${i}-${x.at}`, when: clock(x.at), text: clean(x.text) }));
    return [...own, ...coreRows].slice(0, MAX_ROWS);
  }, [daily, log, now, project, t]);

  const title = t(kind === 'conv' ? 'board.road.conv' : 'board.road.act');
  const rows = kind === 'conv' ? convRows : actRows;
  const empty = t(kind === 'conv' ? 'board.road.conv.empty' : 'board.road.act.empty');
  return (
    <div ref={panelRef} className="road-panel" role="region" aria-label={title}>
      <p><b>{projectLabel ? `${title} · ${projectLabel}` : title}</b></p>
      {rows.length > 0 ? (
        <ul className="road-log">
          {rows.map((r) => (
            <li key={r.key}>
              <span className="road-log-time">{r.when}</span>
              <span>{r.text}</span>
            </li>
          ))}
        </ul>
      ) : (
        <p className="road-panel-note">{empty}</p>
      )}
      {kind === 'act' && error && <p className="berr" role="alert">{error}</p>}
      {kind === 'act' && <p className="road-panel-note">{t('board.road.act.note')}</p>}
    </div>
  );
}
