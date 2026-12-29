// The weekly lessons card in Decisions (approved mockup): at most five lessons, each kept or not by one press and taken
// back by Undo until the card is closed. A bar and the agents' marks in the Usage page's colours show where it stands. The core owns the rules (ledger/lessons.rs); the card shows only what it said.
import { useLayoutEffect, useRef, useState, type MouseEvent } from 'react';
import type { CoreClient } from '../api';
import { LineIcon } from '../bots/BotMemory';
import '../bots/night-tidy.css';
import { plain } from '../chat/pending';
import { ErrorLine, rawError } from '../errors';
import type { Key, T } from '../i18n';
import { Icon } from '../icons/Icon';
import { openSetting } from '../settings/agents/open';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { AgentLogo } from '../tree/AgentLogo';
import { useProjectName } from '../tree/projectNames';
import './lessons.css';
import { areaOf, noteOp, titled } from './notes';
import { useWeeks, type Week, type WeekLesson } from './weeks';

type Press = 'keep' | 'not_keep' | 'undo';
interface Props { core: CoreClient; t: T; say: (words: string) => void }
const waits = (l: WeekLesson) => l.state === 'waits';
const pressKey = (l: WeekLesson) => `${l.id}:${l.no}`;
const AGENTS = { claude: 'Claude', codex: 'Codex', antigravity: 'Antigravity' };
/** The mark of the agent that proposed the lesson; a plain note where the core did not name one that has a mark. */
function Mark({ agent }: { agent: WeekLesson['agent'] }) {
  if (!agent || agent === 'other') return <span className="ls-mark"><StrokeIcon name="note" size={14} /></span>;
  return <span className="ls-mark" role="img" aria-label={AGENTS[agent]}><AgentLogo kind={agent === 'antigravity' ? 'acp' : agent} name={agent} /></span>;
}
/** The first sentence is the lesson, the rest is how to use it. */
function Words({ text }: { text: string }) {
  const end = text.indexOf('. ') + 1;
  return <span className="nt-text"><b>{end ? text.slice(0, end) : text}</b>{end > 0 && text.slice(end)}</span>;
}
const day = (at: number) => new Date(at).toLocaleDateString(document.documentElement.lang || 'en', { month: 'short', day: 'numeric' });
/** A button that goes leaves the focus on what is around it; a user who went on to another control keeps it. */
const focusLost = (at: Element | null) => !document.activeElement || document.activeElement.contains(at);

/** The weeks of `place` (every project without one), and the words a screen reader hears after a press. */
export function LessonWeeks({ core, t, place }: Omit<Props, 'say'> & { place?: string }) {
  const all = useWeeks();
  const nameOf = useProjectName(all.map((w) => w.project)); // a project of a week can have no session yet
  const weeks = all.filter((w) => !place || w.project === place);
  const [said, say] = useState('');
  const closing = useRef<string | null>(null);
  const live = useRef<HTMLParagraphElement>(null);
  useLayoutEffect(() => {
    if (!closing.current || weeks.some((w) => w.project === closing.current)) return;
    closing.current = null;
    say(t('lessons.said.closed'));
    if (focusLost(live.current)) live.current?.focus();
  });
  return (
    <>
      {weeks.map((w) => (
        <LessonsCard key={`${w.project}:${w.made}`} w={w} name={nameOf(w.project)} core={core} t={t} say={say} onClosing={(on) => (closing.current = on ? w.project : null)} />
      ))}
      <p ref={live} className="sr" role="status" tabIndex={-1}>{said}</p>
    </>
  );
}

function LessonsCard({ w, name, core, t, say, onClosing }: Props & { w: Week; name: string; onClosing: (on: boolean) => void }) {
  const card = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState<Set<string>>(new Set());
  const [err, setErr] = useState<Record<string, string>>({});
  const pressed = useRef<WeekLesson | null>(null);
  // "Room again" is news only to a user who saw the list full on this card.
  const wasFull = useRef(false);
  wasFull.current ||= w.full;
  const left = w.lessons.filter(waits).length;
  const settled = !left;
  const kept = w.lessons.filter((l) => l.state === 'kept');
  const dropped = w.lessons.filter((l) => l.state === 'not_kept');
  const rest = w.waiting - left;
  const [before, after] = t('lessons.done', { n: '|', total: w.lessons.length }).split('|');
  const title = t(w.lessons.length === 1 ? 'lessons.title.one' : 'lessons.title.other', { n: w.lessons.length, project: name });

  // The pressed button goes when the core's next snapshot has the answer: the lesson's new button takes the focus.
  useLayoutEffect(() => {
    const was = pressed.current;
    const now = was && w.lessons.find((l) => l.id === was.id);
    if (!was || now?.no === was.no) return;
    pressed.current = null;
    if (!now) return;
    if (focusLost(card.current)) card.current?.querySelector<HTMLElement>(`[data-lesson="${CSS.escape(now.id)}"] [data-act="${waits(now) ? 'keep' : 'undo'}"]`)?.focus();
    say(waits(now) ? t('lessons.said.undone') : `${t(now.state === 'kept' ? 'lessons.said.kept' : 'lessons.said.notKept')} ${left ? t('lessons.said.left', { n: left }) : t('lessons.said.all')}`);
  });

  const send = (key: string, op: Record<string, unknown>, failed: () => void) => {
    if (busy.has(key)) return false;
    const mark = (on: boolean) => setBusy((b) => ((n) => (on ? n.add(key) : n.delete(key), n))(new Set(b)));
    const at = key.split(':')[0];
    mark(true);
    setErr(({ [at]: _, ...others }) => others);
    noteOp(core, op).catch((e) => (failed(), mark(false), setErr((all) => ({ ...all, [at]: rawError(e) }))));
    return true;
  };
  const press = (l: WeekLesson, operation: Press) => {
    const scope = operation === 'keep' && { scope: { kind: 'project', project: w.project, area: areaOf(l.cites ?? undefined) } };
    if (send(pressKey(l), { operation, id: l.id, nos: [l.no], ...scope }, () => pressed.current?.id === l.id && (pressed.current = null))) pressed.current = l;
  };
  const close = () => {
    // "Not now" hides the week until the next one; it answers nothing.
    if (send('close', { operation: settled ? 'close' : 'hide', nos: w.lessons.map((l) => l.no) }, () => onClosing(false))) onClosing(true);
  };
  // The second click of a double click would answer or undo with the button that came under the pointer.
  const once = (run: () => void) => (e: MouseEvent) => void (e.detail < 2 && run());

  const nth = (l: WeekLesson) => ({ n: w.lessons.indexOf(l) + 1, task: l.task });
  const button = (l: WeekLesson, act: Press, label: Key, name: Key) => (
    <button key={act} type="button" className="b" data-act={act} aria-label={t(name, nth(l))} aria-disabled={busy.has(pressKey(l)) || undefined} onClick={once(() => press(l, act))}>
      {act !== 'undo' && <Icon name={act === 'keep' ? 'check' : 'x'} size={12} />}
      {/* In a span: web/src's rule for a button with only an icon counts no bare text, and would make this one lower than Undo. */}
      <span>{t(label)}</span>
    </button>
  );
  const undo = (l: WeekLesson) => button(l, 'undo', 'lessons.undo', 'lessons.undoOf');
  const under = (l: WeekLesson) => (
    <>
      {l.note_stays && <span className="ls-meta">{t('lessons.noteStays')}</span>}
      <ErrorLine t={t} error={err[l.id]} className="dc-hint err" />
    </>
  );
  const row = (l: WeekLesson) => {
    const why = `why-${l.id}`;
    const shown = open.has(l.id);
    return (
      <div key={l.id} className="ls-row" role="group" aria-label={t('lessons.nth', nth(l))} data-lesson={l.id} data-agent={l.agent} data-said={waits(l) ? undefined : l.state}>
        <div className="ls-from">
          <Mark agent={l.agent} />
          <b title={titled(l.role)}>{titled(l.role)}</b>
          <span className="ls-meta">{day(l.at)}</span>
          <button type="button" className="b ls-why" data-act="why" aria-expanded={shown} aria-controls={why} aria-label={t('lessons.whyOf', nth(l))} onClick={() => setOpen((o) => ((n) => (n.delete(l.id) || n.add(l.id), n))(new Set(o)))}>
            {t('lessons.why')}
            <Icon name="chevron-right" size={12} />
          </button>
        </div>
        <Words text={plain(l.text)} />
        <div className="sc-seen" id={why} hidden={!shown}>
          <p className="ls-task">{t('lessons.source', { task: l.task, date: day(l.at) })}</p>
          {l.title && <p><b>{plain(l.title)}</b></p>}
          {l.explain ? (
            <dl>
              <dt>{t('lessons.happened')}</dt><dd>{plain(l.explain.happened)}</dd>
              <dt>{t('lessons.ifKept')}</dt><dd>{plain(l.explain.keep)}</dd>
              <dt>{t('lessons.ifNot')}</dt><dd>{plain(l.explain.leave)}</dd>
            </dl>
          ) : <p>{l.evidence ? plain(l.evidence) : t('lessons.noEvidence')}</p>}
        </div>
        {l.outside !== 'none' && (
          <span className="ls-meta">
            <span className="nt-src">
              <LineIcon name={l.outside === 'not_known' ? 'unknown' : l.outside} />
              {t(`lessons.outside.${l.outside}`)}
            </span>
          </span>
        )}
        {l.missing && <p className="ls-gone">{t('lessons.gone', { file: plain(l.cites ?? '') })}</p>}
        <div className="ls-acts">
          {waits(l) ? (
            <>
              {button(l, 'keep', 'lessons.keep', 'lessons.keepOf')}
              {button(l, 'not_keep', 'lessons.notKeep', 'lessons.notKeepOf')}
            </>
          ) : (
            <>
              <span className="ls-said" data-kept={l.state === 'kept' || undefined}>
                <Icon name={l.state === 'kept' ? 'check' : 'x'} size={12} />
                {t(l.state === 'kept' ? 'lessons.kept' : 'lessons.notKept')}
              </span>
              {undo(l)}
            </>
          )}
        </div>
        {under(l)}
      </div>
    );
  };
  const group = (label: Key, all: WeekLesson[]) =>
    all.length > 0 && (
      <div className="ls-tile" role="group" aria-label={t(label)} data-said={all[0].state}>
        <h4>
          <Icon name={all[0].state === 'kept' ? 'check' : 'x'} size={12} />
          {t(label)}
          <b>{all.length}</b>
        </h4>
        {all.map((l) => (
          <div key={l.id} className="ls-done" data-lesson={l.id} data-agent={l.agent}>
            <Mark agent={l.agent} />
            <div>
              <span className="nt-text">{plain(l.text)}</span>
              {under(l)}
            </div>
            {undo(l)}
          </div>
        ))}
      </div>
    );
  return (
    <div ref={card} className="deccard hosted nt ls" role="group" aria-label={title} data-item={`lessons:${w.project}`} data-lessons data-settled={settled ? '' : undefined} onKeyDown={(e) => e.key === 'Enter' && e.repeat && e.preventDefault()}>
      <div className="nt-head">
        <StrokeIcon name="note" size={14} />
        <b>{title}</b>
      </div>
      {w.lessons.length > 1 && <div className="ls-bar" aria-hidden="true">{w.lessons.map((l) => <i key={l.id} data-said={waits(l) ? undefined : l.state} />)}</div>}
      <p className="ls-sum">
        <span>{settled ? t('lessons.allAnswered') : left < w.lessons.length ? <>{before}<b>{w.lessons.length - left}</b>{after}</> : t('lessons.thisWeek')}</span>
        {rest > 0 && <span>{t(rest === 1 ? 'lessons.more.one' : 'lessons.more.other', { n: rest })}</span>}
      </p>
      <p className="nt-note dim">
        {settled ? t('lessons.note.settled') : t('lessons.note.open')}
        {settled && kept.length > 0 && ` ${t('lessons.note.remove')}`}
      </p>
      {!settled && wasFull.current && (
        <div className="ls-full">
          <p className="ls-gone" aria-hidden={!w.full || undefined}>{t('lessons.full')}</p>
          {!w.full && <p className="dim">{t('lessons.room')}</p>}
        </div>
      )}
      {settled ? <>{group('lessons.kept', kept)}{group('lessons.notKept', dropped)}</> : <div className="ls-list">{w.lessons.map(row)}</div>}
      <ErrorLine t={t} error={err.close} className="dc-hint err" />
      <div className="nt-foot">
        {kept.length > 0 && <button type="button" className="dc-link" onClick={() => openSetting('notes', 'notes')}>{t('lessons.seeNotes')}</button>}
        <span className="sp" />
        <button type="button" className="b" data-act="close" aria-disabled={busy.has('close') || undefined} onClick={once(close)}>{t(settled ? 'lessons.close' : 'lead.roleCard.notNow')}</button>
      </div>
    </div>
  );
}
