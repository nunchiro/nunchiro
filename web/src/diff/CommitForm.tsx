// The Diff header's Commit, run by the app (crates/nunchiro-core/src/git_write.rs `commit`): a form under the header
// that is its own confirm, as the Create PR form is. The message is the person's to type or edit; Write with AI fills it
// from the uncommitted changes (text_gen.rs, the PR form's run). Commit sends the head commit the form opened on and the
// fingerprint of the files then (`commit_draft`, or the one Write with AI read), and the core refuses when either moved,
// so a file an agent wrote meanwhile is never committed unseen, also when only some files are chosen. The message is
// outside text once written: drawn as text only.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { busyRetry, type CoreClient } from '../api';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import { PLAIN } from '../plainText';
import { useWriteWithAi } from './PrForm';

export type Committed = { type: 'git_committed'; commit: string; subject: string };

/** The edited message per session, kept while the window lives (closing the form or a refusal keeps it; never on disk). */
const KEPT = new Map<string, string>();

type File = { path: string; old_path?: string | null; new: boolean; additions?: number | null; deletions?: number | null };
/** What the form opened on: the commit HEAD names (empty on an unborn branch), the fingerprint of the changes, and the files
 *  behind it. No `files`: a core that can commit only every change. */
type Seen = { head: string; changes: string; files?: File[] };

export function CommitForm({ core, session, writer, writerOff, onCommitted, onCancel, t }: { core: CoreClient; session: string; writer?: string; writerOff?: boolean; onCommitted: (c: Committed) => void; onCancel: () => void; t: T }) {
  const [message, setMessage] = useState(KEPT.get(session) ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [seen, setSeen] = useState<Seen | null>(null);
  const [out, setOut] = useState<ReadonlySet<string>>(new Set()); // the files left out
  const box = useRef<HTMLTextAreaElement>(null);
  useEffect(() => box.current?.focus(), []);
  const draft = () => busyRetry(() => core.request({ op: 'commit_draft', session })) as Promise<Seen>;
  useEffect(() => {
    let live = true;
    draft().then(
      (r) => live && setSeen(r),
      (e: unknown) => live && setError(e),
    );
    return () => void (live = false);
  }, [core, session]);
  // WebKit gives a clicked button no focus and the busy box loses it: after a refusal Esc would reach nothing.
  useEffect(() => {
    if (error && document.activeElement === document.body) box.current?.focus();
  }, [error]);
  const edit = (m: string) => (KEPT.set(session, m), setMessage(m));
  // The message now describes what Write with AI read: Commit checks against that, with the list of the same moment. A file
  // that is new in the list, or a rename now, goes in by itself only while every file does.
  const reread = async (changes: string) => {
    if (!seen || changes === seen.changes) return;
    const now = await draft();
    if (now.changes !== changes) return;
    setOut((o) => (o.size ? new Set([...o, ...(now.files ?? []).filter((f) => !seen.files?.some((s) => s.path === f.path && s.old_path === f.old_path)).map((f) => f.path)]) : o));
    setSeen({ ...now, head: seen.head });
  };
  const files = seen?.files ?? [];
  const picked = files.filter((f) => !out.has(f.path)).map((f) => f.path);
  const left = files.length - picked.length;
  const none = files.length > 0 && !picked.length;
  const { writing, row } = useWriteWithAi(core, session, left ? picked : [], busy || none, (w) => (edit(w.message ?? ''), void reread(w.changes ?? '').catch(setError)), t, writer, writerOff);
  const off = !seen || none || busy || writing || !message.split('\n')[0].trim();
  const go = () => {
    if (off) return;
    setBusy(true);
    setError(null);
    // An older core (put in place while the form is open) finds no `changes` beside `some` and refuses.
    core.request({ op: 'git_commit', session, message, head: seen.head, ...(left ? { some: { files: picked, changes: seen.changes } } : { changes: seen.changes }) }).then(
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
        <textarea {...PLAIN} ref={box} value={message} maxLength={60000} rows={3} disabled={busy || writing} onChange={(e) => edit(e.target.value)} />
      </label>
      {row}
      {files.length ? (
        <>
          <div className="cfiles-h">
            <b>{t('gitActions.commit.count', { n: picked.length, m: files.length })}</b>
            <button type="button" className="btn sm" disabled={busy} onClick={() => setOut(new Set(left ? [] : files.map((f) => f.path)))}>
              {t(left ? 'gitActions.commit.pickAll' : 'gitActions.commit.pickNone')}
            </button>
          </div>
          <div className="cfiles">
            {files.map((f) => {
              const at = f.path.lastIndexOf('/', f.path.length - 2) + 1;
              return (
                <label key={f.path} title={f.old_path ? `${f.old_path} → ${f.path}` : f.path}>
                  <input type="checkbox" disabled={busy} checked={!out.has(f.path)} onChange={() => setOut((o) => new Set(o.has(f.path) ? [...o].filter((p) => p !== f.path) : [...o, f.path]))} />
                  <span className="nm">
                    {f.path.slice(at)} <i>{f.path.slice(0, Math.max(0, at - 1))}</i>
                  </span>
                  <small>{f.new ? t('gitActions.commit.newFile') : f.additions != null && `+${f.additions} −${f.deletions ?? 0}`}</small>
                </label>
              );
            })}
          </div>
          {left > 0 && picked.length > 0 && <p className="dfact">{t(left === 1 ? 'gitActions.commit.stay.one' : 'gitActions.commit.stay.other', { n: left })}</p>}
        </>
      ) : (
        <p className="dfact">{t('gitActions.commit.all')}</p>
      )}
      <div className="drow dbtns">
        <button type="button" className="btn p sm" aria-disabled={off || undefined} onClick={go}>
          {busy ? t('gitActions.commit.going') : !picked.length ? t('gitActions.label.commit') : !left ? t('gitActions.commit.allFiles') : t(picked.length === 1 ? 'gitActions.commit.some.one' : 'gitActions.commit.some.other', { n: picked.length })}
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
