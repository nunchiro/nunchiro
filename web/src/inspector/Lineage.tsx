// The Inspector's Lineage section (tree-and-permissions spec §1.5, §1.7): the parent of the session in view, its running
// children and its previous ones, in the shared row grammar (tree/RowIcon.tsx marks and slot). The per-session `subagents`
// read runs only while this section is open (spec §1.7 scale rule), every REFRESH_MS while the session runs; a closed
// section keeps the children of its last read. Hidden when the session has no parent and no children.
import { Icon } from '../icons/Icon';
import { useEffect, useMemo, useState } from 'react';
import type { CoreClient } from '../api';
import { agentName } from '../chat/conversation';
import { blocked, useHeld } from '../chat/held';
import { chatPill, useFleet } from '../machines/fleet';
import { MachinePill } from '../machines/MachinePill';
import { openSession } from '../tree';
import { KidPeek } from '../tree/KidPeek';
import { readKids, REFRESH_MS, type Nest } from '../tree/kids';
import { RowSlot } from '../tree/RowIcon';
import type { T } from '../tree/state';
import { agentState, status, statusKey, type Kid, type Session } from '../types';
import { fold, kidRow, PAGE, sessionRow, split, type LRow } from './rows';
import type { Team } from '../lead/lead';
import { sessionName } from '../sessionNames';
import { botName, isLead, tipped, Who } from './Parts';
import { Section } from './Section';
import { stateView } from './state';
import '../tree/rowmark.css';

function useSubagents(core: CoreClient, session: Session, open: boolean): Kid[] {
  const [read, setRead] = useState<{ id: string; kids: Kid[] }>({ id: session.id, kids: [] });
  const mine = read.id === session.id ? read.kids : [];
  // Idle CPU, as the sidebar's read (tree/kids.tsx): read on open and when the session's turn state moves; on the timer
  // only while the session works or one of its children still runs.
  const moving = session.attention.working || mine.some((k) => k.state === 'working' || (k.state === 'unknown' && k.started_at !== undefined));
  const turn = `${status(session)} ${session.completion_seq ?? 0}`;
  useEffect(() => {
    if (!open || session.kind === 'shell' || agentState(session) !== 'running') return;
    let live = true;
    const ask = () =>
      readKids(core, session.id).then(
        (kids) => {
          if (live) setRead({ id: session.id, kids });
        },
        () => {},
      );
    void ask();
    const timer = moving ? window.setInterval(ask, REFRESH_MS) : 0;
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [core, session.id, session.kind, open, moving, turn]); // eslint-disable-line react-hooks/exhaustive-deps
  return mine;
}

/** Which agent a row is, for a reader that does not see its logo or face. */
const Kind = ({ s }: { s: Session }) => <span className="sr">{agentName(s.kind, s.acp_agent)}</span>;

/** A provider's own subagent sits in no seat, so its parent's face is not its own: it shows the agent's logo. */
const NO_TEAM: Team = { teammates: [], home: '' };

export function Lineage({ core, session, sessions, team, t }: { core: CoreClient; session: Session; sessions: Session[]; team: Team; t: T }) {
  const [open, setOpen] = useState(true);
  const [all, setAll] = useState(false);
  const [prevOpen, setPrevOpen] = useState(false);
  const [pages, setPages] = useState(1);
  const [peek, setPeek] = useState<Nest | null>(null);
  const fleet = useFleet();
  const kids = useSubagents(core, session, open);
  const [, tick] = useState(0);
  const now = Date.now();
  const parent = session.parent ? sessions.find((s) => s.id === session.parent) : undefined;
  const held = !!useHeld(parent?.id);
  const rows = useMemo(() => [...sessions.filter((s) => s.parent === session.id).map((s) => sessionRow(s, now)), ...kids.map((k) => kidRow(k, session, now))], [sessions, kids, session, now]);
  const mark = parent && sessionRow(parent, now).mark;
  const says = parent && stateView(t, parent, now, { lead: isLead(team, sessions, parent), first: held && blocked(parent) });
  const { running, previous } = split(rows);
  const ticking = open && running.some((row) => row.mark === 'work' && row.ms !== undefined);
  useEffect(() => {
    if (!ticking) return;
    const timer = window.setInterval(() => tick((n) => n + 1), 1000);
    return () => window.clearInterval(timer);
  }, [ticking]);
  if (!parent && !rows.length) return null;
  const { shown, more } = fold(running, all);
  const needs = running.filter((r) => r.mark === 'need').length;
  const failed = running.filter((r) => r.mark === 'fail').length;
  const go = (r: LRow) => {
    if (r.session) return openSession(r.id);
    const kid = kids.find((k) => k.id === r.id);
    if (kid) setPeek(kid);
  };
  const row = (r: LRow) => {
    // Only a child that runs on another machine than its parent says where: the parent's own stands above.
    const here = (r.machine ?? '') === (session.machine ?? '');
    const pill = here ? null : r.machine ? chatPill({ machine: r.machine }, fleet.machines) : (fleet.machines.find((m) => m.local)?.name ?? null);
    const role = r.session ? botName(team, r.of) : undefined;
    return (
      <li key={r.id}>
        <button type="button" className="lrow" data-mark={r.mark} data-row={r.id} onClick={() => go(r)}>
          <Who s={r.of} team={r.session ? team : NO_TEAM} sessions={r.session ? sessions : []} mark={r.mark} t={t} />
          <Kind s={r.of} />
          <span className="lrow-name">
            <span className="lrow-label">
              <span className="lrow-n">{r.name}</span>
              {role && <span className="lrow-role"> · {role}</span>}
            </span>
            {pill && <MachinePill name={pill} label={t('machineUi.runsHere', { machine: pill })} />}
          </span>
          <RowSlot state={r.mark} ms={r.ms} asks={r.asks} t={t} />
        </button>
      </li>
    );
  };
  const seen = previous.slice(0, pages * PAGE);
  return (
    <Section id="lineage" title={t('inspector.lineage')} open={open} onToggle={setOpen} count={running.length ? String(running.length) : undefined} countTone={needs ? 'need' : failed ? 'fail' : undefined} tip={[needs && t('inspector.needsN', { n: needs }), failed && t('inspector.failedN', { n: failed })].filter(Boolean).join(' · ') || undefined}>
      {parent && (
        <div className="insp-row">
          <Who s={parent} team={team} sessions={sessions} mark={mark} t={t} />
          <Kind s={parent} />
          {/* The line under the logo is a colour only: the word of the parent's own state line says it, after "working" when a message waits meanwhile. */}
          <span className="insp-grow insp-cut" role="group" {...tipped(says?.mark === 'held' && mark === 'work' ? t(statusKey(parent)) : undefined, says?.title)}>
            {botName(team, parent) ?? sessionName(parent)}
            <span className="insp-dim insp-lower"> · {t('inspector.parent')}</span>
          </span>
          <button type="button" className="btn sm" onClick={() => openSession(parent.id)}>
            {t('inspector.openParent')}
          </button>
        </div>
      )}
      {running.length > 0 && (
        <>
          <ul className="lin-list" aria-label={t('inspector.running')}>
            {shown.map(row)}
          </ul>
          {more > 0 && (
            <button type="button" className="insp-more" onClick={() => setAll(true)}>
              {t('inspector.showMore', { n: more })}
            </button>
          )}
        </>
      )}
      {previous.length > 0 && (
        <>
          <button type="button" className="insp-acc insp-under" aria-expanded={prevOpen} onClick={() => setPrevOpen(!prevOpen)}>
            <span className="insp-grow">{t('inspector.previous')}</span>
            <span className="insp-dim">{previous.length}</span>
            <Icon name="chevron-down" size={12} />
          </button>
          {prevOpen && (
            <>
              <ul className="lin-list" aria-label={t('inspector.previous')}>
                {seen.map(row)}
              </ul>
              {previous.length > seen.length && (
                <button type="button" className="insp-more" onClick={() => setPages(pages + 1)}>
                  {t('inspector.showMore', { n: previous.length - seen.length })}
                </button>
              )}
            </>
          )}
        </>
      )}
      {peek && <KidPeek core={core} peek={{ session: session.id, kid: peek, lineage: true }} kid={peek} onClose={() => setPeek(null)} onParent={() => setPeek(null)} t={t} />}
    </Section>
  );
}
