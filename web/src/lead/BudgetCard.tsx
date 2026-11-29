// A goal run's or a day's budget at 80% (mockup docs/design/lead-structure-m5/index.html, F4): the core's own card.
// Each account's use against the limit, or "usage unknown"; what happens with no answer; Stop at the limit, or the yes
// that adds 10 points of the week for this run or today. Only the user answers it (ledger/budget.rs).
import { useState } from 'react';
import { plain } from '../chat/pending';
import { ErrorLine } from '../errors';
import { Icon } from '../icons/Icon';
import type { Answer } from '../queue/answer';
import { basename } from '../tree';
import type { OnAnswer, T } from '../tree/DecisionLine';
import type { Decision } from '../types';
import '../notes/notes.css';
import './lead.css';
import '../schedule/schedule.css';

export function BudgetCard({ d, onAnswer, t }: { d: Decision; onAnswer: OnAnswer; t: T }) {
  const ask = d.owner?.type === 'budget' ? d.owner : null;
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<unknown>(null);
  if (!ask) return null;
  const run = ask.scope === 'run';
  const send = async (a: Answer) => {
    setErr(null);
    setBusy(true);
    try {
      await onAnswer(d, a, a.type === 'allow_once');
    } catch (e) {
      setErr(e);
      setBusy(false);
    }
  };
  const title = t(run ? 'budget.card.run' : 'budget.card.day');
  return (
    <div className="deccard hosted mcard rcard" role="group" aria-label={`${title}: ${plain(d.text)}`} data-item={d.id} data-budget-card={ask.scope}>
      <div className="mc-head">
        <Icon name="info" size={14} />
        <b>
          {title} · {plain(basename(ask.place))}
        </b>
      </div>
      <p className="sched-line">{t('budget.card.used', { used: ask.used, limit: ask.limit })}</p>
      {ask.lines.map((l) => (
        <p key={l} className="sched-line" data-budget-line>
          {plain(l)}
        </p>
      ))}
      <small className="sched-by">{t(run ? 'budget.card.noAnswerRun' : 'budget.card.noAnswerDay', { limit: ask.limit })}</small>
      <ErrorLine t={t} error={err} className="dc-hint err" />
      <div className="dc-btns mc-btns">
        <button type="button" className="b y" data-act="add-budget" disabled={busy} onClick={() => void send({ type: 'allow_once' })}>
          {t(run ? 'budget.card.addRun' : 'budget.card.addDay')}
        </button>
        <button type="button" className="b" data-act="stop-at-limit" disabled={busy} onClick={() => void send({ type: 'deny' })}>
          {t('budget.card.stop')}
        </button>
      </div>
    </div>
  );
}
