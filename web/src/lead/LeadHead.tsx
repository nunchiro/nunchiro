// The lead's chip opens the project Board. A worker's header links back to its lead.
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import { agentState, shownStatus, status, type Session } from '../types';
import { showSeat, type Teammate } from './lead';
import type { Seat, TaskView } from './tasks';
import { homeCount, type Digest } from './homeDigest';
import './lead.css';

/** The lead's one header chip, "N tasks · M needs you" (orange while M > 0) beside the running seats' faces.
 *  A press opens the Board filtered to this project (or All projects for Home). */
export function TeamChip({ t, mate, tasks, sessions, onOpen, digest, waiting = 0, faced, unread }: { t: T; mate: Teammate; tasks: TaskView[]; unread?: boolean; sessions: Session[]; onOpen: () => void; digest?: Digest | null; waiting?: number; faced?: boolean }) {
  const byId = new Map(sessions.map((s) => [s.id, s]));
  const live = tasks.flatMap((x) => (x.closed ? [] : (x.seats ?? []).filter((s) => x.live?.includes(s.session))));
  // Home view: the Home lead's chip reads the core's digest and the Decisions pane's count, "3 projects · 2 needs you".
  const needs = waiting > 0;
  const count = digest ? homeCount(t, digest, waiting) : unread ? t('unread.count') : taskCount(t, tasks, waiting);
  return (
    <button className="lead-room" data-team-chip data-needs={needs || undefined} aria-label={count} data-tip={t('lead.team.open')} onClick={onOpen}>
      <span className="lead-stack" aria-hidden>
        {/* Ticket 1168: the lead's own face is drawn once, at the header's left (bots/Face.tsx); the letter circle stays only
            where the core sent no bot for it. */}
        {!faced && <Avatar letter={mate.name} label={mate.name} c={3} face={null} small />}
        {live.slice(0, 3).map((s) => (
          <Avatar key={s.session} letter={roleWord(t, s.role)} label={t('lead.face', { label: seatLabel(t, s), state: t(`lead.face.${faceOf(s, byId)}`) })} c={hue(s.session)} face={null} small />
        ))}
      </span>
      {count}
    </button>
  );
}

/** What a press on its tree row opens: the most urgent session in it. */
export const urgent = (list: Session[]) => list.find((s) => status(s) === 'waiting') ?? list.find((s) => status(s) === 'failed') ?? list.find((s) => status(s) === 'working') ?? list[0];

type Face = 'you' | 'work' | 'asked' | 'idle' | 'ended';
export const roleWord = (t: T, role: string) => (role === 'reviewer' ? t('lead.role.reviewer') : role === 'builder' ? t('lead.role.builder') : role);
/** "Builder · tax"; a seat `nunchiro task staff` started is already named "<Role> · <task>", so the role is not said twice. */
const seatLabel = (t: T, s: Seat) => {
  const role = roleWord(t, s.role);
  return [role, s.role, s.role.charAt(0).toUpperCase() + s.role.slice(1)].some((r) => s.name.startsWith(`${r} · `)) ? s.name : `${role} · ${s.name}`;
};
/** The header's "3 tasks · 1 needs you" (mockup J ②). `needs` is the place's shared count (tree/decisions.ts `teamWaiting`). */
export function taskCount(t: T, tasks: TaskView[], needs: number) {
  const open = tasks.filter((x) => !x.closed);
  const n = t(open.length === 1 ? 'lead.tasks.one' : 'lead.tasks.other', { n: open.length });
  return needs ? `${n} · ${t('lead.tasks.needs', { n: needs })}` : n;
}
/** A seat keeps its colour wherever its face shows: picked from its session id, one of six. */
export const hue = (id: string) => ([...id].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 0) % 6) + 1;
function faceOf(seat: Seat, byId: Map<string, Session>): Face {
  const s = byId.get(seat.session);
  if (!s || agentState(s) !== 'running') return 'ended';
  const st = shownStatus(s);
  return st === 'waiting' ? 'you' : st === 'working' ? 'work' : st === 'asked' ? 'asked' : 'idle';
}
/** A letter face with one state dot (mockup J `.av`); `face` null draws no dot (the room button's faces). */
export const Avatar = ({ letter, label, c, face, small }: { letter: string; label: string; c: number; face: Face | null; small?: boolean }) => (
  <i className="lead-av" data-c={c} data-face={face ?? undefined} data-sm={small || undefined} role="img" aria-label={label}>
    {letter.slice(0, 1).toUpperCase()}
  </i>
);
export const SeatFaces = ({ t, seats, byId, small }: { t: T; seats: Seat[]; byId: Map<string, Session>; small?: boolean }) => (
  <span className="lead-stack">
    {seats.map((s) => {
      const role = roleWord(t, s.role);
      const face = faceOf(s, byId);
      return <Avatar key={s.session} letter={role} label={t('lead.face', { label: seatLabel(t, s), state: t(`lead.face.${face}`) })} c={hue(s.session)} face={face} small={small} />;
    })}
  </span>
);

/** The first sentence of a role's job: the card's one line. Q9 zh-hans-J19-1: no lookbehind (a SyntaxError before Safari 16.4). */
export const firstLine = (job: string) => job.match(/^[\s\S]*?[.。](?=\s)/)?.[0] ?? job;

/** H2 ②: a session working for a lead: one quiet line, and the way back to the lead's seat. */
export function TeamLine({ t, core, mate, open }: { t: T; core: CoreClient; mate: Teammate; open: (id: string) => void }) {
  return (
    <div className="lead-crumb">
      <span>
        {t('lead.inTeam', { name: mate.name })} · {t('lead.inTeamNote')}
      </span>
      <button onClick={() => showSeat(core, mate.id, open)}>← {t('lead.back')}</button>
    </div>
  );
}
