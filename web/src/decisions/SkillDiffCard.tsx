// Managed skill diff proposal and revert card (OwnerAsk::SkillDiff).
// Renders skill name, optional work item link, outside/taint warning, revert banner, colored unified diff hunks,
// and Approve / Reject actions (always passing confirmed=true on Approve).
import { useState } from 'react';
import { plain } from '../chat/pending';
import { ErrorLine, rawError } from '../errors';
import type { Answer } from '../queue/answer';
import { age } from '../tree';
import type { OnAnswer, T } from '../tree/DecisionLine';
import type { Decision } from '../types';

function lineClass(line: string): string {
  if (line.startsWith('@@')) return 'sd-hunk';
  if (line.startsWith('+')) return 'sd-add';
  if (line.startsWith('-')) return 'sd-del';
  return 'sd-ctx';
}

export function SkillDiffCard({ d, onAnswer, t }: { d: Decision; onAnswer: OnAnswer; t: T }) {
  const [err, setErr] = useState('');
  const [busy, setBusy] = useState(false);
  if (d.owner?.type !== 'skill_diff') return null;
  const { name, hunks, item, outside, revert } = d.owner;
  const skillName = plain(name);
  const title = revert
    ? t('skillDiff.revertTitle', { name: skillName })
    : t('skillDiff.title', { name: skillName });

  const send = async (answer: Answer, confirmed: boolean) => {
    setErr('');
    setBusy(true);
    try {
      await onAnswer(d, answer, confirmed);
    } catch (e) {
      setErr(rawError(e));
      setBusy(false);
    }
  };

  return (
    <div
      className="deccard hosted sd-card"
      role="group"
      aria-label={title}
      data-item={d.id}
      data-skill-diff={skillName}
      data-revert={revert ? 'true' : undefined}
    >
      <div className="dwh">
        <b>{title}</b>
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <div className="dc-item">
        {revert && <p className="sd-banner sd-revert">{t('skillDiff.revertBanner')}</p>}
        {/* Said once: the card's after-reading line, or this when the proposing session is gone. Muted, never red. */}
        {outside && !d.after_reading && <p className="sd-banner sd-outside">{t('skillDiff.outsideWarning')}</p>}
        {item && <p className="dc-why">{t('skillDiff.item', { item: plain(item) })}</p>}
        <pre className="sd-diff" aria-label={t('skillDiff.diffLabel')}>
          {hunks.flatMap((hunk, hi) =>
            hunk.split('\n').map((line, li) => (
              <span key={`${hi}-${li}`} className={`sd-line ${lineClass(line)}`}>
                {plain(line)}
                {'\n'}
              </span>
            )),
          )}
        </pre>
        <ErrorLine t={t} error={err} className="dc-hint err" />
        <div className="dc-btns">
          <button
            type="button"
            className="b y"
            data-act="approve"
            disabled={busy}
            onClick={() => void send({ type: 'allow_once' }, true)}
          >
            {revert ? t('skillDiff.revertApprove') : t('skillDiff.approve')}
          </button>
          <button
            type="button"
            className="b d"
            data-act="reject"
            disabled={busy}
            onClick={() => void send({ type: 'deny' }, false)}
          >
            {t('skillDiff.reject')}
          </button>
        </div>
      </div>
    </div>
  );
}
