// One card: session cards show the session's state in a word and a dot shape (never colour alone). V2.5-37 (draft B):
// a task card also shows its #id, ref link, role + assignee chips, "waits on", the stale badge, the receipt line and,
// expanded, its history with "Undo last change".
import { useEffect, useState, type KeyboardEvent, type PointerEvent } from 'react';
import type { CoreClient } from '../api';
import { pullUrl, type PrChipData } from '../chat/PrChip';
import { sessionName } from '../Sidebar';
import { RowIcon, type IconKind } from '../tree/RowIcon';
import { status, type Session } from '../types';
import { actionable, columnTitle, hostOf, keyOf, link, type Card, type Column } from './model';
import type { T } from './Board';
import { DoneFacts } from './DoneFacts';
import { attachmentChip, ChipRow, History, MAX_CARD_CHIPS, RefLink, Stale, type ChipItem } from './CardParts';
import { base, broken, ownerMoved, receiptMissing, shortId, staleMinutes, taskDot, unmark, yourTurn } from './tasks';
import type { Field } from './views';

/** The task card's dot. Your turn and broken are the tree rows' hand and x-circle, not a colour alone (WCAG 1.4.1, ticket 293 round 3). */
const GLYPH: Record<string, IconKind> = { you: 'hand', needs_decision: 'hand', bad: 'fail' };
export function Bdot({ s }: { s: string }) {
  const g = GLYPH[s];
  return (
    <i className="bdot" data-s={s} data-g={g} aria-hidden>
      {g && <RowIcon kind={g} />}
    </i>
  );
}

const DOT = { working: 'working', needs_decision: 'waiting', review: 'idle', done: 'done', idle: 'idle' } as const;
/** Data tokens, not words: the meta-row dot of a card that is not a task, and the chip row's classes. */
const MARK = { bad: 'bad', you: 'you', idle: 'idle' } as const;
const ROW = { meta: 'bmt bchips bmeta', plain: 'bmt bchips' } as const;
const stop = (e: { stopPropagation: () => void }) => e.stopPropagation();

export interface CardCtx {
  columns: Column[];
  /** Every card on the board, for "waits on" ids and titles. */
  cards: Card[];
  now: number;
  onUndo: (card: Card) => Promise<void>;
  /** The core refused or did not answer board_undo: Undo is disabled with its reason. */
  undoOff: boolean;
  /** Expanded cards by key, kept by the board so a card that moves cell stays open. */
  open: ReadonlySet<string>;
  onToggle: (card: Card) => void;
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

export function CardView({ t, core, card, session, column, projectLane = false, ctx, done = false, dragging, onClick, onKeyDown, onPointerDown }: { t: T; core: CoreClient; card: Card; session?: Session; column?: Column; /** The card sits in a project lane, which already names its project. */ projectLane?: boolean; ctx: CardCtx; /** The card sits in a column that takes the done state. */ done?: boolean; dragging: boolean; onClick: () => void; onKeyDown: (e: KeyboardEvent) => void; onPointerDown: (e: PointerEvent) => void }) {
  const [pr, setPr] = useState<PrChipData | null>(null);
  const open = ctx.open.has(keyOf(card));
  // A task card's PR comes from its first attached session (ticket 177's line), a session card's from itself.
  const prSession = card.source === 'session' ? card.session_id : card.source === 'manual' ? (card.attachments?.[0]?.session_id ?? null) : null;
  useEffect(() => {
    setPr(null);
    if (!prSession) return;
    let active = true;
    void core.request({ op: 'pr_chip', id: prSession }).then((reply) => {
      if (active) setPr((reply as { chip: PrChipData | null }).chip);
    }, () => {});
    return () => { active = false; };
  }, [core, prSession, card.updated_at]);
  const prUrl = pr && pullUrl(pr.url);
  const key = keyOf(card);
  const report = ctx.setPr;
  useEffect(() => report(key, prUrl || null), [report, key, prUrl]);
  const facts = done && pr && prUrl;
  // Look 1117 v4f (B-S2-1): a note an agent wrote in markdown reads as plain words, as the Board's other texts do.
  // Look 1117 v5 (B-S2-1): the core's words for the card (its note, else its task's outcome), not its title again.
  const own = unmark(card.note || card.text || '');
  const said = own === card.title ? '' : own;
  const note = said || (prUrl && ctx.fields.pr ? `${t('chat.pr.prefix')} #${prUrl.split('/').pop()}` : '');
  // V1A-58: a live session's card says what its header, tree and AGENTS row say (status()); the column holds the board's
  // own placement. Only a closed session falls back to the core's state word.
  const live = card.source === 'session' && session ? status(session) : null;
  const dot = live ?? (card.stale ? 'stale' : card.state && DOT[card.state]);
  const word = live ?? (card.state ? (card.stale ? t('board.word.stale') : card.state === 'idle' ? '' : t(`board.state.${card.state}`)) : card.source === 'integration' ? card.source_name : t('board.word.manual'));
  const title = card.source === 'session' && session ? sessionName(session) : card.title;
  const label = `${t('board.card.aria', { title, word: String(word) })}${card.project ? t('board.card.ariaProject', { project: base(card.project) }) : ''}${card.source === 'session' ? t('board.card.ariaOpens') : card.source === 'manual' ? t('board.card.ariaEdit') : ''}`;
  const task = card.source === 'manual';
  const stale = staleMinutes(card, column, ctx.now, ctx.threshold);
  const f = ctx.fields;
  const waits = f.waits ? (card.waits_on ?? []) : [];
  const missing = receiptMissing(card, ctx.columns);
  // BRD-1 Tier 1: a 4px live-state dot + quiet mono meta (`#id · agent` for tasks, `kind` for sessions). Your turn and
  // broken keep the tree rows' hand and x-circle glyph instead of the dot, so neither is colour alone (WCAG 1.4.1).
  const dotState = task ? taskDot(card, session, column) : broken(card, session) ? MARK.bad : dot === 'waiting' ? MARK.you : (dot ?? MARK.idle);
  const agent = task
    ? (card.attachments?.find((a) => a.label)?.label ?? t('board.word.manual'))
    : card.source === 'integration'
      ? (card.source_name ?? '')
      : '';
  // BRD-1 Tier 3: one bottom chip row that folds past 2 chips into +N. Order is fold priority: urgent state first
  // (pinned, never folded), then auto, ref, stale, the other attachments, waits on, project.
  const chips: ChipItem[] = [];
  const project = (name: string): ChipItem => ({ key: 'proj', label: name, node: <span className="btag" title={card.project!}>{name}</span> });
  if (task) {
    const atts = f.role ? (card.attachments ?? []).map((a) => attachmentChip(t, a, ctx.openSession)) : [];
    chips.push(...atts.filter((c) => c.pin));
    if (f.ref && card.ref) chips.push({ key: 'ref', label: card.ref, node: <RefLink t={t} card={card} fallback={ctx.coordinator} /> });
    if (stale !== null) chips.push({ key: 'stale', label: t('board.task.stale', { n: stale }), node: <Stale t={t} minutes={stale} /> });
    chips.push(...atts.filter((c) => !c.pin));
    for (const id of waits) {
      const text = t('board.task.waitsOn', { id: shortId(id) });
      chips.push({ key: `wo:${id}`, label: text, node: <span className="bwo" title={ctx.cards.find((c) => c.source === 'manual' && c.id === id)?.title}>{text}</span> });
    }
    if (f.project && card.project) chips.push(project(base(card.project)));
  } else if (card.source === 'session') {
    const stateText = `${live === 'working' ? '●' : live === 'waiting' ? '◆' : '○'} ${word}${card.session_id && !session ? t('board.card.sessionClosed') : ''}${session?.folder_gone ? t('board.card.folderGone') : ''}`;
    chips.push({
      key: 'state',
      label: stateText,
      pin: true,
      node: (
        <span className="bra" data-state={live ?? card.state ?? undefined}>
          <b>—</b>
          <span data-tone={live === 'working' ? 'w' : live === 'waiting' ? 'y' : 'o'}>{stateText}</span>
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
  const hasChipControls = task || chips.length > MAX_CARD_CHIPS;
  const body = (
    <>
      <span className="btop">
        <span className="btop-l">
          <Bdot s={dotState} />
          {task && <span className="bid" title={card.id}>#{shortId(card.id)}</span>}
          {card.source === 'session' && session && <span className="bid">{session.kind}</span>}
          {agent && (
            <>
              {task && <span className="btop-sep" aria-hidden>·</span>}
              <span className="bagent" title={agent}>{agent}</span>
            </>
          )}
        </span>
      </span>
      <span className="bt">
        <span className="btt" title={title}>{title}</span>
      </span>
      {note && (said || !facts) && <span className="bnote" title={note}>{note}</span>}
      {!hasChipControls && chips.length > 0 && <ChipRow t={t} items={chips} className={ROW.meta} />}
    </>
  );
  const extras = (
    <>
      {hasChipControls && chips.length > 0 && <ChipRow t={t} items={chips} className={card.source === 'session' ? ROW.meta : ROW.plain} />}
      {facts && f.pr && <DoneFacts t={t} core={core} chip={{ ...pr, url: prUrl }} number={prUrl.split('/').pop()!} updatedAt={card.updated_at} onOpenSession={prSession ? () => ctx.openSession(prSession) : undefined} />}
      {f.receipt && card.receipt && (
        <span className="brc" title={card.receipt.sha}>
          {card.receipt.sha !== '-' && `${card.receipt.sha.slice(0, 7)} · `}
          {card.receipt.command} · <b data-pass={broken(card) ? 'false' : 'true'}>{card.receipt.result}</b>
        </span>
      )}
      {f.receipt && !card.receipt && ownerMoved(card, column) && <span className="brc">{t('board.task.ownerMoved')}</span>}
      {missing && <span className="bmiss">{t('board.task.missing', { column: column ? columnTitle(t, column) : '', to: columnTitle(t, missing) })}</span>}
      {task && (
        <button type="button" className="bexp" aria-expanded={open} aria-label={t('board.hist.toggle', { title })} title={t('board.hist.toggle', { title })} onPointerDown={stop} onKeyDown={(e) => stop(e)} onClick={(e) => (stop(e), ctx.onToggle(card))}>
          <svg viewBox="0 0 10 10" aria-hidden><path d="M3.5 2l3 3-3 3" fill="none" stroke="currentColor" strokeWidth="1.5" /></svg>
        </button>
      )}
      {task && open && <History t={t} card={card} columns={ctx.columns} off={ctx.undoOff} onUndo={() => ctx.onUndo(card)} />}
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
    'data-dragging': dragging || undefined,
    // needs 172: a card with nothing to do on click is no button (no tab stop, no pointer).
    'data-inert': !actionable(card) || undefined,
    onClick,
    onKeyDown,
    onPointerDown,
  };
  // V2.5-34h: a card with buttons or links inside (PR facts, a task card's ref, chips and history) cannot be one
  // role=button (the accessibility tree drops the inner controls). So the card is a plain container; the title, note
  // and state are the one button (the tab stop), the rest are its siblings, and a click anywhere still opens the card.
  if (facts || hasChipControls) {
    // tabIndex -1: the menu hands focus back to the card (its data-menu row) when it closes.
    return (
      <div {...props} tabIndex={-1}>
        <div className="bmain" role="button" tabIndex={0} aria-label={label}>{body}</div>
        {extras}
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

