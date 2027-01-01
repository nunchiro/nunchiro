// Small pieces of the Inspector's rows: the one icon column every row starts with, who a session is (a bot's face or the
// agent's logo), and the line icons the icon modules do not have.
import type { ReactNode } from 'react';
import { LEAD_FACE } from '../bots/bots';
import { Face, farFace } from '../bots/Face';
import { coordinates } from '../lead/coordinator';
import { botHere, leadSeatMate, type Team } from '../lead/lead';
import { useFleet } from '../machines/fleet';
import { sessionName } from '../sessionNames';
import { Provider, type MarkState } from '../tree/RowIcon';
import type { T } from '../tree/state';
import { shownStatus, type Session } from '../types';

/** A tooltip on what is no button: the keyboard and a screen reader reach it too. */
export const tipped = (...words: (string | undefined)[]) => {
  const text = words.filter(Boolean).join(' · ');
  return text ? { tabIndex: 0, 'data-tip': text, 'aria-description': text } : {};
};

/** `mark` draws the state's edge under the icon. */
export const Ico = ({ mark, children }: { mark?: MarkState; children: ReactNode }) => (
  <span className="insp-ico" data-mark={mark} aria-hidden="true">
    {children}
  </span>
);

export const isLead = (team: Team, sessions: Session[], s: Session) => s.machine ? s.project_lead === 'current' : coordinates(team, sessions, s) || !!leadSeatMate(s, team);

/** The name of the bot whose seat this is; undefined for any other session (its logo says which agent it is). */
export const botName = (team: Team, s: Session) => (s.teammate ? (team.bots?.find((b) => b.id === s.teammate) ?? team.teammates.find((m) => m.id === s.teammate))?.name : undefined);

export function Who({ s, team, sessions, mark, t }: { s: Session; team: Team; sessions: Session[]; mark?: MarkState; t: T }) {
  const fleet = useFleet();
  const bot = botHere(s, team);
  const face = bot?.face ?? (isLead(team, sessions, s) ? LEAD_FACE : undefined);
  return (
    <Ico mark={mark}>
      {farFace(t, fleet, s, 18) ?? (face ? <Face t={t} face={face} name={bot?.name ?? sessionName(s)} eyes={shownStatus(s) === 'working' ? 'work' : 'rest'} size={18} botId={s.teammate} sidecar={bot ? team.faces?.[bot.id] : undefined} /> : <Provider s={s} size={14} />)}
    </Ico>
  );
}
