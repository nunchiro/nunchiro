// The PR dialog's Issues tab: the open issues of the repositories the PRs tab shows, one issue's text and comments, and
// Start a session, which makes (or reuses) a worktree named after the issue in its local project, waits for its setup
// scripts, starts the default agent there and leaves the issue as a brief in that session's composer, unsent: the issue
// is outside text and the user reads it before it reaches a full-permission agent. Issues come from GitHub (repositories
// of the PRs tab) and GitLab (a project's GitLab origin); everything from them renders as text only, nothing is written back.
import { useEffect, useState } from 'react';
import { type CoreClient, type IssueItem, type IssueView } from '../api';
import type { T } from '../i18n';
import { openExternal } from '../sandbox/link';
import { ErrorLine, OwnWords, rawError, startOp } from '../errors';
import { setDraft } from '../composer-drafts';
import { likeNew } from '../likeNew';
import { currentFeature } from '../settings/useFeatureSetting';
import { DEFAULT_AGENT } from '../settings/onboarding/state';
import { agentOff } from '../settings/agents/newDefaults';
import { setupGate } from '../tree/setupGate';
import { Off, OFF } from './Off';
import { buildIssueBrief } from './issueBrief';

const SOURCE = { github: 'GitHub', gitlab: 'GitLab' } as const;

type Core = Pick<CoreClient, 'issueList' | 'issueView' | 'worktree' | 'request' | 'prLive'>;

export function IssueList({ core, onOpen, t }: { core: Core; onOpen: (url: string) => void; t: T }) {
  const [rows, setRows] = useState<IssueItem[] | null>(null);
  const [error, setError] = useState('');
  const [hint, setHint] = useState('');
  const [n, setN] = useState(0);
  useEffect(() => {
    let alive = true;
    setRows(null);
    core.issueList().then(
      (r) => alive && (setRows([...r.issues].sort((a, b) => b.updated_at.localeCompare(a.updated_at))), setError(''), setHint(r.hint ?? '')),
      (e: Error) => alive && setError(rawError(e)),
    );
    return () => void (alive = false);
  }, [core, n]);
  if (error.startsWith(OFF)) return <Off core={core} onOn={() => (setError(''), setN(n + 1))} t={t} />;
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
                  {SOURCE[i.source]} · {i.repo}#{i.number} · {i.author}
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
  const [failed, setFailed] = useState<unknown>('');
  const [n, setN] = useState(0);
  useEffect(() => {
    let alive = true;
    setIssue(null);
    setError('');
    core.issueView(url).then(
      (v) => alive && setIssue(v),
      (e: Error) => alive && setError(rawError(e)),
    );
    return () => void (alive = false);
  }, [core, url, n]);
  if (error.startsWith(OFF) && !issue) return <Off core={core} onOn={() => setN(n + 1)} t={t} />;
  if (error && !issue) return <ErrorLine t={t} error={error} className="" />;
  if (!issue) return <p className="dim">{t('pr.loading')}</p>;
  const start = async (anyway = false) => {
    const project = issue.project;
    if (!project || busy) return;
    // Only these two start here, as the tree's + (worktrees.tsx startNew); never another agent in their place.
    const kind = currentFeature(DEFAULT_AGENT);
    if ((kind !== 'claude' && kind !== 'codex') || agentOff(kind)) return setFailed(new OwnWords(t('issues.noAgent')));
    setBusy(true);
    setFailed('');
    try {
      // A second press (after a hold, a refusal or a reopen) starts in the issue's worktree made before.
      const name = `issue-${issue.number}`;
      const listed = (await core.worktree({ operation: 'list', project })).worktrees ?? [];
      let path = listed.find((w) => w.project === project && w.label === name && !w.missing)?.path;
      path ??= (await core.worktree({ operation: 'create', project, from: name, branch: null, base: '' })).worktrees?.at(-1)?.path;
      if (!path) throw new Error(t('issues.noWorktree'));
      if (!(await setupGate(core, path, () => setFailed(new OwnWords(t('setupScripts.agentLeft')))))) return;
      const reply = (await core.request(startOp({ op: 'start', folder: path, session: { kind, project, ...likeNew(null, [], kind, project), resume: null } }, anyway))) as { session: { id: string } };
      // Outside text never goes to the agent unseen: the brief waits in the composer and the user sends it.
      setDraft(reply.session.id, buildIssueBrief(issue));
      window.dispatchEvent(new CustomEvent('nunchiro:notify.click', { detail: { session: reply.session.id } }));
      onStarted();
    } catch (e) {
      setFailed(e);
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
            {t(issue.source === 'gitlab' ? 'issues.gitlab' : 'pr.github')}
          </button>
        </p>
        <ErrorLine t={t} error={failed} anyway={() => void start(true)} className="" />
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
