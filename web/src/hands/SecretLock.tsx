// The lock button of the message box and the line that holds a pasted password back, while a sign-in waits in this chat.
import type { CoreClient } from '../api';
import { StrokeIcon } from '../settings/shell/NavIcon';
import type { T } from '../i18n';
import type { Decision } from '../types';
import { secretChip, useSecretSheet } from './secret';

type Props = { d: Decision; core: CoreClient; onText: (text: string) => void; onError: (e: unknown) => void; t: T };

export function SecretLock({ d, core, onText, onError, t }: Props) {
  const sheet = useSecretSheet(core, d, (item) => onText(secretChip(t, item, d)), onError);
  return (
    <button type="button" className="cib" data-act="secret" aria-label={t('hands.secret.lock')} title={t('hands.secret.lock')} aria-busy={sheet.open || undefined} disabled={sheet.open} onClick={sheet.start}>
      <StrokeIcon name="lock" size={16} />
    </button>
  );
}

/** `next`: the owner said that this text is no secret, so the same text may go in once. The text itself is never shown. */
export function PasteGuard({ next, onAllow, onClose, t }: { next: boolean; onAllow: () => void; onClose: () => void; t: T }) {
  return (
    <div className="mcp-offer" role="status" data-paste-guard={next ? 'next' : 'held'}>
      <div className="mo-t">
        <b>{t(next ? 'hands.paste.next' : 'hands.paste.held')}</b>
        {!next && (
          <button type="button" className="btn" onClick={onAllow}>
            {t('hands.paste.allow')}
          </button>
        )}
        <button type="button" className="mo-x" aria-label={t('mw.dismiss')} onClick={onClose}>
          ×
        </button>
      </div>
      {!next && <small>{t('hands.paste.why')}</small>}
    </div>
  );
}
