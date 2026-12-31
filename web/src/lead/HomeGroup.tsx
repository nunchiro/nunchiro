// Ticket 990 slice d (H2 ③): Home in the tree. While a Home teammate exists, a "Home" group sits above the projects: one
// row per Home teammate (the lead first, with its Lead tag), its seat's state when it runs and a quiet "not running" when
// not; a press opens the seat. Every bot keeps its row, also at rest. A bot's child is in Lineage and colours its bot; any
// other session of the folder keeps its row under the first bot (the tab strip shows one project, so nothing else leads to it).
// Ticket 1032 (owner 11-21, mockup docs/design/bot-statusbar-1121/index.html 3-5): with no Home teammate the group still
// shows, with one quiet row that opens the set-up ("Name your assistant"); folding the group hides it. Ticket 1130 C7:
// the folder's sessions sit under that row: no bot's row leads to their tabs yet.
import { useEffect, useState, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { sessionName } from '../sessionNames';
import { rowState, type RowState } from '../tree';
import { shownStatus } from '../types';
import { openWaiting } from '../queue/Knock';
import { readyLine } from '../chat/readyLine';
import { WtRow, type WtRowProps } from '../tree/RowIcon';
import { machineOf, sessionSlot, twinNames } from '../tree/marks';
import { askNewBot, LEAD_FACE, openBots } from '../bots/bots';
import { Face } from '../bots/Face';
import { useChiefTitle } from '../bots/chiefTitle';
import type { Session } from '../types';
import { restKey, seatOf, showSeat, sitsHere, type Team } from './lead';
import { dueToday, freshOf, openDigest, useDaily } from '../digest/digest';
import './lead.css';

export const homeMates = (team: Team) => team.teammates.filter((m) => !m.project).sort((a, b) => Number(!!b.lead) - Number(!!a.lead));

// The Sidebar draws the group in one of two places (before or under "this Mac"), so it mounts again when the machine
// list arrives: what the user unfolded is kept here, not in the instance.
const kept = { folded: false };

interface HomeGroupProps {
  t: T;
  core: CoreClient;
  team: Team;
  sessions: Session[];
  /** The row in front: the open session, or the bot whose child is open. */
  current: string | null;
  onOpen: (id: string) => void;
  /** The tree's own row state, count and machine sign (Sidebar.tsx), so a bot's row reads as every other row. */
  marksOf: (own: Session) => Pick<WtRowProps, 'lead' | 'pill'>;
  signOf: (machine: string, twin: boolean) => Pick<WtRowProps, 'machine' | 'where' | 'away'>;
  /** The View menu's toggle: a bot's running children under its row. */
  kidsOf: (own: Session, twins: ReadonlySet<string>) => ReactNode;
  kidNames: (rows: Session[]) => { name: string; machine: string }[];
  /** Child → the session at the top of its chain. */
  owners: ReadonlyMap<string, string>;
  /** The tree's row of an ordinary session. */
  rowOf: (s: Session, state: RowState, twins: ReadonlySet<string>) => ReactNode;
  bars: ReactNode;
}

export function HomeGroup({ t, core, team, sessions, current, onOpen, marksOf, signOf, kidsOf, kidNames, owners, rowOf, bars }: HomeGroupProps) {
  const [folded, fold] = useState(kept.folded);
  const title = useChiefTitle(t);
  const setFolded = (v: boolean) => fold((kept.folded = v));
  /** Its envelope: the session and the list of its waiting messages. */
  const openLate = (id: string) => (onOpen(id), openWaiting(id));
  const mates = homeMates(team);
  const here = sessions.filter((s) => s.project === team.home && s.state !== 'closed' && !s.account_tab && !s.side_chat);
  // A seat that failed or just ended is no live seat, but its row still says so.
  const seats = mates.map((m) => seatOf(sessions, m.id, team.home) ?? here.find((s) => sitsHere(s, m.id) && s.state !== 'closed' && ['fail', 'done'].includes(sessionSlot(s, Date.now()).mark)) ?? null);
  const isMate = (s: Session) => mates.some((m) => sitsHere(s, m.id));
  // The sessions no bot's row leads to: no one's child, or the child of a seat that ended and has no row any more.
  const plain = here.filter((s) => {
    const top = sessions.find((x) => x.id === owners.get(s.id));
    return !isMate(s) && (!top || (isMate(top) && !seats.includes(top)));
  });
  const twins = twinNames([
    ...mates.flatMap((m, i) => (seats[i] ? [{ name: m.name, machine: machineOf(seats[i]) }] : [])),
    ...plain.map((s) => ({ name: sessionName(s), machine: machineOf(s) })),
    ...kidNames([...seats.filter((s) => s !== null), ...plain]),
  ]);
  const front = sessions.find((s) => s.id === current);
  const stateOf = (list: Session[], lead = false): RowState => rowState({ path: '', name: '', sessions: list }, list, undefined, Date.now(), undefined, t, lead);
  const quiet = (id: string): RowState => ({ kind: 'new', tone: 'idle', tip: [t(restKey(sessions, id))] });
  const name = t('assistants.title');
  return (
    // Ticket 1032: before set-up the group is a rare control, so its head and row take no one-key hint label (quiet).
    <div className="grp home-grp" data-home data-hint-quiet={!mates.length || undefined} role="group" aria-label={name}>
      <div className="row head">
        <button className="chev" data-hint-quiet aria-expanded={!folded} aria-label={t(folded ? 'tree.expand' : 'tree.collapse', { name })} onClick={() => setFolded(!folded)}>
          <Icon name={folded ? 'chevron-right' : 'chevron-down'} size={10} />
        </button>
        <button className="n" onClick={() => setFolded(!folded)}>
          <b>{name}</b>
        </button>
        {bars}
        <button className="padd" aria-label={t('bots.new')} title={t('bots.new')} onClick={() => askNewBot()} />
        <button className="padd botsgo" aria-label={t('bots.open')} title={t('bots.open')} onClick={() => openBots()}>
          <Icon name="people" size={14} />
        </button>
      </div>
      {/* The Digest's row and its once-a-day opening do not wait for the group to unfold. */}
      <DigestRow core={core} t={t} />
      {!folded && (
        <div className="guide">
          {mates.map((m, i) => {
            const seat = seats[i];
            const live = seat && seatOf(sessions, m.id, team.home);
            const bot = team.bots?.find((b) => b.id === m.id);
            return (
              <div key={m.id} className="home-mate" data-mate={m.id}>
                <span className="wtwrap">
                  <WtRow
                    name={m.name}
                    {...(seat ? { ...marksOf(seat), ...signOf(machineOf(seat), twins.has(m.name)) } : { lead: { face: <Face t={t} face={bot?.face ?? LEAD_FACE} name={m.name} eyes="rest" size={18} botId={m.id} sidecar={team.faces?.[m.id]} />, mark: undefined } })}
                    tag={m.lead ? title : undefined} // the office's lead carries its role title; the section keeps its own name
                    note={seat ? undefined : t(restKey(sessions, m.id))}
                    seat={seat ?? undefined}
                    cacheIds={seat ? [seat.id] : undefined}
                    state={seat ? stateOf([seat], !!m.lead) : quiet(m.id)}
                    slotLabel={seat && shownStatus(seat) === 'ready' ? readyLine(t, seat, !!m.lead) : undefined}
                    sessionId={seat?.id}
                    selected={!!seat && sitsHere(front, m.id)}
                    onOpen={(late) => (late ? openLate(late) : live ? onOpen(live.id) : showSeat(core, m.id, onOpen))}
                    t={t}
                  />
                </span>
                {seat && kidsOf(seat, twins)}
                {i === 0 && plain.map((s) => rowOf(s, stateOf([s]), twins))}
              </div>
            );
          })}
        </div>
      )}
      {!folded && !mates.length && (
        <span className="wtwrap home-setup">
          <button className="row wt2 idle" data-home-setup onClick={() => askNewBot('chief')}>
            <span className="n">
              <span className="nm">{title}</span>
            </span>
            <span className="tm">{t('assistants.setUp')}</span>
            <span className="ic">
              <Icon name="person" size={14} />
            </span>
          </button>
        </span>
      )}
      {/* Ticket 1130 C7 (mockup first-use-b-1130): with no teammate yet, the folder's sessions (Quick setup's first one) sit under the set-up row. */}
      {!folded &&
        !mates.length &&
        here.map((s) => (
          <span className="wtwrap home-kid" key={s.id}>
            <WtRow name={sessionName(s)} state={stateOf([s])} sessionId={s.id} selected={s.id === current} onOpen={(late) => (late ? openLate(late) : onOpen(s.id))} seat={s} cacheIds={[s.id]} t={t} />
          </span>
        ))}
    </div>
  );
}

/** Lead structure m5 F3: the Digest's row at the top of Home, with how many lines are new; it opens the Digest tab, and
 *  opens it by itself once a day as Settings > General says. Shown while something is new to read; never the needs-you
 *  colour. */
function DigestRow({ core, t }: { core: CoreClient; t: T }) {
  const { d } = useDaily(core);
  const fresh = d ? freshOf(d) : 0;
  useEffect(() => {
    if (d && fresh > 0 && dueToday(d.shows)) openDigest(false);
  }, [d, fresh]);
  if (!fresh && !d?.brief) return null;
  return (
    <span className="wtwrap home-digest">
      <button className="row wt2 idle" data-digest-row onClick={() => openDigest()}>
        <span className="n">
          <span className="nm">{t('digest.title')}</span>
        </span>
        {fresh > 0 && <span className="tm dg-row-new">{t('digest.new', { n: fresh })}</span>}
        <span className="ic">
          <Icon name="list-unordered" size={14} />
        </span>
      </button>
    </span>
  );
}
