// Lead structure stage 2 (mockup docs/design/lead-structure-m1 F3): a goal run. Above the coordinator's composer a chip
// offers depth when the message about to be sent has cheap, fixed signals (no model decides): "Set a test command" (or Enter)
// sends it with the core's direction step, "Just do it" sends it as it is and hides the chip for that session. The
// coordinator then drafts the Direction card (`nunchiro task direction`); the core keeps it, and nothing staffs a seat
// until the user presses Start here (a user-only op). Under "Act, then report" the card is the run's report.
import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import type { CoreClient } from '../api';
import { rawError } from '../errors';
import type { T } from '../i18n';
import { KeyChip } from '../KeyChip';
import { PLAIN } from '../plainText';
import { sessionName } from '../sessionNames';
import { agentState, type Session } from '../types';
import { useTasks, type Place } from './tasks';

/** Words that say the work runs while the user is away or until it is finished. */
const AWAY = /\b(while (i'?m|i am) (away|out|asleep|gone)|overnight|all night|until (it'?s |it is )?(done|finished|complete))\b/i;

/** A goal run's signals in `text`: away words, or two or more of the project's other open sessions and open tasks
 *  named. */
export function goalSignal(text: string, others: Session[], tasks: string[] = []): boolean {
  if (AWAY.test(text)) return true;
  const low = text.toLowerCase();
  const names = [...others.filter((s) => agentState(s) === 'running').map(sessionName), ...tasks].map((n) => n.toLowerCase()).filter((n) => n.length >= 4);
  // Whole words only: "Search index" is not named by "searching indexes".
  const named = (n: string) => new RegExp(`(^|[^\\p{L}\\p{N}])${n.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}($|[^\\p{L}\\p{N}])`, 'u').test(low);
  return new Set(names.filter(named)).size >= 2;
}

/** What "Set a test command" (or Enter while the chip shows) adds to the message: the core's direction step, for the agent. */
export const DIRECTION_STEP =
  '\n\n(Nunchiro: this is a goal run. Before any seat starts, write its direction: `nunchiro task direction "<the goal in one line>" --accept "<what done means>"... [--due HH:MM]`. The test command comes from the user\'s rules; the user starts it.)';

// Per session: "Just do it" hides the chip there for good (this window's storage; memory only when it is blocked).
const KEY = 'nunchiro.goalChip.off';
const off = new Set<string>(
  (() => {
    try {
      return JSON.parse(localStorage.getItem(KEY) ?? '[]') as string[];
    } catch {
      return [];
    }
  })(),
);
const subs = new Set<() => void>();
let n = 0;
export function dismissGoalChip(session: string) {
  off.add(session);
  n++;
  try {
    localStorage.setItem(KEY, JSON.stringify([...off].slice(-200)));
  } catch {
    // memory only
  }
  subs.forEach((f) => f());
}
export const useGoalChipOff = (session: string | undefined) => {
  useSyncExternalStore(
    (f) => (subs.add(f), () => subs.delete(f)),
    () => n,
  );
  return !!session && off.has(session);
};

export function GoalChip({ t, onJudge, onJust }: { t: T; onJudge: (from: HTMLElement) => void; onJust: (from: HTMLElement) => void }) {
  return (
    <div className="goal-chip" role="group" aria-label={t('goal.chip.ask')} data-goal-chip>
      <GoalIcon />
      <span>{t('goal.chip.ask')}</span>
      <button type="button" className="btn sm" onClick={(e) => onJudge(e.currentTarget)}>
        {t('goal.chip.judge')}
      </button>
      <button type="button" className="btn sm q" onClick={(e) => onJust(e.currentTarget)}>
        {t('goal.chip.just')}
      </button>
    </div>
  );
}

const GoalIcon = () => (
  <svg className="oi si" width={14} height={14} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.4} aria-hidden="true" focusable="false">
    <circle cx="8" cy="8" r="6" />
    <circle cx="8" cy="8" r="2.5" />
  </svg>
);

/** What asks the user during the run, from the place's rules. */
const asksOf = (t: T, p: Place) => [p.ask_main !== false && t('goal.card.asksMain'), p.ask_merge && t('goal.card.asksWork'), t('goal.card.asksOutward')].filter(Boolean).join(', ');

/** The coordinator's Direction card (mockup F3, after): a waiting draft with Edit and Start (⌘↩), or a started run's
 *  report under "Act, then report". */
export function DirectionCard({ core, t, session, connected, sessions }: { core: CoreClient; t: T; session: Session; connected: boolean; sessions: Session[] }) {
  const { place } = useTasks(core, session.project, connected, sessions);
  const d = place?.direction;
  const [editing, setEditing] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<boolean | 'redrafted' | 'moved' | 'unread'>(false);
  const [fields, setFields] = useState({ goal: '', done: '', judge: '', stop: '', judged: false });
  const [hidden, setHidden] = useState<number | null>(null); // a report the user closed (its `at`)
  const box = useRef<HTMLDivElement>(null);
  const waits = !!d && !d.started;
  const judge = d?.judge !== undefined ? d.judge : (place?.judge ?? place?.judge_found ?? '');
  const start = async () => {
    if (!d || busy || !fit) return;
    setBusy(true);
    setFailed(false);
    try {
      // One request: the draft read (its `at`) and every field as shown or edited; an emptied done box clears the lines.
      const f = editing ? fields : { goal: d.goal, done: (d.done ?? []).join('\n'), judge, stop: d.stop ?? '' };
      // The project's own test command goes by name: the one shown can be older than the project, and Start reads it anew.
      const byName = d.judge === undefined && place?.judge === undefined && !(editing && fields.judged);
      const why = byName ? 'default' : f.judge;
      await core.request({ op: 'task', operation: 'direction-start', project: session.project, id: String(d.at), all: true, text: f.goal, accept: f.done.split('\n').map((x) => x.trim()).filter(Boolean), due: f.stop, why });
      setEditing(false);
    } catch (e) {
      const raw = rawError(e);
      setFailed(raw.includes('changed the direction') ? 'redrafted' : raw.includes('checkout moved since this card') ? 'moved' : raw.includes('could not be read when this card was drafted') ? 'unread' : true);
    } finally {
      setBusy(false);
    }
  };
  // The core's own checks (ledger/goal.rs), so Start never sends what it refuses: HH:MM, at most 8 done lines.
  const lines = fields.done.split('\n').filter((x) => x.trim());
  // A stop time that passed since the draft's day (the core refuses it) waits for the user's edit.
  const late = !!d?.stop && waits && nextAt(d.stop, d.at) <= Date.now() && (!editing || fields.stop.trim() === d.stop);
  const fit = !late && (!editing || ((!fields.stop.trim() || /^([01]\d|2[0-3]):[0-5]\d$/.test(fields.stop.trim())) && lines.length <= 8));
  const startRef = useRef(start);
  startRef.current = start;
  // ⌘↩ starts it while the focus is in the card, or nowhere in particular (the composer keeps its own ⌘↩).
  useEffect(() => {
    if (!waits) return;
    const on = (e: KeyboardEvent) => {
      if (e.key !== 'Enter' || !e.metaKey || e.shiftKey || e.altKey || e.isComposing) return;
      const a = document.activeElement;
      if (a && a !== document.body && !box.current?.contains(a)) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      void startRef.current();
    };
    // Capture: before the app's own key handlers, which would otherwise take ⌘↩ first.
    window.addEventListener('keydown', on, true);
    return () => window.removeEventListener('keydown', on, true);
  }, [waits]);
  // A started run shows again as a report: at once under act-then-report, or when its stop time came.
  // Ended: still the report it was (its judge's commit, or no judge), never the waiting card.
  if (!d || (d.ended && waits) || (d.started && !d.report && !d.stopped) || (!waits && hidden === d.at)) return null;
  const kind = waits ? 'waits' : d.stopped ? 'stopped' : 'report';
  const edit = () => (setFields({ goal: d.goal, done: (d.done ?? []).join('\n'), judge, stop: d.stop ?? '', judged: false }), setEditing(true));
  return (
    <div className="coord-after" data-direction={kind}>
      <p className="coord-line" role="status">
        <GoalIcon />
        <span>{kind === 'stopped' ? t('goal.line.stopped', { at: d.stop ?? '' }) : t(waits ? 'goal.line.card' : 'goal.line.report')}</span>
      </p>
      <div className="dir-card" ref={box} role="group" aria-label={t('goal.card.title')}>
        <div className="dir-head">
          <GoalIcon />
          <b>{t('goal.card.title')}</b>
          <span className="dim">{d.ended ? (d.judged ? t('goal.card.endedJudged', { commit: d.judged.slice(0, 10) }) : t('goal.card.endedNoJudge')) : kind === 'stopped' ? t('goal.card.stoppedAt', { at: clock(d.stopped ?? Date.now()) }) : t(waits ? 'goal.card.waits' : 'goal.card.started')}</span>
        </div>
        <dl className="dir-rows">
          <dt>{t('goal.card.goal')}</dt>
          <dd>{editing ? <input {...PLAIN} aria-label={t('goal.card.goal')} value={fields.goal} maxLength={300} onChange={(e) => setFields({ ...fields, goal: e.target.value })} /> : d.goal}</dd>
          <dt>{t('goal.card.done')}</dt>
          <dd>
            {editing ? (
              <textarea {...PLAIN} aria-label={t('goal.card.done')} rows={3} value={fields.done} onChange={(e) => setFields({ ...fields, done: e.target.value })} />
            ) : (
              <ul>
                {(d.done ?? []).map((x, i) => (
                  <li key={`${i}:${x}`}>{x}</li>
                ))}
              </ul>
            )}
          </dd>
          <dt>{t('goal.card.judge')}</dt>
          <dd>
            {editing ? (
              <input {...PLAIN} aria-label={t('goal.card.judge')} className="mono" value={fields.judge} maxLength={300} onChange={(e) => setFields({ ...fields, judge: e.target.value, judged: true })} />
            ) : judge ? (
              <>
                <code>{judge}</code> <span className="dim">{t(d.judge !== undefined ? 'goal.card.judgeSet' : 'goal.card.judgeRules')}</span>
              </>
            ) : (
              t('lead.rules.none')
            )}
          </dd>
          {(editing || d.stop) && (
            <>
              <dt>{t('goal.card.stopAt')}</dt>
              <dd data-stop>{editing ? <input {...PLAIN} aria-label={t('goal.card.stopAt')} className="dir-stop" placeholder="07:00" value={fields.stop} maxLength={5} onChange={(e) => setFields({ ...fields, stop: e.target.value })} /> : whenText(t, d.stop!, d.started ?? Date.now())}</dd>
            </>
          )}
          <dt>{t('goal.card.asks')}</dt>
          <dd>{place && asksOf(t, place)}</dd>
          {waits && d.untrusted && (
            <>
              <dt>{t('goal.card.unreviewedTitle')}</dt>
              <dd data-untrusted>{t('goal.card.noPoint')}</dd>
            </>
          )}
          {waits && !!d.unreviewed_count && (
            <>
              {/* Commits since the user last accepted the checkout that are not exactly reviewed merges: Start accepts them. */}
              <dt>{t('goal.card.unreviewedTitle')}</dt>
              <dd data-unreviewed={d.unreviewed_count}>
                {t('goal.card.unreviewed', { n: d.unreviewed_count })}
                <ul>
                  {(d.unreviewed ?? []).map((x) => (
                    <li key={x}>
                      <code>{x}</code>
                    </li>
                  ))}
                  {d.unreviewed_count > (d.unreviewed ?? []).length && <li>{t('goal.card.unreviewedMore', { n: d.unreviewed_count - (d.unreviewed ?? []).length })}</li>}
                </ul>
              </dd>
            </>
          )}
        </dl>
        <div className="dir-foot">
          <span className="dim">{late ? t('goal.card.late', { at: d.stop ?? '' }) : failed === 'redrafted' ? t('goal.card.redrafted') : failed === 'moved' ? t('goal.card.moved') : failed === 'unread' ? t('goal.card.unread') : failed ? t('lead.way.failed') : kind === 'stopped' ? t('goal.card.whyStopped') : t(waits ? 'goal.card.why' : 'goal.card.whyAct')}</span>
          {waits ? (
            <>
              {!editing && (
                <button type="button" className="btn" onClick={edit}>
                  {t('goal.card.edit')}
                </button>
              )}
              <button type="button" className="btn p dir-start" disabled={busy || !fit} onClick={() => void start()}>
                {t('goal.card.start')} <KeyChip binding="Meta+Enter" bindings={{}} />
              </button>
            </>
          ) : (
            <button type="button" className="btn q" onClick={() => setHidden(d.at)}>
              {t('lead.coord.notNow')}
            </button>
          )}
        </div>
      </div>
    </div>
  );
}

/** The first local `HH:MM` strictly after `from` (as the core's `schedule::next_at`). */
export function nextAt(hhmm: string, from: number): number {
  const [h, m] = hhmm.split(':').map(Number);
  const at = new Date(from);
  at.setHours(h, m, 0, 0);
  if (at.getTime() <= from) at.setDate(at.getDate() + 1);
  return at.getTime();
}
const clock = (ms: number) => new Date(ms).toTimeString().slice(0, 5);
/** "07:00", or "01:00 tomorrow" when the next such time is on another day than `from`'s. */
function whenText(t: T, hhmm: string, from: number) {
  const at = new Date(nextAt(hhmm, from));
  return at.toDateString() === new Date(from).toDateString() ? hhmm : t('goal.card.tomorrow', { at: hhmm });
}
