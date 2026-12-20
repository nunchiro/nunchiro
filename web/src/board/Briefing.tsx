// The card detail's Details tab as a briefing: who, where and since when in one line; then the outcome and its proof; then
// what was done; then what is still open. Names and full paths wait in a fold at the end.
import type { ReactNode } from 'react';
import type { CoreClient } from '../api';
import { openFileAt } from '../files/open';
import { Icon } from '../icons/Icon';
import { openExternal, webUrl } from '../sandbox/link';
import { sessionName } from '../Sidebar';
import { status, type Session, type Status } from '../types';
import type { T } from './Board';
import { prLinkUrl } from './CardParts';
import { Bdot, Logo } from './CardView';
import { ColIcon, type ColIconKind } from './Columns';
import { DoneFacts, ReceiptFacts } from './DoneFacts';
import { DoneText } from './DoneText';
import { columnTitle, type Card, type Column, type ItemLink } from './model';
import { base, broken, yourTurn } from './tasks';
import { ago, type usePrChip } from './WatchGrid';

/** `quiet`: the ribbon's facts read without their label, which stays for a screen reader. */
const row = (name: string, body: ReactNode, kind?: 'quiet' | 'block') => (
  <div className="wdr" data-row={kind}>
    <span className={kind === 'quiet' ? 'wdk sr' : 'wdk'}>{name}</span>
    <div className="wdv">{body}</div>
  </div>
);

const ACTOR_KEY = {
  owner: 'board.item.actor.owner',
  external: 'board.item.actor.external',
  writer: 'board.item.actor.writer',
  coordinator: 'board.item.actor.coordinator',
  none: 'board.item.actor.none',
} as const;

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

function Ribbon({ t, card, session, agent, place, kind, since }: { t: T; card: Card; session?: Session; agent?: Session; place: string; kind: ColIconKind; since: number }) {
  const state = agent && status(agent);
  const word = state && SAID[kind] !== state ? t(`mw.status.${state}`) : '';
  const project = card.project ?? agent?.project;
  const cwd = agent?.cwd;
  const names = [...new Set([project, cwd].flatMap((p) => (p ? [base(p)] : [])))];
  return (
    <div className="wd-ribbon">
      {agent && <Logo s={agent} />}
      {row(
        t('board.watch.row.status'),
        <span className="wd-badge">
          {broken(card, session) ? <Bdot s="bad" /> : yourTurn(card, session) ? <Bdot s="you" /> : <ColIcon kind={kind} />}
          <span>{[place, word.toLowerCase() === place.toLowerCase() ? '' : word].filter(Boolean).join(' · ')}</span>
        </span>,
        'quiet',
      )}
      {agent?.machine && <span data-fact="machine">{agent.machine}</span>}
      {names.length > 0 && (
        <span data-fact="place" title={[...new Set([project, cwd].filter(Boolean))].join('\n')}>
          {names.join(' / ')}
        </span>
      )}
      {row(t('board.watch.row.duration'), t('board.watch.inBucket', { time: ago(t, since), bucket: place }), 'quiet')}
    </div>
  );
}

function Outcome({ t, core, card, sid, pr }: { t: T; core: CoreClient; card: Card; sid: string | null; pr: ReturnType<typeof usePrChip> }) {
  const links = card.source === 'item' ? (card.links ?? []) : [];
  return (
    <div className="wd-proof">
      {card.receipt && <ReceiptFacts t={t} receipt={card.receipt} by={card.receipt_by} />}
      {pr && <DoneFacts t={t} core={core} chip={pr.chip} number={pr.number} updatedAt={card.updated_at} />}
      {!card.receipt && !pr && !links.some((l) => l.kind === 'pr') && <span className="wd-none">{t('board.watch.noOutcome')}</span>}
      {links.length > 0 && (
        <span className="wd-links" role="group" aria-label={t('board.item.row.links')}>
          {links.map((l, i) => renderItemLink(t, l, sid, i))}
        </span>
      )}
    </div>
  );
}

/** A Work Item's own rows: who acts next, who holds it, what is open, and where it was pinned. */
function ItemRows({ t, card, columns }: { t: T; card: Card; columns: Column[] }) {
  const { custody, pin } = card;
  const actorKey = card.next_actor && card.next_actor in ACTOR_KEY ? ACTOR_KEY[card.next_actor as keyof typeof ACTOR_KEY] : null;
  const pinCol = pin ? columns.find((c) => c.id === pin.column) : undefined;
  const pinOver = pin && (pin.over in ITEM_STATUS_KEY ? t(ITEM_STATUS_KEY[pin.over as keyof typeof ITEM_STATUS_KEY]) : pin.over);
  return (
    <>
      {actorKey && row(t('board.item.row.nextActor'), <span data-next-actor={card.next_actor!}>{t(actorKey)}</span>)}
      {custody &&
        row(
          t('board.item.row.custody'),
          <span data-custody={custody.holder}>
            {t(custody.holder === 'owner' ? 'board.item.custody.owner' : 'board.item.custody.agent')}
            {custody.by ? ` · ${custody.by}` : ''}
          </span>,
        )}
      {!!card.open_work?.length &&
        row(
          t('board.item.row.openWork'),
          <ul className="wd-open-work">
            {card.open_work.map((line, i) => (
              <li key={i}>{line}</li>
            ))}
          </ul>,
        )}
      {pin && row(t('board.item.row.pinned'), t('board.item.pinnedOver', { column: pinCol ? columnTitle(t, pinCol) : pin.column, status: pinOver ?? '' }))}
    </>
  );
}

function Runtime({ t, card, agent, role, created, now }: { t: T; card: Card; agent?: Session; role?: string; created?: number; now: number }) {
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
      {age && <p className="dim">{age === t('board.watch.ago.now') ? t('board.watch.createdNow') : t('board.watch.created', { time: age })}</p>}
    </details>
  );
}

export function Briefing({
  t,
  core,
  card,
  session,
  agent,
  role,
  column,
  columns,
  sid,
  place,
  kind,
  done,
  since,
  created,
  now,
  pr,
}: {
  t: T;
  core: CoreClient;
  card: Card;
  session?: Session;
  agent?: Session;
  role?: string;
  column?: Column;
  columns: Column[];
  sid: string | null;
  place: string;
  /** The mark of `place`, as its column header draws it. */
  kind: ColIconKind;
  /** What was done, in the writer's own light markdown. */
  done: string;
  since: number;
  created?: number;
  now: number;
  pr: ReturnType<typeof usePrChip>;
}) {
  const hint = column && (card.source === 'manual' ? t('board.shortcuts.hint') : card.source === 'integration' ? null : t('board.shortcuts.hintMove'));
  return (
    <>
      <Ribbon t={t} card={card} session={session} agent={agent} place={place} kind={kind} since={since} />
      {card.why && <p className="wd-why">{card.why}</p>}
      {row(t('board.watch.row.outcome'), <Outcome t={t} core={core} card={card} sid={sid} pr={pr} />, 'block')}
      {row(t('board.watch.row.done'), done ? <DoneText text={done} /> : <span className="dim">{t('board.watch.noSummary')}</span>, 'block')}
      {card.source === 'item' && <ItemRows t={t} card={card} columns={columns} />}
      <Runtime t={t} card={card} agent={agent} role={role} created={created} now={now} />
      {hint && <p className="wd-hints">{hint}</p>}
    </>
  );
}
