// The card detail: the status line (state, agent, Mac, time), which stands under the tabs on each of them, and Details as the
// locked mockup draws it: what goes on now, the steps, the goal, the result and its proof, what comes next, the notes
// (CardStory.tsx). Names, full paths and who holds the task wait in a fold at the end.
import type { ReactNode } from 'react';
import type { WindowCtx } from '../layout/windows';
import type { CoreClient } from '../api';
import { agentName } from '../chat/conversation';
import { openFileAt } from '../files/open';
import { Icon } from '../icons/Icon';
import type { TaskView } from '../lead/tasks';
import { useWentWrong } from '../digest/digest';
import { elapsed } from './watch';
import { openExternal, webUrl } from '../sandbox/link';
import { sessionName } from '../Sidebar';
import { asks, status, type Session, type Status } from '../types';
import type { T } from './Board';
import { prLinkUrl } from './CardParts';
import { Bdot, Logo } from './CardView';
import { ColIcon, type ColIconKind } from './Columns';
import { DoneFacts, ReceiptFacts } from './DoneFacts';
import { By, Goal, Next, Notes, Now, outcomeWord, Steps, type Ask } from './CardStory';
import { DoneText } from './DoneText';
import { columnTitle, type Card, type Column, type ItemLink } from './model';
import { BriefResult, CoreBrief } from './Route';
import type { StepAt } from './steps';
import { blockerStage, TakeBackRow, TaskActions, taskActionState } from './taskHelpers';
import { broken, finished, unmark, yourTurn } from './tasks';
import { ago, type usePrChip } from './WatchGrid';
import { ACTOR_KEY, whyWords } from './why';

/** `quiet`: the ribbon's facts read without their label, which stays for a screen reader. */
const row = (name: string, body: ReactNode, kind?: 'quiet' | 'block') => (
  <div className="wdr" data-row={kind}>
    <span className={kind === 'quiet' ? 'wdk sr' : 'wdk'}>{name}</span>
    <div className="wdv">{body}</div>
  </div>
);

const ITEM_STATUS_KEY = {
  needs_you: 'board.item.status.needs_you',
  waiting: 'board.item.status.waiting',
  working: 'board.item.status.working',
  review: 'board.item.status.review',
  planned: 'board.item.status.planned',
  done: 'board.item.status.done',
  dropped: 'board.item.status.dropped',
} as const;

function renderItemLink(t: T, link: ItemLink, sid: string | null, i: number) {
  if (link.kind === 'pr') {
    const href = prLinkUrl(link.repo, link.number);
    const label = `${t('board.item.prChip', { n: link.number })} · ${link.repo} (${link.seen})`;
    return href ? (
      <a
        key={`pr-${link.repo}-${link.number}-${i}`}
        className="wd-link"
        href={href}
        title={href}
        onClick={(e) => {
          e.preventDefault();
          void openExternal(href);
        }}
      >
        {label}
      </a>
    ) : (
      <span key={`pr-${i}`} className="wd-link mono">{label}</span>
    );
  }
  if (link.kind === 'url') {
    const href = webUrl(link.url);
    return href ? (
      <a
        key={`url-${i}`}
        className="wd-link"
        href={href}
        title={href}
        onClick={(e) => {
          e.preventDefault();
          void openExternal(href);
        }}
      >
        {href}
      </a>
    ) : (
      <span key={`url-${i}`} className="wd-link mono">{link.url}</span>
    );
  }
  const usable = !!sid && !/^[a-z]+:/i.test(link.path);
  return usable ? (
    <a
      key={`file-${i}`}
      className="wd-link mono"
      href="#"
      title={link.path}
      onClick={(e) => {
        e.preventDefault();
        openFileAt(sid!, link.path.replace(/^\.?\//, ''));
      }}
    >
      {link.path}
    </a>
  ) : (
    <span key={`file-${i}`} className="wd-link mono" title={link.path}>{link.path}</span>
  );
}

/** The agent state a place already says: it is not said twice ("Done · done"). */
const SAID: Partial<Record<ColIconKind, Status>> = { needs_decision: 'waiting', working: 'working', done: 'done', idle: 'idle' };

/** The status line, on every tab. */
export function Ribbon({ t, card, session, agent, place, kind, since }: { t: T; card: Card; session?: Session; agent?: Session; place: string; kind: ColIconKind; since: number | null }) {
  const state = card.source === 'run' ? undefined : agent && status(agent); // a run's session ended: "done" would hide its failure
  const word = state && SAID[kind] !== state ? t(`mw.status.${state}`) : '';
  return (
    <div className="wd-ribbon">
      {row(
        t('board.watch.row.status'),
        <span className="wd-badge">
          {broken(card, session) ? <Bdot s="bad" /> : yourTurn(card, session) ? <Bdot s="you" /> : <ColIcon kind={kind} />}
          <span>{[place, word.toLowerCase() === place.toLowerCase() ? '' : word].filter(Boolean).join(' · ')}</span>
        </span>,
        'quiet',
      )}
      {agent && <Logo s={agent} />}
      <span data-fact="agent">{agent ? agentName(agent.kind, agent.acp_agent) : t('board.watch.noAgent')}</span>
      {agent?.machine && <span data-fact="machine">{agent.machine}</span>}
      {row(t('board.watch.row.duration'), since === null ? t('board.done.unknown') : ago(t, since), 'quiet')}
    </div>
  );
}

function Outcome({ t, core, card, sid, pr, now, merged }: { t: T; core: CoreClient; card: Card; sid: string | null; pr: ReturnType<typeof usePrChip>; now: number; merged: boolean }) {
  // The pull request that shows as a fact is not said again as a link.
  const links = card.source === 'item' ? (card.links ?? []).filter((l) => !(pr && l.kind === 'pr' && prLinkUrl(l.repo, l.number) === pr.url)) : [];
  const { result } = card;
  const word = outcomeWord(t, result?.outcome);
  return (
    <div className="wd-proof">
      {/* What the worker says stays a claim, also beside a receipt. */}
      {result && (
        <div className="wd-claim">
          <span>
            <b>{t('board.story.claimed')}</b>
            {word && ` · ${word}`}
          </span>
          {result.note && <p>{result.note}</p>}
          <By t={t} now={now} by={result.name} at={result.at} />
        </div>
      )}
      {card.source === 'item' && result === undefined && <BriefResult t={t} core={core} card={card} />}
      {card.receipt && <ReceiptFacts t={t} receipt={card.receipt} by={card.receipt_by} />}
      {pr && <DoneFacts key={pr.url} t={t} core={core} chip={pr.chip} number={pr.number} updatedAt={card.updated_at} />}
      {merged && (
        <span className="brc-proof" data-merge-seen>
          <Icon name="check" size={12} />
          {t('board.story.merge')}
        </span>
      )}
      {!result && !card.receipt && !merged && !pr && !links.some((l) => l.kind === 'pr') && <span className="wd-none">{t('board.watch.noOutcome')}</span>}
      {links.length > 0 && (
        <span className="wd-links" role="group" aria-label={t('board.item.row.links')}>
          {links.map((l, i) => renderItemLink(t, l, sid, i))}
        </span>
      )}
    </div>
  );
}

/** Who acts next and what is open. The core names an open worker by its session id: its name stands there when one is known. */
function NextRows({ t, card, task, sessions, why }: { t: T; card: Card; task?: TaskView; sessions: ReadonlyMap<string, Session>; why?: string | null }) {
  const named = (line: string) =>
    line.replace(/^worker (\S+)/, (all, id: string) => {
      const s = sessions.get(id);
      const name = s ? sessionName(s) : (card.workers?.find((w) => w.current === id)?.label ?? task?.seats?.find((x) => x.session === id)?.name);
      return name ? `worker ${name}` : all;
    });
  const actor = card.waits_for ?? card.next_actor;
  return (
    <>
      {actor && actor !== 'none' && actor in ACTOR_KEY && row(t('board.item.row.nextActor'), <span data-next-actor={card.next_actor ?? actor}>{t(ACTOR_KEY[actor as keyof typeof ACTOR_KEY])}{why && <span className="dim"> · {whyWords(t, why)}</span>}</span>)}
      {!!card.open_work?.length &&
        row(
          t('board.item.row.openWork'),
          <ul className="wd-open-work">
            {card.open_work.map((line, i) => (
              <li key={i}>{named(line)}</li>
            ))}
          </ul>,
        )}
    </>
  );
}

/** Who holds a Work Item, and where it was pinned. */
function ItemRows({ t, card, columns }: { t: T; card: Card; columns: Column[] }) {
  const { custody, pin } = card;
  const pinCol = pin ? columns.find((c) => c.id === pin.column) : undefined;
  const pinOver = pin && (pin.over in ITEM_STATUS_KEY ? t(ITEM_STATUS_KEY[pin.over as keyof typeof ITEM_STATUS_KEY]) : pin.over);
  return (
    <>
      {custody &&
        row(
          t('board.item.row.custody'),
          <span data-custody={custody.holder}>
            {t(custody.holder === 'owner' ? 'board.item.custody.owner' : 'board.item.custody.agent')}
            {custody.by ? ` · ${custody.by}` : ''}
          </span>,
        )}
      {pin && row(t('board.item.row.pinned'), t('board.item.pinnedOver', { column: pinCol ? columnTitle(t, pinCol) : pin.column, status: pinOver ?? '' }))}
    </>
  );
}

export function Runtime({ t, card, agent, role, created, now, children }: { t: T; card: Card; agent?: Session; role?: string; created?: number; now: number; children?: ReactNode }) {
  const cwd = agent?.cwd;
  const same = !!cwd && cwd === card.project;
  const age = created ? ago(t, now - created) : '';
  return (
    <details className="wd-runtime">
      <summary>
        <Icon name="chevron-right" size={10} />
        {t('board.detail.runtime')}
      </summary>
      {row(
        t('board.watch.row.agent'),
        agent ? (
          <span className="wd-agent">
            <Logo s={agent} />
            {sessionName(agent)} · {agent.kind}
            {role ? ` · ${role}` : ''}
          </span>
        ) : (
          <span className="dim">{t('board.watch.noAgent')}</span>
        ),
      )}
      {/* The project's own folder is both: one row says the path once. */}
      <div className="wdr">
        <span>
          <span className="wdk">{t('board.watch.row.worktree')}</span>
          {same && <span className="wdk"> · </span>}
          {same && <span className="wdk">{t('board.watch.row.project')}</span>}
        </span>
        <div className="wdv">
          {cwd ? <span className="mono">{cwd}</span> : <span className="dim">{t('board.watch.noWorktree')}</span>}
          {agent && cwd !== agent.project && <span className="dim">{t('board.watch.isWorktree')}</span>}
        </div>
      </div>
      {card.project && !same && row(t('board.watch.row.project'), <span className="mono">{card.project}</span>)}
      {agent && row(t('board.story.session'), <span className="mono">{agent.id}</span>)}
      {children}
      {age && <p className="dim">{age === t('board.watch.ago.now') ? t('board.watch.createdNow') : t('board.watch.created', { time: age })}</p>}
    </details>
  );
}

function TaskProgress({ task, tasks, now, t }: { task: TaskView; tasks: TaskView[]; now: number; t: T }) {
  const wrong = useWentWrong(task.place, task.id);
  if (task.closed) return null;
  const seen = Math.max(0, ...(task.live ?? []).map((id) => task.seen?.[id] ?? 0));
  const { unit, n } = elapsed(now - seen);
  const stalled = task.advance?.stalled ?? [];
  const waitsSeat = !task.blockers?.length && !task.seats?.length && task.state === 'idle';
  const ready = waitsSeat && task.after?.length
    ? Math.max(0, ...tasks.filter((x) => x.place === task.place && task.after!.includes(x.id)).map((x) => x.closed?.at ?? 0)) : 0;
  return (
    <div className="wd-task-progress">
      {wrong ? <span className="lead-stall dg-task-wrong" data-went-wrong>{t('digest.taskWrong')}</span> :
        stalled.length > 0 && <span className="lead-stall" data-stalled title={stalled.map((s) => t('lead.task.stalledWhy', { name: s.name, why: s.why })).join('\n')}>{t('lead.task.stalled')}</span>}
      {task.advance?.review && <span className="lead-auto" data-auto-review={task.advance.review}>{t(task.advance.review === 'waits' ? 'lead.task.reviewWaits' : 'lead.task.reviewStarted')}</span>}
      {seen > 0 && <span className="dim" data-seen>{unit === 'now' ? t('lead.seen.now') : unit === 'm' ? t('lead.seen.min', { n }) : ago(t, now - seen)}</span>}
      {waitsSeat && <span>{t('tboard.waitsSeat')}</span>}
      {ready > 0 && <span>{t('tboard.readySince', { when: ago(t, now - ready) })}</span>}
      {!!task.waiters && <span>{t(task.waiters === 1 ? 'tboard.waiters.one' : 'tboard.waiters.other', { n: task.waiters })}</span>}
      {task.early && <span>{t('tboard.early', { title: task.blockers?.find((b) => !b.dropped)?.title ?? '' })}</span>}
      {task.blockers?.filter((b) => !b.dropped).map((b) => <span key={b.id}>{b.title} · {blockerStage(t, b.id, b.stage, tasks)}</span>)}
    </div>
  );
}

export function Briefing({ t, core, card, agent, role, columns, sessions, sid, said, saidBy, goal, created, now, pr, task, ledger, steps, ask, answer, open, jump, wt, onRefresh, picture, order, parts, decided }: {
  t: T;
  core: CoreClient;
  card: Card;
  agent?: Session;
  role?: string;
  columns: Column[];
  sessions: ReadonlyMap<string, Session>;
  sid: string | null;
  /** What was done, in the writer's own light markdown, and whose words they are. */
  said: string;
  saidBy: string;
  /** First real user request from the session transcript, used as Goal on non-Lead cards. */
  goal?: string | null;
  created?: number;
  now: number;
  pr: ReturnType<typeof usePrChip>;
  ledger: TaskView[];
  task?: TaskView;
  steps: StepAt[];
  ask?: Ask;
  answer?: () => void;
  open: (id: string) => void;
  jump: (id: string) => void;
  wt?: WindowCtx['wt'];
  onRefresh?: () => Promise<void>;
  picture?: ReactNode;
  order?: ReactNode;
  parts?: ReactNode;
  decided?: ReactNode;
}) {
  const item = card.source === 'item';
  const note = item && unmark(card.note ?? '') ? card.note : '';
  const asking = [card.session_id, ...(card.attachments ?? []).map((a) => a.session_id)].some((id) => !!id && asks(sessions.get(id)?.pending ?? []).length > 0);
  const actionState = !finished(card) ? taskActionState(task, sessions, asking) : null;
  // The core's reason, except where the state says it all ("Working"); Now shows it when it has no words.
  const why = card.item_status !== 'working' && !finished(card) && (card.lines?.now || card.newest_fact || said || ask) ? card.why : null;
  const next = !!card.lines?.next || !!card.open_work?.length || (card.waits_for ?? card.next_actor ?? 'none') !== 'none';
  return (
    <>
      {picture}
      <Now
        t={t}
        now={now}
        card={card}
        task={task}
        asking={asking}
        line={card.lines?.now}
        ask={ask}
        said={said}
        saidBy={saidBy}
        answer={answer}
        extra={actionState && task ? <TaskActions t={t} core={core} task={task} state={actionState} onRefresh={onRefresh} /> : undefined}
      />
      {task && <Steps t={t} at={steps} over={finished(card)} />}
      {order}
      {(item || (!card.task && !!goal)) && <Goal t={t} now={now} goal={card.lines?.goal} fallbackGoal={!item && !card.task ? (goal ?? undefined) : undefined} accept={card.accept} task={task} stale={!!task?.stale || !!card.review_stale} />}
      {parts}
      {decided}
      {note && row(t('board.watch.row.done'), <DoneText text={note} />, 'block')}
      {row(t('board.watch.row.outcome'), <Outcome t={t} core={core} card={card} sid={sid} pr={pr} now={now} merged={task?.closed?.how === 'merged'} />, 'block')}
      {item && next && (
        <Next t={t} now={now} next={card.lines?.next}>
          <NextRows t={t} card={card} task={task} sessions={sessions} why={why} />
        </Next>
      )}
      {!decided && !!card.notes?.length && <Notes t={t} now={now} notes={card.notes} />}
      <Runtime t={t} card={card} agent={agent} role={role} created={created} now={now}>
        {item && <ItemRows t={t} card={card} columns={columns} />}
        {task && <TaskProgress task={task} tasks={ledger} now={now} t={t} />}
        {task && wt && <TakeBackRow t={t} task={task} wt={wt} onRefresh={onRefresh} />}
        {item && <CoreBrief t={t} core={core} card={card} sessions={sessions} open={open} jump={jump} />}
      </Runtime>
    </>
  );
}
