// V2-1b: after a core restart or update, a session whose holder speaks another protocol keeps its agent running but
// is not attached. A plain status line says what to do: an older holder restarts the session (resuming the
// conversation where there is one); a newer holder needs this Nunchiro updated.
import { useState } from 'react';
import type { CoreClient } from '../api';
import { restartRunning } from '../PermissionNeeded';
import type { Session } from '../types';
import { ErrorLine } from '../errors';
import { useHtmlLangT } from '../i18n/lib/useHtmlLangT';

export function HolderLine({ core, session, onReplaced }: { core: CoreClient; session: Session; onReplaced: (old: string, next: Session) => void }) {
  const t = useHtmlLangT();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const failed = <ErrorLine t={t} error={error} className="" anyway={() => void restart(true)} />;
  // The old run has stopped and the new one did not start: the line goes, the reason stays, with Start anyway when it is held.
  if (session.state !== 'running' || !session.holder_status) return error ? <div className="perm-needed">{failed}</div> : null;
  if (session.holder_status === 'update_nunchiro')
    return (
      <p className="perm-needed" role="status">
        <b>{t('rest.shell.holder.update')}</b> · {t('rest.shell.holder.newer')}
      </p>
    );
  async function restart(anyway = false) {
    setBusy(true);
    setError(null);
    try {
      const next = await restartRunning(core, session, anyway);
      if (next) onReplaced(session.id, next);
    } catch (e) {
      setError(e);
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="perm-needed" role="status">
      {t('rest.shell.holder.needsRestart')}{' '}
      {/* A side chat has no start in its place, so nothing closes it here. A shell starts plain. */}
      {!session.side_chat && (
        <button className="btn" disabled={busy} onClick={() => void restart()}>
          {t('shell.chrome.restartSession')}
        </button>
      )}
      {failed}
    </div>
  );
}
