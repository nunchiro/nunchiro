// The PR & Merge Queue: every session's and project's pull requests in one list, best to merge first. A workspace view,
// not a Settings page: it reads what the window already can (each chat's last PR, the branch of each session folder, the
// core's open-PR list and live states) and changes nothing on GitHub. Titles are outside text and render as text only.
import { useCallback, useEffect, useRef, useState } from 'react';
import { CoreClient, type PrItem } from '../api';
import { ResizeFrame } from '../chrome/ResizeHandles';
import type { Key, T } from '../i18n';
import { ErrorLine, rawError } from '../errors';
import { openExternal, webUrl } from '../sandbox/link';
import { PLAIN } from '../plainText';
import { sessionName } from '../sessionNames';
import { openSetting } from '../settings/agents/open';
import { useCoreFeature } from '../settings/useFeatureSetting';
import { openSession } from '../tree';
import type { Session } from '../types';
import { Off } from './Off';
import { matches, PR_QUEUE_EVENT, QUEUE_STATES, queueRows, type Owner, type QueueState, type Seen } from './queue';
import './pr-queue.css';

type Core = Pick<CoreClient, 'prStatus' | 'prChipOf' | 'prList' | 'prBranch'>;
/** What the window already reads for the PR chips: no network. */
const EVERY_MS = 30_000;

const owner = (s: Session): Owner => ({ id: s.id, name: sessionName(s), project: s.project.split('/').filter(Boolean).pop() ?? s.project, running: s.state === 'running' });

interface Read {
  seen: Seen[];
  live: Map<string, string>;
  on: boolean;
  hint: string;
}

/** The chats' PRs and, with live status on, each folder's branch PR and the core's last polled states. */
async function readSeen(core: Core, sessions: Session[], listed: PrItem[]): Promise<Read> {
  const agents = sessions.filter((s) => s.kind !== 'shell');
  const [status, chips] = await Promise.all([
    core.prStatus(),
    Promise.all(
      agents.map((s) =>
        core.prChipOf(s.id).then(
          (chip) => [s, chip] as const,
          () => [s, null] as const,
        ),
      ),
    ),
  ]);
  const seen: Seen[] = chips.flatMap(([s, chip]) => (chip ? [{ url: chip.url, state: chip.state, owner: owner(s) }] : []));
  const live = new Map<string, string>();
  if (status.on) {
    const without = chips.filter(([, chip]) => !chip).map(([s]) => s);
    const branches = await Promise.all(
      [...new Set(without.map((s) => s.cwd))].map((cwd) =>
        core.prBranch(cwd).then(
          (pr) => [cwd, pr] as const,
          () => [cwd, null] as const,
        ),
      ),
    );
    for (const [cwd, pr] of branches) {
      if (pr) seen.push(...without.filter((s) => s.cwd === cwd).map((s) => ({ url: pr.url, state: pr.state, owner: owner(s), failed: pr.failed.map((c) => c.name) })));
    }
    const unlisted = [...new Set(seen.map((s) => s.url))].filter((url) => !listed.some((p) => p.url === url));
    await Promise.all(
      unlisted.map((url) =>
        core.prStatus(url).then(
          (r) => r.live && live.set(url, r.live.state),
          () => {},
        ),
      ),
    );
  }
  return { seen, live, on: status.on, hint: (status.on && status.hint) || '' };
}

function Config({ core, t, on, onSettings }: { core: CoreClient; t: T; on: boolean | undefined; onSettings: () => void }) {
  const [guard, , , , guardRead] = useCoreFeature<boolean>('git.auto_enqueue_guard', true, core);
  const [days, , , , daysRead] = useCoreFeature<number>('git.stale_worktree_retention', 7, core);
  const word = (v: boolean) => t(v ? 'prQueue.on' : 'prQueue.off');
  return (
    <div className="prq-config">
      <dl>
        <div data-config="live">
          <dt>{t('field.livePrStatus')}</dt>
          <dd>{on === undefined ? '…' : word(on)}</dd>
        </div>
        <div data-config="guard">
          <dt>{t('git.s5.guard')}</dt>
          <dd>{guardRead ? word(guard) : '…'}</dd>
        </div>
        <div data-config="stale">
          <dt>{t('git.s5.stale')}</dt>
          <dd>{daysRead ? t('git.s5.days', { n: days }) : '…'}</dd>
        </div>
      </dl>
      <button type="button" className="btn" onClick={onSettings}>
        {t('prQueue.settings')}
      </button>
      <p>{t('prQueue.stored')}</p>
    </div>
  );
}

export function PrQueueView({ core, sessions, t, onClose }: { core: CoreClient; sessions: Session[]; t: T; onClose: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [listed, setListed] = useState<PrItem[]>([]);
  const [read, setRead] = useState<Read | null>(null);
  const [error, setError] = useState('');
  const [listHint, setListHint] = useState('');
  const [query, setQuery] = useState('');
  const [only, setOnly] = useState<QueueState | ''>('');
  const [n, setN] = useState(0);
  // The sessions of the moment a read starts: a snapshot lands often, and must not start one of its own.
  const now = useRef(sessions);
  now.current = sessions;
  const ids = sessions.map((s) => s.id).join();
  const list = useRef<PrItem[]>([]);
  const local = useCallback(
    (alive: () => boolean) =>
      readSeen(core, now.current, list.current).then(
        (r) => alive() && setRead(r),
        (e: Error) => alive() && setError(rawError(e)),
      ),
    [core],
  );
  // On open, on Refresh and after Turn on: the open-PR list first (it runs gh once per repository), then what sessions saw.
  useEffect(() => {
    let alive = true;
    setError('');
    void (async () => {
      const status = await core.prStatus().catch(() => null);
      const reply = status?.on ? await core.prList().catch((e: Error) => (alive && setError(rawError(e)), null)) : null;
      if (!alive) return;
      list.current = reply?.prs ?? [];
      setListed(list.current);
      setListHint(reply?.hint ?? '');
      await local(() => alive);
    })();
    return () => void (alive = false);
  }, [core, local, n]);
  useEffect(() => {
    let alive = true;
    const timer = setInterval(() => void local(() => alive), EVERY_MS);
    return () => ((alive = false), clearInterval(timer));
  }, [local]);
  useEffect(() => {
    let alive = true;
    if (read) void local(() => alive);
    return () => void (alive = false);
  }, [ids]); // eslint-disable-line react-hooks/exhaustive-deps
  // A modal dialog: the workspace behind is out of reach, Esc closes it, and focus goes back where it was.
  const back = useRef(document.activeElement as HTMLElement | null);
  const gone = useRef(false);
  const search = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
    search.current?.focus(); // showModal took the first control, Refresh
    const prev = back.current;
    return () => void (!gone.current && prev?.focus?.());
  }, []);
  const leave = (then: () => void) => {
    gone.current = true;
    onClose();
    then();
  };

  const rows = queueRows(listed, read?.seen ?? [], read?.live ?? new Map());
  const shown = rows.filter((r) => (!only || r.state === only) && matches(r, query));
  const word = (s: QueueState) => t(`chat.pr.${s}` as Key);
  return (
    <ResizeFrame name="merge-queue" min={{ w: 460, h: 400 }} dialog={{ ref: dialog, className: 'prq', 'aria-labelledby': 'prq-title', onClose, onMouseDown: (e) => e.target === e.currentTarget && onClose() }}>
      <div className="prq-box">
        <header>
          <h2 id="prq-title">{t('prQueue.title')}</h2>
          <button type="button" className="btn" onClick={() => setN(n + 1)}>
            {t('prQueue.refresh')}
          </button>
          <button type="button" className="btn q" aria-label={t('prQueue.close')} onClick={onClose}>
            ✕
          </button>
        </header>
        <Config core={core} t={t} on={read?.on} onSettings={() => leave(() => openSetting('git', 'livePrStatus'))} />
        {read && !read.on && (
          <div className="prq-note" role="status">
            <p>{t('prQueue.liveOff')}</p>
            <Off core={core} onOn={() => setN((x) => x + 1)} t={t} />
          </div>
        )}
        {(listHint || read?.hint) && (
          <p className="prq-note" role="alert">
            {listHint || read?.hint}
          </p>
        )}
        <ErrorLine t={t} error={error} retry={() => setN(n + 1)} />
        <div className="prq-filter">
          <input {...PLAIN} ref={search} type="search" className="sinp" aria-label={t('prQueue.search')} placeholder={t('prQueue.search')} value={query} onChange={(e) => setQuery(e.target.value)} />
          <select className="sinp" aria-label={t('prQueue.state')} value={only} onChange={(e) => setOnly(e.target.value as QueueState | '')}>
            <option value="">{t('prQueue.allStates')}</option>
            {QUEUE_STATES.map((s) => (
              <option key={s} value={s}>
                {word(s)}
              </option>
            ))}
          </select>
        </div>
        <div className="prq-body">
          {!read && !error && <p className="prq-empty">{t('pr.loading')}</p>}
          {read && !error && !rows.length && <p className="prq-empty">{t('prQueue.empty')}</p>}
          {rows.length > 0 && !shown.length && <p className="prq-empty">{t('prQueue.noMatch')}</p>}
          {shown.length > 0 && (
            <ul aria-label={t('prQueue.title')}>
              {shown.map((r) => {
                const at = `${r.repo}#${r.number}`;
                const first = r.owners[0];
                return (
                  <li key={r.url} data-state={r.state}>
                    <span className="prq-state">{word(r.state)}</span>
                    <span className="prq-main">
                      <b>{r.title ?? at}</b>
                      <span>
                        {[r.title && at, r.tier !== undefined && r.tier !== 4 && t(`pr.tier.${r.tier}` as Key), r.failed.join(', '), r.owners.map((o) => (o.name === o.project ? o.name : `${o.name} (${o.project})`)).join(', ')]
                          .filter(Boolean)
                          .join(' · ')}
                      </span>
                    </span>
                    <span className="prq-acts">
                      {first && (
                        <button type="button" className="btn" aria-label={t('prQueue.goOf', { name: first.name, pr: at })} onClick={() => leave(() => openSession(first.id))}>
                          {t('prQueue.go')}
                        </button>
                      )}
                      <button type="button" className="btn" aria-label={t('prQueue.openOf', { pr: at })} onClick={() => {
                        const url = webUrl(r.url);
                        if (url) void openExternal(url);
                      }}>
                        {t('pr.github')}
                      </button>
                    </span>
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      </div>
    </ResizeFrame>
  );
}

/** Drawn once by the window: `openPrQueue()` shows the view, with the window's live sessions and language. */
export function PrQueueHost({ sessions, t }: { sessions: Session[]; t: T }) {
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  useEffect(() => {
    const show = () => setOpen(true);
    window.addEventListener(PR_QUEUE_EVENT, show);
    return () => window.removeEventListener(PR_QUEUE_EVENT, show);
  }, []);
  const core = CoreClient.main;
  return open && core ? <PrQueueView core={core} sessions={sessions} t={t} onClose={close} /> : null;
}
