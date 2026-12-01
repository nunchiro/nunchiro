// Project notes' cards (project_notes.rs): design first's one question at a time (in the coordinator's chat, as the
// mockup's F5 ask card, and in Decisions), and the coordinator's roadmap for the user's yes (in Decisions).
import { useState } from 'react';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import type { Decision } from '../types';
import { basename } from '../tree';
import { askCore } from '../lead/lead';
import { plain } from '../chat/pending';
import { NOTES_DIR } from './projectNotes';

type Answer = { type: 'choose'; index: number } | { type: 'deny' } | { type: 'allow_once' };
// `confirmed`: given on the card, which shows the whole roadmap or the question with each option (the core refuses a
// card kind's yes without it). A design question's yes is the option picked.
const answer = (d: Decision, a: Answer) => askCore({ op: 'answer', item: d.id, answer: a, confirmed: a.type !== 'deny' });

/** One design question: an option button each (the first the primary), and Tell me more. */
export function DesignAsk({ t, d }: { t: T; d: Decision }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  if (d.owner?.type !== 'design') return null;
  const go = (a: Answer) => {
    setBusy(true);
    setError(null);
    answer(d, a).catch((e) => (setBusy(false), setError(e)));
  };
  return (
    <div className="design-ask" role="group" aria-label={plain(d.owner.question)} data-item={d.id}>
      <b>{plain(d.owner.question)}</b>
      <div className="opts">
        {d.owner.options.map((o, i) => (
          <button key={i} type="button" className={`to-btn${i === 0 ? ' primary' : ''}`} disabled={busy} onClick={() => go({ type: 'choose', index: i })}>
            {plain(o)}
          </button>
        ))}
        <button type="button" className="to-btn quiet" disabled={busy} onClick={() => go({ type: 'deny' })}>
          {t('pnotes.tellMore')}
        </button>
      </div>
      <ErrorLine t={t} error={error} />
    </div>
  );
}

/** The coordinator's roadmap, as it would be written: Write it, or Not now. */
export function RoadmapCard({ t, d }: { t: T; d: Decision }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  if (d.owner?.type !== 'roadmap') return null;
  const go = (a: Answer) => {
    setBusy(true);
    setError(null);
    answer(d, a).catch((e) => (setBusy(false), setError(e)));
  };
  return (
    <div className="deccard hosted mcard rcard" role="group" aria-label={t('pnotes.roadmapCard', { project: basename(d.owner.place) })} data-item={d.id} data-roadmap-card>
      <div className="dc-head">
        <b>{t('pnotes.roadmapCard', { project: basename(d.owner.place) })}</b>
      </div>
      <p className="sched-line">{t('pnotes.roadmapCardLine', { path: `${NOTES_DIR}/roadmap.md` })}</p>
      <pre className="to-note">{plain(d.owner.text)}</pre>
      <ErrorLine t={t} error={error} />
      <div className="dc-btns">
        <button type="button" className="b y" data-act="write-roadmap" disabled={busy} onClick={() => go({ type: 'allow_once' })}>
          {t('pnotes.roadmapWrite')}
        </button>
        <button type="button" className="b" data-act="not-now" disabled={busy} onClick={() => go({ type: 'deny' })}>
          {t('lead.roleCard.notNow')}
        </button>
      </div>
    </div>
  );
}
