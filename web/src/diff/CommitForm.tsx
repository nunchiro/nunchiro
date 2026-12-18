// The Diff header's Commit, run by the app (crates/nunchiro-core/src/git_write.rs `commit`): a form under the header
// that is its own confirm, as the Create PR form is. The message is the person's to type or edit; Write with AI fills it
// from the uncommitted changes (text_gen.rs, the PR form's run). Commit sends the head commit the form opened on and the
// fingerprint of the files then (`commit_draft`, or the one Write with AI read), and the core refuses when either moved,
// so a file an agent wrote meanwhile is never committed unseen. The message is outside text once written: drawn as text
// only.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { busyRetry, type CoreClient } from '../api';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import { PLAIN } from '../plainText';
import { useWriteWithAi } from './PrForm';

export type Committed = { type: 'git_committed'; commit: string; subject: string };

/** The edited message per session, kept while the window lives (closing the form or a refusal keeps it; never on disk). */
const KEPT = new Map<string, string>();

/** What the form opened on: the commit HEAD names (empty on an unborn branch) and the fingerprint of the changes. */
type Seen = { head: string; changes: string };

export function CommitForm({ core, session, writer, writerOff, onCommitted, onCancel, t }: { core: CoreClient; session: string; writer?: string; writerOff?: boolean; onCommitted: (c: Committed) => void; onCancel: () => void; t: T }) {
  const [message, setMessage] = useState(KEPT.get(session) ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [seen, setSeen] = useState<Seen | null>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  useEffect(() => box.current?.focus(), []);
  useEffect(() => {
    let live = true;
    busyRetry(() => core.request({ op: 'commit_draft', session })).then(
      (r) => live && setSeen(r as Seen),
      (e: unknown) => live && setError(e),
    );
    return () => void (live = false);
  }, [core, session]);
  // WebKit gives a clicked button no focus and the busy box loses it: after a refusal Esc would reach nothing.
  useEffect(() => {
    if (error && document.activeElement === document.body) box.current?.focus();
  }, [error]);
  const edit = (m: string) => (KEPT.set(session, m), setMessage(m));
  // The message now describes what Write with AI read: Commit checks against that.
  const { writing, row } = useWriteWithAi(core, session, true, busy, (w) => (edit(w.message ?? ''), setSeen((s) => s && { ...s, changes: w.changes })), t, writer, writerOff);
  const off = !seen || busy || writing || !message.split('\n')[0].trim();
  const go = () => {
    if (off) return;
    setBusy(true);
    setError(null);
    core.request({ op: 'git_commit', session, message, head: seen.head, changes: seen.changes }).then(
      (r) => (KEPT.delete(session), setBusy(false), onCommitted(r as Committed)),
      (e: unknown) => (setBusy(false), setError(e)),
    );
  };
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'Escape' || e.nativeEvent.isComposing || busy) return;
    e.preventDefault();
    e.stopPropagation();
    onCancel();
  };
  return (
    <div className="dprform" role="form" aria-label={t('gitActions.label.commit')} onKeyDown={onKey}>
      <label className="dfld">
        {t('gitActions.commit.message')}
        <textarea {...PLAIN} ref={box} value={message} maxLength={60000} rows={5} disabled={busy || writing} onChange={(e) => edit(e.target.value)} />
      </label>
      {row}
      <p className="dfact">{t('gitActions.commit.all')}</p>
      <div className="drow dbtns">
        <button type="button" className="btn p sm" aria-disabled={off || undefined} onClick={go}>
          {busy ? t('gitActions.commit.going') : t('gitActions.label.commit')}
        </button>
        <button type="button" className="btn sm" disabled={busy} onClick={onCancel}>
          {t('gitActions.push.cancel')}
        </button>
      </div>
      <ErrorLine t={t} error={error} className="dpush-err" />
    </div>
  );
}

/** The line after a commit, at the panel's foot. */
export const committedText = (t: T, c: Committed) => t('gitActions.commit.done', { commit: c.commit.slice(0, 7), subject: c.subject });
