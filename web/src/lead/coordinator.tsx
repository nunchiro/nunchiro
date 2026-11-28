// Lead structure stage 1 (mockup docs/design/lead-structure-m1 F1): any session can coordinate its project. One
// coordinator per project, the user's choice alone (ledger.rs `Place.coordinator`; the core refuses it from an agent).
// The click moves the role at once, with the one pending Undo (10 s, Cmd+Z); the menu says ahead of time which session
// stops coordinating. A place with no session named is coordinated by its lead bot, as before the setting.
import { useContext, useState, useSyncExternalStore } from 'react';
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import type { Command } from '../keys';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { sessionName } from '../sessionNames';
import { basename } from '../tree';
import { agentState, type CoreRow, type Session } from '../types';
import { useHtmlLangT } from '../i18n/lib/useHtmlLangT';
import { Pending } from '../chat/pending';
import { push as pushUndo, run as runUndo, useUndo, type Entry } from '../undo/store';
import { askLeader } from './LeaderDialog';
import { coreNow, leadOf, refreshTeam, seatOf, useTeamNow, type Team } from './lead';
import { DirectionCard } from './goal';
import { openPlace } from './place';
import { setPlace } from './tasks';

/** The session that coordinates `project`: the one the user named, else its lead bot's running seat. */
export function coordinatorOf(team: Team, sessions: Session[], project: string): Session | null {
  const named = team.coordinators?.[project];
  if (named) return sessions.find((s) => s.id === named) ?? null;
  const lead = leadOf(team, project);
  return lead ? seatOf(sessions, lead.id) : null;
}
export const coordinates = (team: Team, sessions: Session[], s: Session) => !s.side_chat && coordinatorOf(team, sessions, s.project)?.id === s.id;

// The session the last click made the coordinator: its chat shows the quiet line and the bot offer (mockup F1, after).
type Moved = { session: string; project: string; entry?: Entry } | null;
let moved: Moved = null;
const subs = new Set<() => void>();
const setMoved = (m: Moved) => ((moved = m), subs.forEach((f) => f()));
export const useMoved = () => useSyncExternalStore((f) => (subs.add(f), () => subs.delete(f)), () => moved);

/** A running agent session in its project's main folder that does not coordinate yet. */
export const mayCoordinate = (team: Team, sessions: Session[], s: Session | null): s is Session =>
  !!s && !s.machine && !s.side_chat && s.kind !== 'shell' && s.cwd === s.project && agentState(s) === 'running' && s.project !== team.home && !coordinates(team, sessions, s);

/** Makes `s` its project's coordinator, with the Undo that puts the earlier one back (none: the lead bot again). */
export async function coordinate(core: CoreClient, team: Team, s: Session, t: T, say: (text: string) => void) {
  const project = s.project;
  const before = team.coordinators?.[project] ?? '';
  try {
    await setPlace(core, project, 'coordinator', s.id);
  } catch {
    return say(t('lead.coord.failed'));
  }
  await refreshTeam(core);
  const entry: Entry = {
    label: t('lead.coord.undo', { name: sessionName(s), project: basename(project) }),
    undo: async () => {
      await setPlace(core, project, 'coordinator', before);
      await refreshTeam(core);
      setMoved(null);
    },
  };
  setMoved({ session: s.id, project, entry });
  pushUndo(entry);
}

/** "Coordinate from this session" and "Give it a bot…" for the palette, the tree row menu and the header's ⋯ menu. */
export function coordinatorCommands(core: CoreClient, team: Team, sessions: Session[], current: Session | null, t: T, say: (text: string) => void): Command[] {
  const of = (id?: string) => (id ? (sessions.find((s) => s.id === id) ?? null) : current);
  const able = (s: Session | null) => mayCoordinate(team, sessions, s);
  const note = (s: Session | null) => {
    if (!s) return undefined;
    if (coordinates(team, sessions, s)) return t('lead.coord.already', { project: basename(s.project) });
    const now = coordinatorOf(team, sessions, s.project);
    return now ? t('lead.coord.moves', { name: sessionName(now) }) : t('lead.coord.note', { project: basename(s.project) });
  };
  // Optional and secondary (F1): the existing Add a leader flow, offered while the project has no lead bot.
  const botFor = (s: Session | null) => !!s && !s.machine && !s.side_chat && s.kind !== 'shell' && s.cwd === s.project && s.project !== team.home && !leadOf(team, s.project);
  return [
    {
      id: 'session.coordinate',
      title: t('lead.coord.cmd'),
      enabled: able(current),
      why: note(current),
      enabledFor: ({ session }) => able(of(session)),
      whyFor: ({ session }) => note(of(session)),
      noteFor: ({ session }) => note(of(session)),
      run: () => current && able(current) && void coordinate(core, team, current, t, say),
    },
    {
      id: 'session.give-bot',
      title: t('lead.coord.bot'),
      enabled: botFor(current),
      enabledFor: ({ session }) => botFor(of(session)),
      noteFor: () => t('lead.coord.botNote'),
      run: () => current && askLeader(current.project),
    },
  ];
}

/** The header's mark (mockup F1): the session's own name stays; the badge says it coordinates. */
export function CoordinatorBadge({ t }: { t: T }) {
  return (
    <span className="coord-badge" data-coordinator>
      <StrokeIcon name="flag" size={12} />
      {t('lead.coord.badge')}
    </span>
  );
}

// "Not now" on a bot offer, per core row (this window's storage; memory only when it is blocked).
const OFFERS_OFF = 'nunchiro.coordOfferOff';
const offersOff = new Set<string>(
  (() => {
    try {
      return JSON.parse(localStorage.getItem(OFFERS_OFF) ?? '[]') as string[];
    } catch {
      return [];
    }
  })(),
);

/** A core row in a chat (chat/Rows.tsx, types.ts `CoreRow`). `coordinated`: the quiet line where the session became its
 *  project's coordinator (mockup F1), with Undo while the switch's Undo is pending (the newest such row only), and the
 *  optional bot offer while the project has no lead bot. `direction` and `direction-stopped`: the goal run's card (F3),
 *  waiting, reported or stopped; `pinned` draws a waiting card's copy near the composer. */
export function CoreRowView({ row, last, pinned, keys }: { row: CoreRow; last: boolean; pinned?: boolean; keys?: boolean }) {
  const t = useHtmlLangT();
  const team = useTeamNow();
  const session = useContext(Pending).session;
  const m = useMoved();
  const pending = useUndo().entry;
  const [offer, setOffer] = useState(() => !offersOff.has(row.id));
  const core = coreNow();
  if ((row.kind === 'direction' || row.kind === 'direction-stopped') && session && core) {
    return <DirectionCard core={core} t={t} session={session} of={row.of} row={row.kind} pinned={pinned} keys={keys ?? true} />;
  }
  if (row.kind !== 'coordinated' || !row.place) return null;
  const place = row.place;
  const undo = last && !!pending && m?.session === session?.id && pending === m?.entry;
  const notNow = () => {
    offersOff.add(row.id);
    try {
      localStorage.setItem(OFFERS_OFF, JSON.stringify([...offersOff].slice(-500)));
    } catch {
      // memory only
    }
    setOffer(false);
  };
  return (
    <div className="coord-after" data-core-row={row.kind}>
      <p className="coord-line" role="status">
        <StrokeIcon name="flag" size={12} />
        <span>{t('lead.coord.done', { project: basename(place) })}</span>
        <button type="button" className="linkish" onClick={() => openPlace(place)}>
          {t('lead.coord.openRules')}
        </button>
        {undo && (
          <button type="button" className="linkish" onClick={() => void runUndo()}>
            {t('mw.undo')}
          </button>
        )}
      </p>
      {last && offer && !leadOf(team, place) && (
        <div className="coord-offer">
          <StrokeIcon name="agent" size={16} />
          <p>
            <b>{t('lead.coord.offer')}</b> {t('lead.coord.offerNote')}
          </p>
          <button type="button" className="btn" onClick={() => askLeader(place)}>
            {t('lead.coord.bot')}
          </button>
          <button type="button" className="btn q" onClick={notNow}>
            {t('lead.coord.notNow')}
          </button>
        </div>
      )}
    </div>
  );
}
