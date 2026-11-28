// Design first in the coordinator's chat (approved lead-structure mockup, frame F5): the quiet line while no session may
// start, with Approve direction and Just do it (the user's alone), and the coordinator's open question as a card.
import { useState } from 'react';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import type { Session } from '../types';
import { DesignAsk } from './NotesCards';
import { notesAct, useOwnerItems } from './projectNotes';

const PEN = 'M10.5 2.75 13.25 5.5 6 12.75H3.25V10Z';

export function DesignFirst({ t, session }: { t: T; session: Session }) {
  const owner = useOwnerItems();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  if (!session.design_first) return null;
  const asks = owner.filter((d) => d.owner?.type === 'design' && d.session_id === session.id);
  const act = (what: 'approve' | 'just-do-it') => {
    setBusy(true);
    setError(null);
    notesAct(what, session.project, session.id).then(
      () => setBusy(false),
      (e) => (setBusy(false), setError(e)),
    );
  };
  return (
    <div className="cin to-wrap" data-design-first>
      <div className="to-quiet" role="status">
        <span className="in">
          <svg viewBox="0 0 16 16" width={14} height={14} fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" focusable="false">
            <path d={PEN} />
          </svg>
          <span>{t('pnotes.designLine')}</span>
          <button type="button" className="to-link" disabled={busy} onClick={() => act('approve')}>
            {t('pnotes.approve')}
          </button>
          <button type="button" className="to-link" disabled={busy} onClick={() => act('just-do-it')}>
            {t('pnotes.justDoIt')}
          </button>
        </span>
      </div>
      {asks.map((d) => (
        <DesignAsk key={d.id} t={t} d={d} />
      ))}
      <ErrorLine t={t} error={error} />
    </div>
  );
}
