// The card detail's story of the work (the locked mockup): what goes on now, the steps, the goal, what comes next and the
// reasons. Each text says who wrote it and when; a part without a stored fact says so or stays away, and nothing is guessed.
import type { ReactNode } from 'react';
import { STAGES, waitsTask } from './taskHelpers';
import type { TaskView } from '../lead/tasks';
import type { T } from './Board';
import { DoneText } from './DoneText';
import type { Card, CardText } from './model';
import type { StepAt } from './steps';
import { finished } from './tasks';
import { ago } from './WatchGrid';
import { whyWords } from './why';

/** The open question of the card's session: its id in Decisions, its words, and who asks. */
export type Ask = { id: string; text: string; who: string; outside?: CardText['outside'] };
type Said = { text: ReactNode; by: string; at?: number; outside?: CardText['outside'] };

const OUTCOME = { done: 'board.story.done', failed: 'board.story.failed', blocked: 'board.story.blocked' } as const;
export const outcomeWord = (t: T, outcome?: keyof typeof OUTCOME) => (outcome && outcome in OUTCOME ? t(OUTCOME[outcome]) : '');

/** The writer, the age, and what the writer had read from outside, in the words of the decision cards (StepCard.tsx). */
export function By({ t, now, by, at, outside }: { t: T; now: number } & Omit<Said, 'text'>) {
  return (
    <span className="wd-by">
      {[by, at && ago(t, Math.max(0, now - at))].filter(Boolean).join(' · ')}
      {outside && <span data-after-reading={outside}>{t('card.afterReading', { source: t(`card.source.${outside}`) })}</span>}
    </span>
  );
}

const written = (t: T, x: CardText): Said => ({
  text: x.text,
  by: t('board.story.wrote', { who: x.by === 'user' ? t('board.hist.you') : x.role ? `${x.name} (${x.role})` : x.name }),
  at: x.at,
  outside: x.outside,
});

function Written({ t, now, x }: { t: T; now: number; x: CardText }) {
  const { text, ...by } = written(t, x);
  return (
    <>
      <p>{text}</p>
      <By t={t} now={now} {...by} />
    </>
  );
}

const CLOSED = { merged: 'board.story.closed.merged', done: 'board.story.closed.done', removed: 'board.story.closed.removed' } as const;
/** How the task ended, in plain words. "Nothing to do for you" only for a merge that the core recorded: the close left no
 *  work open, each pull request is merged, and none of its sessions asks (`asking`). */
function ended(t: T, card: Card, closed: NonNullable<TaskView['closed']>, asking: boolean): Said | null {
  if (!(closed.how in CLOSED)) return null;
  const words = t(closed.open_work ? 'board.story.closed.open' : CLOSED[closed.how as keyof typeof CLOSED]);
  const open = closed.how !== 'merged' || asking || closed.open_work || card.links?.some((l) => l.kind === 'pr' && l.seen !== 'merged');
  return { text: open ? words : `${words}${words.endsWith('。') ? '' : ' '}${t('board.story.closed.nothing')}`, by: t(closed.how === 'merged' ? 'board.story.core' : 'board.story.recorded'), at: closed.at };
}

const Part = ({ name, children }: { name: string; children: ReactNode }) => (
  <section className="wd-part" aria-label={name}>
    <h3>{name}</h3>
    {children}
  </section>
);

/** The newest words first: the open question, how it ended, a core fact newer than the Lead's line, what it waits for, the
 *  line. Without them the last message of the agent (`said`), and without that the core's reason. */
export function Now({ t, now, card, task, line, ask, asking, said, saidBy, answer, extra }: { t: T; now: number; card: Card; task?: TaskView; line?: CardText | null; ask?: Ask; asking: boolean; said: string; saidBy: string; answer?: () => void; extra?: ReactNode }) {
  const rows: Said[] = [];
  if (ask) rows.push({ text: ask.text, by: t('board.story.asked', { who: ask.who }), outside: ask.outside });
  const fact = card.newest_fact;
  const end = task?.closed && ended(t, card, task.closed, asking);
  if (end) rows.push(end);
  else if (fact && !(ask && fact.kind === 'ask') && (!line || fact.at > line.at))
    rows.push({ text: (fact.kind === 'signal' && outcomeWord(t, card.result?.outcome)) || fact.text, by: fact.name ?? t('board.story.core'), at: fact.at });
  const queued = card.source === 'item' && !!card.ready && !card.ready_now && !card.not_now && !finished(card);
  if (task && waitsTask(task) && !task.seats?.length) {
    const [first, ...more] = task.blockers!;
    rows.push({
      text: queued
        ? (more.length ? t('board.ready.after.other', { n: more.length + 1 }) : t('board.ready.after.one', { title: first.title }))
        : (more.length ? t('board.story.waits.other', { n: more.length + 1 }) : t('board.story.waits.one', { title: first.title })),
      by: t('board.story.core'),
    });
  } else if (queued && card.item_status === 'waiting') {
    rows.push({ text: t('board.ready.afterWait'), by: t('board.story.core') });
  }
  // On a finished card the close says it; what went on before is over.
  if (line && !(finished(card) && rows.length)) rows.push(written(t, line));
  if (!rows.length && said) rows.push({ text: <DoneText text={said} />, by: saidBy });
  const why = card.source === 'item' && !finished(card) ? card.why : null;
  if (!rows.length && why) rows.push({ text: whyWords(t, why), by: t('board.story.core') });
  const go = answer && (
    <button type="button" className="bdbtn wd-go" onClick={answer}>
      {t('board.story.answer')}
    </button>
  );
  return (
    <div className="wdr wd-now" data-row="block">
      <span className="wdk sr">{t(card.source === 'item' ? 'board.story.now' : 'board.watch.row.done')}</span>
      {rows.map((r, i) => (
        <div key={i}>
          {typeof r.text === 'string' ? <p>{r.text}</p> : r.text}
          {i === 0 && go}
          {(r.by || r.at) && <By t={t} now={now} by={r.by} at={r.at} outside={r.outside} />}
        </div>
      ))}
      {!rows.length && go}
      {extra}
      {!rows.length && !go && !extra && <span className="dim">{t('board.watch.noSummary')}</span>}
      {!rows.length && go}
    </div>
  );
}

/** Plan stays away while nothing records a plan (steps.ts), and on a finished card (`over`) each step without a record. */
export function Steps({ t, at, over }: { t: T; at: StepAt[]; over: boolean }) {
  if (over && !at.some(Boolean)) return null;
  return (
    <ol className="wd-steps" aria-label={t('board.story.steps')}>
      {STAGES.map((s, i) => (at[i] || (s !== 'plan' && !over)) && (
        <li key={s} data-step={s} data-at={at[i] || undefined}>
          {t(`tboard.stage.${s}`)}
          <span className="sr"> · {t(at[i] === '' ? 'board.story.step.none' : at[i] === 'done' ? 'board.story.step.done' : 'board.story.step.now')}</span>
        </li>
      ))}
    </ol>
  );
}

/** The goal, the acceptance lines as they were agreed (no mark: no fact says which one is met), and the review's verdict. */
export function Goal({ t, now, goal, fallbackGoal, accept, task, stale }: { t: T; now: number; goal?: CardText | null; fallbackGoal?: string; accept?: string[]; task?: TaskView; stale: boolean }) {
  const review = task?.review;
  const lines = accept?.length ? accept : task?.accept;
  return (
    <Part name={t('board.story.goal')}>
      {goal ? <Written t={t} now={now} x={goal} /> : fallbackGoal ? <p>{fallbackGoal}</p> : <p className="dim">{t('board.story.noGoal')}</p>}
      {!!lines?.length && (
        <ul>
          {lines.map((a, i) => (
            <li key={i}>{a}</li>
          ))}
        </ul>
      )}
      {review && (
        <p data-verdict={stale ? 'stale' : review.pass ? 'pass' : 'changes'}>
          {t(stale ? 'board.brief.stale' : review.pass ? 'board.story.passed' : 'board.story.changes')} <By t={t} now={now} by={review.name} at={review.at} />
        </p>
      )}
    </Part>
  );
}

export function Next({ t, now, next, children }: { t: T; now: number; next?: CardText | null; children: ReactNode }) {
  return (
    <Part name={t('board.story.next')}>
      {next && <Written t={t} now={now} x={next} />}
      {children}
    </Part>
  );
}

export function Notes({ t, now, notes }: { t: T; now: number; notes: CardText[] }) {
  const isAnswer = (n: CardText) => n.by === 'user' && n.role === 'answer';
  const answers = notes.filter(isAnswer);
  const ordinary = notes.filter((n) => !isAnswer(n));
  return (
    <>
      {!!answers.length && (
        <Part name={t('board.story.answers')}>
          {answers.map((n, i) => (
            <div className="wd-answer" key={i}>
              <time className="wd-by">{new Date(n.at).toLocaleDateString(document.documentElement.lang || undefined)}</time>
              <p>{n.text}</p>
              {n.outside && <By t={t} now={now} by="" outside={n.outside} />}
            </div>
          ))}
        </Part>
      )}
      {!!ordinary.length && (
        <Part name={t('board.story.notes')}>
          {ordinary.map((n, i) => (
            <div key={i}>
              <Written t={t} now={now} x={n} />
            </div>
          ))}
        </Part>
      )}
    </>
  );
}
