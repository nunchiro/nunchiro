// The PR dialog's Issues tab: the open issues of the repositories the PRs tab shows, one issue's text and comments, and
// Start a session, which makes a worktree named after the issue in its local project, starts the default agent there
// and sends it the issue as its brief. Everything from GitHub is outside text and renders as text only; nothing is
// written to GitHub.
import { useEffect, useState } from 'react';
import { type CoreClient, type IssueItem, type IssueView } from '../api';
import type { T } from '../i18n';
import { openExternal } from '../sandbox/link';
import { ErrorLine, rawError, startOp } from '../errors';
import { likeNew } from '../NewSession';
import { currentFeature } from '../settings/useFeatureSetting';
import { DEFAULT_AGENT } from '../settings/onboarding/state';
import { buildIssueBrief } from './issueBrief';

type Core = Pick<CoreClient, 'issueList' | 'issueView' | 'worktree' | 'request'>;

export function IssueList({ core, onOpen, t }: { core: Core; onOpen: (url: string) => void; t: T }) {
  const [rows, setRows] = useState<IssueItem[] | null>(null);
  const [error, setError] = useState('');
  const [hint, setHint] = useState('');
  useEffect(() => {
    let alive = true;
    core.issueList().then(
      (r) => alive && (setRows([...r.issues].sort((a, b) => b.updated_at.localeCompare(a.updated_at))), setError(''), setHint(r.hint ?? '')),
      (e: Error) => alive && setError(rawError(e)),
    );
    return () => void (alive = false);
  }, [core]);
  return (
    <div className="pr-list">
      {hint && <p role="alert">{hint}</p>}
      <ErrorLine t={t} error={error} className="" />
      {!rows && !error && <p className="dim">{t('pr.loading')}</p>}
      {rows?.length === 0 && <p className="dim">{t('issues.empty')}</p>}
      {rows && rows.length > 0 && (
        <ul>
          {rows.map((i) => (
            <li key={i.url}>
              <button className="pr-row" onClick={() => onOpen(i.url)}>
                <span className="pr-rtitle">{i.title}</span>
                <span className="dim">
                  {i.repo}#{i.number} · {i.author}
                  {i.comments > 0 ? ` · ${t('issues.comments', { n: i.comments })}` : ''}
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** One issue; Start a session is there only when a local project's origin is the issue's repository. */
export function IssueDetail({ core, url, onStarted, t }: { core: Core; url: string; onStarted: () => void; t: T }) {
  const [issue, setIssue] = useState<IssueView | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let alive = true;
    setIssue(null);
    setError('');
    core.issueView(url).then(
      (v) => alive && setIssue(v),
      (e: Error) => alive && setError(rawError(e)),
    );
    return () => void (alive = false);
  }, [core, url]);
  if (error && !issue) return <ErrorLine t={t} error={error} className="" />;
  if (!issue) return <p className="dim">{t('pr.loading')}</p>;
  const start = async () => {
    const project = issue.project;
    if (!project || busy) return;
    setBusy(true);
    setError('');
    try {
      const made = await core.worktree({ operation: 'create', project, from: issue.url, branch: null, base: '' });
      const path = made.worktrees?.at(-1)?.path;
      if (!path) throw new Error(t('issues.noWorktree'));
      const kind = currentFeature(DEFAULT_AGENT) === 'codex' ? 'codex' : 'claude';
      const reply = (await core.request(startOp({ op: 'start', folder: path, session: { kind, project, ...likeNew(null, [], kind, project), resume: null } }))) as { session: { id: string } };
      await core.request({ op: 'agent_prompt', id: reply.session.id, text: buildIssueBrief(issue) });
      window.dispatchEvent(new CustomEvent('nunchiro:notify.click', { detail: { session: reply.session.id } }));
      onStarted();
    } catch (e) {
      setError(rawError(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="pr-detail">
      <section aria-label={t('pr.summary')}>
        <h3>
          {issue.title} <span className="dim">#{issue.number}</span>
        </h3>
        <p className="dim">{t('issues.by', { who: issue.author, repo: issue.repo })}</p>
        {issue.body && <pre className="pr-body">{issue.body}</pre>}
        <p>
          {issue.project ? (
            <button className="btn p" disabled={busy} onClick={() => void start()}>
              {t('issues.start')}
            </button>
          ) : (
            <span className="dim">{t('issues.noProject', { repo: issue.repo })}</span>
          )}{' '}
          <button className="btn" onClick={() => void openExternal(issue.url)}>
            {t('pr.github')}
          </button>
        </p>
        <ErrorLine t={t} error={error} className="" />
      </section>
      <section aria-label={t('pr.labels')}>
        <h4>{t('pr.labels')}</h4>
        <p>{issue.labels.length ? issue.labels.map((l) => <span key={l} className="pr-label">{l}</span>) : <span className="dim">{t('pr.none')}</span>}</p>
      </section>
      <section aria-label={t('issues.commentsTitle')}>
        <h4>{t('issues.commentsTitle')}</h4>
        {issue.comments.length ? (
          <ol className="pr-timeline">
            {issue.comments.map((c, i) => (
              <li key={i}>
                <span className="dim mono">{c.at.slice(0, 16).replace('T', ' ')}</span> <b>{c.who}</b>
                {c.text && <div className="pr-text">{c.text}</div>}
              </li>
            ))}
          </ol>
        ) : (
          <p className="dim">{t('pr.none')}</p>
        )}
      </section>
    </div>
  );
}
