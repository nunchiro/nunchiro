// One card: session cards show the session's state in a word and a dot shape (never colour alone). V2.5-37 (draft B) +
// M2 BRD-3: a task card shows its #id, ref link, role + assignee chips, "waits on", the stale badge, the receipt line,
// and supports in-place title rename; History and Undo live in the right-docked 2-tab detail panel (WatchDetail).
import { useEffect, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from 'react';
import { readChip } from './prFacts';
import { Route } from './Route';
import type { CoreClient } from '../api';
import { pullUrl, type PrChipData } from '../chat/PrChip';
import { sessionName } from '../Sidebar';
import { Provider, StatusMark, type MarkState } from '../tree/RowIcon';
import { status, type Session } from '../types';
import { actionable, columnTitle, hostOf, isTaskLike, keyOf, link, type Card, type Column } from './model';
import type { T } from './Board';
import { DoneFacts } from './DoneFacts';
import { InlineTitle } from './InlineTitle';
import { attachmentChip, ChipRow, MAX_CARD_CHIPS, prChipItem, prLinkUrl, RefLink, Stale, type ChipItem } from './CardParts';
import { base, broken, cardAgent, ownerMoved, receiptMissing, shortId, staleMinutes, taskDot, unmark, yourTurn } from './tasks';
import type { Field } from './views';

/** A live state is the tree row's StatusMark, a shape and not a colour alone (WCAG 1.4.1); review, stale and wait stay a dot.
 *  A usage limit needs you, as in the tree (tree/marks.ts `sessionSlot`). */
const GLYPH: Record<string, MarkState> = { you: 'need', needs_decision: 'need', waiting: 'need', limited: 'need', bad: 'fail', failed: 'fail', working: 'work', done: 'done', idle: 'idle' };
export const hasGlyph = (s: string) => s in GLYPH;
export function Bdot({ s }: { s: string }) {
  const g = GLYPH[s];
  return (
    <i className="bdot" data-s={s} data-g={g} aria-hidden>
      {g && <StatusMark state={g} />}
    </i>
  );
}

/** The provider mark the tabs and the tree draw (a shell's is the terminal). */
export function Logo({ s }: { s: Session }) {
  return (
    <span className="blogo" data-kind={s.kind} aria-hidden>
      <Provider s={s} />
    </span>
  );
}

/** The session whose agent the card names, in every view and in its detail: the first of these that still exists, in the
 *  card's own order and never the session list's. A task card's `session_id` is the session that made it, not its agent. */
export function agentSession(card: Card, sessions: ReadonlyMap<string, Session>): Session | undefined {
  const attached = card.attachments ?? [];
  const ids =
    card.source === 'manual'
      ? [...attached.filter((a) => a.label), ...attached].map((a) => a.session_id)
      : [card.source === 'item' ? card.workers?.[0]?.current : null, card.session_id, ...attached.map((a) => a.session_id)];
  for (const id of ids) {
    const s = id ? sessions.get(id) : undefined;
    if (s) return s;
  }
  return undefined;
}

const DOT = { working: 'working', needs_decision: 'waiting', waiting: 'wait', review: 'idle', done: 'done', idle: 'idle' } as const;
/** Data tokens, not words: the meta-row dot of a card that is not a task, and the chip row's classes. */
const MARK = { bad: 'bad', you: 'you', idle: 'idle' } as const;
const ROW = { meta: 'bmt bchips bmeta', plain: 'bmt bchips' } as const;

export interface CardCtx {
  columns: Column[];
  /** Every card on the board, for "waits on" ids and titles. */
  cards: Card[];
  now: number;
  sessions: ReadonlyMap<string, Session>;
  /** Opens a session (the Done detail's "Open session"). */
  openSession: (id: string) => void;
  /** r7: the card's PR url as this card found it, for the card menu's "Open pull request". */
  setPr: (key: string, url: string | null) => void;
  /** The coordinator session: the folder a ref path opens in when no session is attached. */
  coordinator: string | null;
  /** V2.5-38: the card fields this widget's view shows, and board.toml's stale threshold in minutes. */
  fields: Record<Field, boolean>;
  threshold: number;
}

export function CardView({
  t,
  core,
  card,
  session,
  column,
  projectLane = false,
  ctx,
  done = false,
  open = false,
  renaming = false,
  dragging,
  onClick,
  onKeyDown,
  onPointerDown,
  onRenameSave,
  onRenameCancel,
}: {
  t: T;
  core: CoreClient;
  card: Card;
  session?: Session;
  column?: Column;
  /** The card sits in a project lane, which already names its project. */
  projectLane?: boolean;
  ctx: CardCtx;
  /** The card sits in a column that takes the done state. */
  done?: boolean;
  /** Selected and shown in the right-docked Details/History panel. */
  open?: boolean;
  /** In-place title rename input is active on this manual card. */
  renaming?: boolean;
  dragging: boolean;
  onClick: (e: MouseEvent) => void;
  onKeyDown: (e: KeyboardEvent) => void;
  onPointerDown: (e: PointerEvent) => void;
  onRenameSave?: (next: string, restoreFocus: boolean) => void;
  onRenameCancel?: (restoreFocus: boolean) => void;
}) {
  const [pr, setPr] = useState<PrChipData | null>(null);
  // A task card's PR comes from its first attached session (ticket 177's line), a session card's from itself.
  const prSession = card.source === 'session' ? card.session_id : isTaskLike(card) ? (card.attachments?.[0]?.session_id ?? card.session_id) : null;
  useEffect(() => {
    setPr(null);
    if (!prSession) return;
    let active = true;
    void readChip(core, prSession).then((value) => {
      if (active) setPr(value);
    }, () => {});
    return () => { active = false; };
  }, [core, prSession, card.updated_at]);
  const linkedPr = card.links?.find((l) => l.kind === 'pr');
  const linkedPrHref = linkedPr && linkedPr.kind === 'pr' ? prLinkUrl(linkedPr.repo, linkedPr.number) : null;
  const prUrl = (pr && pullUrl(pr.url)) || linkedPrHref;
  const key = keyOf(card);
  const report = ctx.setPr;
  useEffect(() => report(key, prUrl || null), [report, key, prUrl]);
  const facts = done && pr && prUrl;
  // Look 1117 v4f (B-S2-1): a note an agent wrote in markdown reads as plain words, as the Board's other texts do.
  // Look 1117 v5 (B-S2-1): the core's words for the card (its note, else its task's outcome), not its title again.
  const own = unmark(card.note || card.text || '');
  const said = own === card.title ? '' : own;
  const note = said || (card.source !== 'item' && prUrl && ctx.fields.pr ? `${t('chat.pr.prefix')} #${prUrl.split('/').pop()}` : '');
  // V1A-58: a live session's card says what its header, tree and AGENTS row say (status()); the column holds the board's
  // own placement. Only a closed session falls back to the core's state word.
  const live = card.source === 'session' && session ? status(session) : null;
  const dot = live ?? (card.stale ? 'stale' : card.state && DOT[card.state]);
  const word = live ?? (card.state ? (card.stale ? t('board.word.stale') : card.state === 'idle' ? '' : t(`board.state.${card.state}`)) : card.source === 'integration' ? card.source_name : card.source === 'item' ? t('board.item.word') : t('board.word.manual'));
  const title = card.source === 'session' && session ? sessionName(session) : card.title;
  const label = `${t('board.card.aria', { title, word: String(word) })}${card.project ? t('board.card.ariaProject', { project: base(card.project) }) : ''}${card.source === 'session' ? t('board.card.ariaOpens') : isTaskLike(card) ? t('board.card.ariaEdit') : ''}`;
  const task = card.source === 'manual';
  const item = card.source === 'item';
  const stale = staleMinutes(card, column, ctx.now, ctx.threshold);
  const f = ctx.fields;
  const waits = f.waits ? (card.waits_on ?? []) : [];
  const missing = receiptMissing(card, ctx.columns);
  // BRD-1 Tier 1: a 4px live-state dot + quiet mono meta (`#id · agent` for tasks/items, `kind` for sessions). Your turn and
  // broken draw the tree rows' shield and x-circle mark instead of the dot, so neither is colour alone (WCAG 1.4.1).
  const dotState = isTaskLike(card) ? taskDot(card, session, column) : broken(card, session) ? MARK.bad : dot === 'waiting' ? MARK.you : (dot ?? MARK.idle);
  const firstWorker = card.workers?.[0];
  const named = agentSession(card, ctx.sessions);
  // The name beside the logo is that same agent's; the card's own word only when none of its sessions is left.
  const agent = item
    ? named?.label || (firstWorker ? (firstWorker.label || shortId(firstWorker.current)) : card.is_code_item ? '' : t('board.word.manual'))
    : task
      ? named?.label || (card.attachments?.find((a) => a.label)?.label ?? t('board.word.manual'))
      : card.source === 'integration'
        ? (card.source_name ?? '')
        : '';
  // BRD-1 Tier 3: one bottom chip row that folds past 2 chips into +N. Order is fold priority: urgent state first
  // (pinned, never folded), then item chips (`waiting · <note>`, `PR #N`, `<k> workers`, `receipt`) or task chips.
  const chips: ChipItem[] = [];
  const project = (name: string): ChipItem => ({ key: 'proj', label: name, node: <span className="btag" title={card.project!}>{name}</span> });
  if (card.wait_note && (item ? card.item_status === 'waiting' : card.source === 'session')) {
    const waitText = card.lead_wait ? card.wait_note : t('board.item.waitingChip', { note: card.wait_note });
    chips.push({ key: 'wait', label: waitText, pin: true, node: <span className="bwait" data-chip="waiting" title={waitText}>{waitText}</span> });
  }
  if (item) {
    if (card.ready_now) {
      const readyText = t('board.ready.word');
      chips.push({ key: 'ready', label: readyText, pin: true, node: <span className="btag" data-chip="ready" data-ready>{readyText}</span> });
    }
    if (f.pr) {
      for (const l of card.links ?? []) {
        if (l.kind === 'pr') chips.push(prChipItem(t, l));
      }
    }
    const workerCount = card.workers?.length ?? 0;
    if (workerCount > 1) {
      const workersText = t('board.item.workers', { n: workerCount });
      chips.push({ key: 'workers', label: workersText, node: <span className="bitem-workers" data-chip="workers">{workersText}</span> });
    }
    if (f.receipt && card.receipt) {
      const rcText = t('board.item.receiptChip');
      const rcTip = `${card.receipt.sha !== '-' ? `${card.receipt.sha.slice(0, 7)} · ` : ''}${card.receipt.command} · ${card.receipt.result}`;
      chips.push({ key: 'receipt', label: rcText, node: <span className="bitem-rc" data-chip="receipt" data-pass={broken(card) ? 'false' : 'true'} title={rcTip}>{rcText}</span> });
    }
    if (f.project && card.project && !projectLane) chips.push(project(base(card.project)));
  } else if (task) {
    const atts = f.role ? (card.attachments ?? []).map((a) => attachmentChip(t, a, ctx.openSession)) : [];
    chips.push(...atts.filter((c) => c.pin));
    if (f.ref && card.ref) chips.push({ key: 'ref', label: card.ref, node: <RefLink t={t} card={card} fallback={ctx.coordinator} /> });
    if (stale !== null) chips.push({ key: 'stale', label: t('board.task.stale', { n: stale }), node: <Stale t={t} minutes={stale} /> });
    chips.push(...atts.filter((c) => !c.pin));
    for (const id of waits) {
      const text = t('board.task.waitsOn', { id: shortId(id) });
      chips.push({ key: `wo:${id}`, label: text, node: <span className="bwo" title={ctx.cards.find((c) => isTaskLike(c) && c.id === id)?.title}>{text}</span> });
    }
    if (f.project && card.project) chips.push(project(base(card.project)));
  } else if (card.source === 'session') {
    const stateText = `${word}${card.session_id && !session ? t('board.card.sessionClosed') : ''}${session?.folder_gone ? t('board.card.folderGone') : ''}`;
    chips.push({
      key: 'state',
      label: stateText,
      pin: true,
      node: (
        <span className="bra" data-state={live ?? card.state ?? undefined}>
          <b>—</b>
          <span data-tone={live === 'working' ? 'w' : live === 'waiting' ? 'y' : 'o'}>
            <StatusMark state={GLYPH[live ?? ''] ?? GLYPH.idle} /> {stateText}
          </span>
        </span>
      ),
    });
    chips.push({ key: 'auto', label: t('board.task.auto'), pin: true, node: <span className="bauto">{t('board.task.auto')}</span> });
    // ticket 1070: the account the Agents widget showed
    if (session?.account) chips.push({ key: 'acct', label: session.account, node: <span className="bauto" data-account>{session.account}</span> });
    if (card.project && !projectLane) chips.push(project(base(card.project)));
  } else {
    if (card.project) chips.push(project(base(card.project)));
    if (!note || (card.session_id && !session)) {
      const metaText = `${word}${card.session_id && !session ? t('board.card.sessionClosed') : ''}`;
      if (metaText) chips.push({ key: 'meta', label: metaText, node: <span className="bmeta dim">{metaText}</span> });
    }
  }
  const hasChipControls = isTaskLike(card) || chips.length > MAX_CARD_CHIPS;
  const isRenaming = renaming && task && !!onRenameSave && !!onRenameCancel;
  const body = (
    <>
      <span className="btop">
        <span className="btop-l">
          <Bdot s={dotState} />
          {isTaskLike(card) && <span className="bid" title={card.id}>#{shortId(card.id)}</span>}
          {named && <Logo s={named} />}
          {card.source === 'session' && session && <span className="bid">{cardAgent(session)}</span>}
          {agent && (
            <>
              {isTaskLike(card) && <span className="btop-sep" aria-hidden>·</span>}
              <span className="bagent" title={agent}>{agent}</span>
            </>
          )}
        </span>
      </span>
      <span className="bt">
        {isRenaming ? (
          <InlineTitle t={t} title={title} onSave={onRenameSave} onCancel={onRenameCancel} />
        ) : (
          <span className="btt" title={title}>{title}</span>
        )}
      </span>
      {note && (said || !facts) && <span className="bnote" title={note}>{note}</span>}
      {!hasChipControls && chips.length > 0 && <ChipRow t={t} items={chips} className={ROW.meta} />}
    </>
  );
  const extras = (
    <>
      {hasChipControls && chips.length > 0 && <ChipRow t={t} items={chips} className={card.source === 'session' ? ROW.meta : ROW.plain} />}
      {facts && f.pr && <DoneFacts t={t} core={core} chip={{ ...pr, url: prUrl }} number={prUrl.split('/').pop()!} updatedAt={card.updated_at} onOpenSession={prSession ? () => ctx.openSession(prSession) : undefined} />}
      {!item && f.receipt && card.receipt && (
        <span className="brc" title={card.receipt.sha}>
          {card.receipt.sha !== '-' && `${card.receipt.sha.slice(0, 7)} · `}
          {card.receipt.command} · <b data-pass={broken(card) ? 'false' : 'true'}>{card.receipt.result}</b>
        </span>
      )}
      {!item && f.receipt && !card.receipt && ownerMoved(card, column) && <span className="brc">{t('board.task.ownerMoved')}</span>}
      {missing && <span className="bmiss">{t('board.task.missing', { column: column ? columnTitle(t, column) : '', to: columnTitle(t, missing) })}</span>}
    </>
  );
  const props = {
    className: 'bcard',
    'data-menu': 'board', // V2-6a
    'data-menu-session': session?.id,
    'data-card': key,
    'data-menu-arg': key, // r7: the card menu's commands get the card key (board/cardMenu.ts)
    'data-source': card.source,
    'data-state': live ?? card.state,
    'data-done': done || undefined,
    'data-you': yourTurn(card, session) || undefined,
    'data-bad': broken(card, session) || undefined,
    'data-open': open || undefined,
    'data-renaming': isRenaming || undefined,
    'data-dragging': dragging || undefined,
    // needs 172: a card with nothing to do on click is no button (no tab stop, no pointer).
    'data-inert': !actionable(card) || undefined,
    onClick: (e: MouseEvent) => { if (!(e.target as Element).closest('.boardRoute')) onClick(e); },
    onKeyDown,
    onPointerDown,
  };
  // V2.5-34h: a card with buttons or links inside (PR facts, a task card's ref and chips) cannot be one
  // role=button (the accessibility tree drops the inner controls). So the card is a plain container; the title, note
  // and state are the one button (the tab stop), the rest are its siblings, and a click anywhere still opens the card.
  if (facts || hasChipControls || card.source === 'item') {
    // tabIndex -1: the menu hands focus back to the card (its data-menu row) when it closes.
    // Omit role="button"/tabIndex while inline rename is active so the rename input is never nested inside an interactive role.
    return (
      <div {...props} tabIndex={-1}>
        <div className="bmain" {...(isRenaming ? {} : { role: 'button', tabIndex: 0, 'aria-label': label })}>{body}</div>
        {extras}
        <Route t={t} core={core} card={card} sessions={ctx.sessions} />
      </div>
    );
  }
  if (!actionable(card)) {
    return (
      <div {...props} aria-label={label}>
        {body}
        {extras}
      </div>
    );
  }
  const host = link(card) && hostOf(link(card)!);
  return (
    <div {...props} role="button" tabIndex={0} aria-label={host ? `${label}${t('board.card.ariaLink', { host })}` : label} title={host ? t('board.card.opensLink', { host }) : undefined}>
      {body}
      {extras}
    </div>
  );
}

