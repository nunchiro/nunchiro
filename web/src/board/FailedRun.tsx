// The detail of a failed scheduled run (runs.ts): why it failed, when the schedule runs next, and what the user can do.
import { useState, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, knownOrRaw } from '../errors';
import { nextExact, runScheduleNow, useScheduleList } from '../schedule/schedules';
import type { Session } from '../types';
import type { T } from './Board';
import type { Card } from './model';

/** The reason in the user's language when the window knows it, else the core's words. */
export const failedWords = (t: T, card: Card) => t('board.run.failed', { reason: knownOrRaw(t, card.note) });

export function FailedRun({ t, core, card, session, open, children }: { t: T; core: CoreClient; card: Card; session?: Session; open: (id: string) => void; children: ReactNode }) {
  const schedule = useScheduleList()?.find((s) => s.id === card.id);
  const next = schedule && nextExact(t, schedule);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  // The log is the run's session. A run that could not start has none, and then there is no button.
  const log = session ? () => open(session.id) : null;
  const again = () => {
    setBusy(true);
    setError(null);
    void runScheduleNow(core, card.id).then(
      // The card and this panel go. The keyboard stays on the Board: on its first card, else in its search field.
      () => requestAnimationFrame(() => document.activeElement === document.body && document.querySelector<HTMLElement>('.board .wcard, .board .bsearch input')?.focus()),
      (e: unknown) => (setError(e), setBusy(false)),
    );
  };
  return (
    <>
      <div className="wdr wd-now" data-row="block">
        <span className="wdk sr">{t('board.story.now')}</span>
        <div>
          <p>{failedWords(t, card)}</p>
          {next && <p>{t('board.run.next', { when: next })}</p>}
        </div>
        <div className="wd-run">
          <button type="button" className="bdbtn wd-go" disabled={busy} onClick={again}>
            {t('look8.card.runAgain')}
          </button>
          {log && (
            <button type="button" className="bdbtn" onClick={log}>
              {t('board.run.log')}
            </button>
          )}
        </div>
        <ErrorLine t={t} error={error} className="wd-start-err" />
      </div>
      {children}
    </>
  );
}
