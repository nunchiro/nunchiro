// Coordinator turnover in the chat (team/turnover.rs; the approved lead-structure mockup, frame F4). On the new session:
// one quiet line, "Turn 150: a fresh session took over · handoff checked: notes, task list · Show note". On the old one:
// a quiet line while it writes its note, and the card when the check failed: a row per check, the sentence that nothing
// starts until the user picks, and Ask it to finish the note (⌘↩, primary), Start anyway, Show note.
import { useEffect, useState } from 'react';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import type { Session } from '../types';
import { askCore } from './lead';
import { notesAct } from '../projectnotes/projectNotes';
import './turnover.css';

/** The mockup's stroke icons (16-unit), as the tree's own inline icons are drawn. */
const ICON = {
  swap: 'M3 5.5h9l-2.5-2.5M13 10.5H4l2.5 2.5',
  warn: 'M8 2.5 14 13H2ZM8 6.5v3M8 11.25v.01',
  check: 'm3.5 8.3 3 2.9 6-6.4',
  x: 'M4 4l8 8M12 4l-8 8',
};
const Svg = ({ d, size = 14 }: { d: string; size?: number }) => (
  <svg viewBox="0 0 16 16" width={size} height={size} fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
    <path d={d} />
  </svg>
);
const hhmm = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });

function Note({ t, note }: { t: T; note: string }) {
  return <pre className="to-note">{note.trim() || t('turnover.noNote')}</pre>;
}

/** On the session that took over: one quiet line at the top of its chat. */
export function TurnoverLine({ t, session }: { t: T; session: Session }) {
  const [open, setOpen] = useState(false);
  const [undone, setUndone] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const to = session.turnover;
  if (to?.state !== 'took_over') return null;
  return (
    <div className="cin to-wrap" data-turnover="took_over">
      <div className="to-quiet" role="note">
        <span className="in">
          <Svg d={ICON.swap} />
          <span>{t(to.anyway ? 'turnover.tookAnyway' : 'turnover.took', { n: to.turn })}</span>
          <button type="button" className="to-link" aria-expanded={open} onClick={() => setOpen(!open)}>
            {t(open ? 'turnover.hideNote' : 'turnover.showNote')}
          </button>
        </span>
      </div>
      {open && <Note t={t} note={to.note} />}
      {/* The place's first handover started its project notes: said once, with Undo (deletes the files). */}
      {to.notes_started && !undone && (
        <div className="to-quiet" role="note" data-notes-started>
          <span className="in">
            <span>{t('pnotes.started')}</span>
            <button type="button" className="to-link" onClick={() => notesAct('undo', session.project).then(() => setUndone(true), setError)}>
              {t('mw.undo')}
            </button>
          </span>
        </div>
      )}
      <ErrorLine t={t} error={error} />
    </div>
  );
}

/** On the old session: the line while it writes its note, and the failed check's card. `shown`: its chat is on screen
 *  (⌘↩ presses the card's primary button then, unless the composer holds words of its own). */
export function TurnoverCard({ t, session, shown }: { t: T; session: Session; shown: boolean }) {
  const [open, setOpen] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(Date.now());
  const to = session.turnover;
  const failed = to?.state === 'failed';
  const act = (how: 'finish' | 'anyway' | 'retry' | 'keep') => {
    if (busy) return;
    setBusy(true);
    setError(null);
    askCore({ op: 'team_turnover', session: session.id, how }).then(
      () => setBusy(false),
      (e) => (setBusy(false), setError(e)),
    );
  };
  useEffect(() => {
    if (!failed || !shown) return;
    const tick = setInterval(() => setNow(Date.now()), 30_000);
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Enter' || !e.metaKey || e.shiftKey || e.altKey || e.ctrlKey) return;
      // Only from this session's own chat or its empty composer: ⌘↩ elsewhere is that place's own key.
      const box = document.activeElement;
      const mine = box instanceof HTMLTextAreaElement && box.id === 'composer' ? box.dataset.draftFor === session.id && !box.value.trim() : !!box?.closest(`.chat[data-session="${session.id}"]`);
      if (!mine) return;
      e.preventDefault();
      e.stopPropagation();
      act('finish');
    };
    window.addEventListener('keydown', key, true);
    return () => (clearInterval(tick), window.removeEventListener('keydown', key, true));
  }); // eslint-disable-line react-hooks/exhaustive-deps
  if (to?.state === 'asking' || to?.state === 'held')
    return (
      <div className="cin to-wrap" data-turnover={to.state}>
        <div className="to-quiet" role="status">
          <span className="in">
            <Svg d={ICON.swap} />
            <span>{t(to.state === 'held' ? 'turnover.held' : 'turnover.asking', { n: to.turn })}</span>
          </span>
        </div>
        <ErrorLine t={t} error={error} />
      </div>
    );
  if (to?.state === 'past')
    return (
      <div className="cin to-wrap" data-turnover="past">
        <div className="to-quiet" role="status">
          <span className="in">
            <Svg d={ICON.swap} />
            <span>{t('turnover.past', { name: session.label, n: to.budget })}</span>
            <button type="button" className="to-link" disabled={busy} onClick={() => act('keep')}>
              {t('turnover.keepIt')}
            </button>
          </span>
        </div>
        <ErrorLine t={t} error={error} />
      </div>
    );
  if (to?.state === 'start_failed')
    return (
      <div className="cin to-wrap" data-turnover="start_failed">
        <div className="to-card" role="group" aria-label={t('turnover.startFailed', { reason: to.reason })}>
          <div className="to-hd">
            <span className="to-warn">
              <Svg d={ICON.warn} size={16} />
            </span>
            <b>{t('turnover.startFailed', { reason: to.reason })}</b>
          </div>
          <p className="to-fine">{t('turnover.startFailedNote')}</p>
          <ErrorLine t={t} error={error} />
          <div className="to-acts">
            <span className="sp" />
            <button type="button" className="to-btn" disabled={busy} onClick={() => act('keep')}>
              {t('turnover.keepSession')}
            </button>
            <button type="button" className="to-btn primary" disabled={busy} onClick={() => act('retry')}>
              {t('turnover.retry')}
            </button>
          </div>
        </div>
      </div>
    );
  if (to?.state !== 'failed') return null;
  const mins = to.written === null ? 0 : Math.floor((now - to.written) / 60_000);
  const n = to.missing.length;
  return (
    <div className="cin to-wrap" data-turnover="failed">
      <div className="to-card" role="group" aria-label={t('turnover.failed')}>
        <div className="to-hd">
          <span className="to-warn">
            <Svg d={ICON.warn} size={16} />
          </span>
          <b>{t('turnover.failed')}</b>
          <span className="m">{t('turnover.failedMeta', { n: to.turn, time: hhmm(to.at) })}</span>
        </div>
        <div className="to-chk">
          <div data-check="notes" data-ok={to.written !== null || undefined}>
            <span className={to.written !== null ? 'ok' : 'no'}>
              <Svg d={to.written !== null ? ICON.check : ICON.x} />
            </span>
            {to.written !== null ? t('turnover.notes') : t('turnover.notesNot')}
            {to.written !== null && <span className="m">{mins < 1 ? t('turnover.notesNow') : t('turnover.notesAgo', { n: mins })}</span>}
          </div>
          <div data-check="tasks" data-ok={n === 0 || undefined}>
            <span className={n === 0 ? 'ok' : 'no'}>
              <Svg d={n === 0 ? ICON.check : ICON.x} />
            </span>
            {n === 0 ? t('turnover.tasksOk') : n === 1 ? t('turnover.tasksOne') : t('turnover.tasksOther', { n })}
            {n > 0 && <span className="m">{to.missing.join(', ')}</span>}
          </div>
        </div>
        <p className="to-fine">{t('turnover.waits')}</p>
        {open && <Note t={t} note={to.note} />}
        <ErrorLine t={t} error={error} />
        <div className="to-acts">
          <button type="button" className="to-btn quiet" aria-expanded={open} onClick={() => setOpen(!open)}>
            {t(open ? 'turnover.hideNote' : 'turnover.showNote')}
          </button>
          <span className="sp" />
          <button type="button" className="to-btn" disabled={busy} onClick={() => act('anyway')}>
            {t('turnover.anyway')}
          </button>
          <button type="button" className="to-btn primary" disabled={busy} onClick={() => act('finish')}>
            {t('turnover.finish')} <kbd className="to-kbd">⌘↩</kbd>
          </button>
        </div>
      </div>
    </div>
  );
}
