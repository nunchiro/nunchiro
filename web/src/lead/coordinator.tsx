// Lead structure stage 1 (mockup docs/design/lead-structure-m1 F1): any session can coordinate its project. One
// coordinator per project, the user's choice alone (ledger.rs `Place.coordinator`; the core refuses it from an agent).
// The click moves the role at once, with the one pending Undo (10 s, Cmd+Z); the menu says ahead of time which session
// stops coordinating. A place with no session named is coordinated by its lead bot, as before the setting.
import { useSyncExternalStore } from 'react';
import { busyRetry, type CoreClient } from '../api';
import type { T } from '../i18n';
import type { Command } from '../keys';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { sessionName } from '../sessionNames';
import { leadName } from '../tree/leadName';
import { basename } from '../tree';
import { agentState, type Session } from '../types';
import { push as pushUndo, run as runUndo, useUndo, type Entry } from '../undo/store';
import { askLeader } from './LeaderDialog';
import { askCore, leadOf, readTeam, refreshTeam, seatOf, type Team } from './lead';
import { rawError } from '../errors';
import { openPlace } from './place';
import { setPlace } from './tasks';

/** The session that coordinates `project`: the one the user named, else its lead bot's running seat. */
export function coordinatorOf(team: Team, sessions: Session[], project: string): Session | null {
  const named = team.coordinators?.[project];
  if (named) return sessions.find((s) => s.id === named) ?? null;
  const lead = leadOf(team, project);
  return lead ? seatOf(sessions, lead.id, project || team.home) : null;
}
export const coordinates = (team: Team, sessions: Session[], s: Session) => !s.side_chat && coordinatorOf(team, sessions, s.project)?.id === s.id;

// The session the last click made the coordinator: its chat shows the quiet line and the bot offer (mockup F1, after).
type Moved = { session: string; project: string; entry?: Entry; stays: { name: string; n: number } | null } | null;
let moved: Moved = null;
const subs = new Set<() => void>();
const setMoved = (m: Moved) => ((moved = m), subs.forEach((f) => f()));
export const useMoved = () => useSyncExternalStore((f) => (subs.add(f), () => subs.delete(f)), () => moved);

/** A running agent session in its project's main folder that does not coordinate yet. */
export const mayCoordinate = (team: Team, sessions: Session[], s: Session | null): s is Session =>
  !!s && !s.machine && !s.side_chat && s.kind !== 'shell' && s.cwd === s.project && agentState(s) === 'running' && s.project !== team.home && !coordinates(team, sessions, s);

// How often the user chose who leads each project. A press that waits to ask again compares it before each try: a newer
// choice ends it, or the earlier session would lead in the end.
const choices = new Map<string, number>();
const stored = new Set<(project: string) => void>();
/** Calls `f` for each choice that the core stored, before the team is read again (that read can fail). */
export const onStored = (f: (project: string) => void) => (stored.add(f), () => void stored.delete(f));
/** Stores the user's choice. `seen`: the session that the core named at the press ('' none). Returns the one that the
 *  core names now ('' none, also when the Lead bot leads), or null: a newer choice took its place meanwhile, here or in
 *  another window. */
async function choose(core: CoreClient, project: string, session: string, seen: string, checkFirst = false): Promise<string | null> {
  const mine = (choices.get(project) ?? 0) + 1;
  choices.set(project, mine);
  let checkLead = checkFirst;
  let overtaken = false;
  let now = '';
  const newest = () => !overtaken && choices.get(project) === mine;
  try {
    await busyRetry(async () => {
      // Another window can change the Lead without an event. Read it before Undo and before any retry.
      if (checkLead && newest()) overtaken = ((await readTeam(core)).coordinators?.[project] ?? '') !== seen;
      checkLead = true;
      if (!newest()) return;
      now = (await setPlace(core, project, 'coordinator', session))?.coordinator ?? '';
      stored.forEach((f) => f(project));
    });
  } catch (e) {
    if (newest()) throw e;
  }
  if (overtaken) await refreshTeam(core);
  return newest() ? now : null;
}

/** The running workers that stay with the session that leads until `s` does, counted as the core counts them (`wake.rs` `staying`). */
function staying(team: Team, sessions: Session[], s: Session) {
  const led = coordinatorOf(team, sessions, s.project);
  const n = sessions.filter((x) => led && led.id !== s.id && x.parent === led.id && x.id !== s.id && !x.machine && agentState(x) === 'running').length;
  return led && n ? { name: leadName(led, team), n } : null;
}

/** Makes `s` its project's coordinator, with the Undo that puts the earlier one back (none: the lead bot again). */
export async function coordinate(core: CoreClient, team: Team, sessions: Session[], s: Session, t: T, say: (text: string) => void) {
  const project = s.project;
  const before = team.coordinators?.[project] ?? '';
  let now: string | null;
  const stays = staying(team, sessions, s);
  try {
    now = await choose(core, project, s.id, before);
    if (now === null) return;
  } catch {
    return say(t('lead.coord.failed'));
  }
  await refreshTeam(core);
  const entry: Entry = {
    label: t('lead.coord.undo', { name: sessionName(s), project: basename(project) }),
    undo: async () => {
      await choose(core, project, before, now ?? '', true);
      await refreshTeam(core);
      if (moved?.entry === entry) setMoved(null); // a newer choice has its own line
    },
  };
  setMoved({ session: s.id, project, entry, stays });
  pushUndo(entry);
}

/** "Stop leading": the named session gives the role back (the place's lead bot again, if any), with the Undo. */
async function stopCoordinating(core: CoreClient, s: Session, t: T, say: (text: string) => void) {
  const project = s.project;
  try {
    if ((await choose(core, project, '', s.id)) === null) return;
  } catch {
    return say(t('lead.coord.failed'));
  }
  await refreshTeam(core);
  setMoved(null);
  pushUndo({
    label: t('lead.coord.stopped', { name: sessionName(s), project: basename(project) }),
    undo: async () => {
      await choose(core, project, s.id, '', true);
      await refreshTeam(core);
    },
  });
}

/** "Coordinate from this session" and "Give it a bot…" for the palette, the tree row menu and the header's ⋯ menu. */
export function coordinatorCommands(core: CoreClient, team: Team, sessions: Session[], current: Session | null, t: T, say: (text: string) => void): Command[] {
  const of = (id?: string) => (id ? (sessions.find((s) => s.id === id) ?? null) : current);
  const able = (s: Session | null) => mayCoordinate(team, sessions, s);
  const note = (s: Session | null) => {
    if (!s) return undefined;
    if (coordinates(team, sessions, s)) return t('lead.coord.already', { project: basename(s.project) });
    const now = coordinatorOf(team, sessions, s.project);
    return now ? t('lead.coord.moves', { name: leadName(now, team) }) : t('lead.coord.note', { project: basename(s.project) });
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
      run: () => current && able(current) && void coordinate(core, team, sessions, current, t, say),
    },
    // Only a session the user named: a lead bot's seat coordinates by its bot, which this does not change.
    {
      id: 'session.stop-coordinate',
      title: t('lead.coord.stop'),
      enabled: !!current && team.coordinators?.[current.project] === current.id && coordinates(team, sessions, current),
      enabledFor: ({ session }) => {
        const s = of(session);
        return !!s && team.coordinators?.[s.project] === s.id && coordinates(team, sessions, s);
      },
      run: (id) => {
        const s = of(id) ?? current;
        if (s) void stopCoordinating(core, s, t, say);
      },
    },
    // Coordinator turnover by hand: the ask for the note, then its check (team/turnover.rs).
    {
      id: 'session.handover',
      title: t('turnover.handNow'),
      enabled: !!current && coordinates(team, sessions, current),
      enabledFor: ({ session }) => {
        const s = of(session);
        return !!s && coordinates(team, sessions, s);
      },
      noteFor: () => t('turnover.handNote'),
      run: (id) => {
        const s = of(id) ?? current;
        if (s) void askCore({ op: 'team_turnover', session: s.id, how: 'now' }).catch((e) => say(rawError(e)));
      },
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

/** The same mark as the tree, beside the Lead's name. */
export function CoordinatorBadge({ t, bot }: { t: T; bot: boolean }) {
  return (
    <span className={bot ? 'coord-badge lead-tag' : 'coord-badge'} data-coordinator>
      {t('lead.coord.badge')}
    </span>
  );
}

/** After the click, in that session's chat: the quiet line (Open rules, Undo) and the optional bot offer (mockup F1). */
export function CoordinatorLine({ t, session, team }: { t: T; session: Session; team: Team }) {
  const m = useMoved();
  const pending = useUndo().entry;
  if (!m || m.session !== session.id) return null;
  const offer = !leadOf(team, m.project);
  return (
    <div className="coord-after">
      <p className="coord-line" role="status">
        <StrokeIcon name="flag" size={12} />
        <span>{t('lead.coord.done', { project: basename(m.project) })}</span>
        <button type="button" className="linkish" onClick={() => openPlace(m.project)}>
          {t('lead.coord.openRules')}
        </button>
        {pending && pending === m?.entry && (
          <button type="button" className="linkish" onClick={() => void runUndo()}>
            {t('mw.undo')}
          </button>
        )}
      </p>
      {m.stays && <p className="coord-line coord-stays" role="status">{t(m.stays.n === 1 ? 'lead.coord.stays.one' : 'lead.coord.stays.other', m.stays)}</p>}
      {offer && (
        <div className="coord-offer">
          <StrokeIcon name="agent" size={16} />
          <p>
            <b>{t('lead.coord.offer')}</b> {t('lead.coord.offerNote')}
          </p>
          <button type="button" className="btn" onClick={() => askLeader(m.project)}>
            {t('lead.coord.bot')}
          </button>
          <button type="button" className="btn q" onClick={() => setMoved(null)}>
            {t('lead.coord.notNow')}
          </button>
        </div>
      )}
    </div>
  );
}
