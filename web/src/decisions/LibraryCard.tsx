import { library, type LibraryAction } from '../wire/library';
import { useState } from 'react';
import type { CoreClient } from '../api';
import { plain } from '../chat/pending';
import { ErrorLine, rawError } from '../errors';
import type { T } from '../i18n';
import { answerOnce } from '../queue/answer';
import type { Decision } from '../types';

export function LibraryCard({ d, core, t }: { d: Decision; core: CoreClient; t: T }) {
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const card = d.owner;
  if (card?.type !== 'skill_install' && card?.type !== 'config_change') return null;
  const install = card.type === 'skill_install';
  const adopt = card.type === 'config_change' ? card.model_adopt : undefined;
  const send = async (apply: boolean) => {
    setBusy(true);
    try {
      const action: LibraryAction = apply ? { do: 'apply', expected: card.expected, item: d.id } : { do: 'dismiss', item: d.id };
      await answerOnce(d.id, () => library(core, action));
    } catch (e) {
      setError(rawError(e));
      setBusy(false);
    }
  };
  return (
    <div role="group" className="deccard hosted sd-card" data-item={d.id}>
      <div className="dwh">
        <b>{install ? plain(card.name) : adopt ? t('library.modelAdoptTitle') : t('library.style')}</b>
      </div>
      <div className="dc-item">
        {install ? (
          <>
            <p>{plain(card.source)}</p>
            <p>{card.findings.map((k) => t(`library.${k}`)).join(' · ') || t('library.clear')}</p>
            <p>{t('library.ceiling')}</p>
            <code style={{ overflowWrap: 'anywhere' }}>SHA-256 {card.expected}</code>
          </>
        ) : adopt ? (
          <>
            <p>{plain(card.why)}</p>
            <p>
              {plain(adopt.role)} · {plain(adopt.harness)} · {plain(adopt.before_model ?? t('library.modelDefault'))} → <b>{plain(adopt.model)}</b>
            </p>
          </>
        ) : (
          <>
            <p>{plain(card.why)}</p>
            <p>
              team.style · {t(`library.${card.before}`)} → <b>{t(`library.${card.after}`)}</b>
            </p>
          </>
        )}
        <ErrorLine error={error} t={t} />
        <div className="dc-btns">
          <button type="button" className="b y" disabled={busy || !d.actionable} onClick={() => void send(true)}>
            {t(install ? 'library.install' : 'library.apply')}
          </button>
          <button type="button" className="b" disabled={busy} onClick={() => void send(false)}>
            {t('skillDiff.reject')}
          </button>
        </div>
      </div>
    </div>
  );
}
