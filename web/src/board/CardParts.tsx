// V2.5-37 (draft B): the task card's parts: ref link, role + assignee chips, stale badge, history with undo.
import { useState, type MouseEvent, type ReactNode } from 'react';
import { openFileAt } from '../files/open';
import { Icon } from '../icons/Icon';
import { StatusMark } from '../tree/RowIcon';
import { openExternal, webUrl } from '../sandbox/link';
import { columnTitle, type Attachment, type Card, type Column, type ItemEvent, type ItemLink } from './model';
import type { T } from './Board';
import { shortId } from './tasks';

const stop = (e: { stopPropagation: () => void }) => e.stopPropagation();

/**
 * A ticket path opens in a file tab of the card's session (its first live attached one, else the coordinator, which
 * wrote the card: needs 154); a URL opens in the user's browser.
 */
export function RefLink({ t, card, fallback }: { t: T; card: Card; fallback: string | null }) {
  const ref = card.ref!;
  const url = /^https?:\/\//i.test(ref) ? webUrl(ref) : null;
  const root = card.session_id ?? card.attachments?.find((a) => a.label !== null)?.session_id ?? fallback;
  const usable = url !== null || (!/^[a-z]+:/i.test(ref) && root !== null);
  const go = (e: MouseEvent) => {
    e.preventDefault();
    stop(e);
    if (url) void openExternal(url);
    else if (root) openFileAt(root, ref.replace(/^\.?\//, ''));
  };
  // Draft B shows the ref short ("tickets/183"): a URL's last two path parts, a long path cut from the left.
  const short = url ? new URL(url).pathname.split('/').filter(Boolean).slice(-2).join('/') || url : ref.length > 40 ? `…${ref.slice(-39)}` : ref;
  return (
    <a
      className="bref"
      href={url ?? '#'}
      title={usable || /^https?:/i.test(ref) ? ref : t('board.task.refNoSession', { ref })}
      aria-label={ref}
      aria-disabled={!usable || undefined}
      onPointerDown={stop}
      onKeyDown={(e) => stop(e)}
      onClick={usable ? go : (e) => (e.preventDefault(), stop(e))}
    >
      {short}
    </a>
  );
}

/** "waits on #id" chips; the target card's title is the tooltip. The columns card and (look v35 b S3-3) the watch card. */
export function WaitsOn({ t, ids, cards }: { t: T; ids: string[]; cards: Card[] }) {
  return ids.map((id) => (
    <span key={id} className="bwo" title={cards.find((c) => c.source === 'manual' && c.id === id)?.title}>
      {t('board.task.waitsOn', { id: shortId(id) })}
    </span>
  ));
}

/** The tree row's StatusMark and a word per state, never colour alone; a gone session has no mark (`old`), as in the tree. */
const DOT = { working: ['w', 'work', 'board.task.working'], needs_decision: ['y', 'need', 'board.task.yourTurn'] } as const;
const IDLE = ['o', 'idle', 'board.task.idle'] as const;
const GONE = 'gone'; // a data token, not a word

export interface ChipItem {
  key: string;
  label: string;
  node: ReactNode;
  /** An urgent state (your turn) or a session's "auto": never folded behind +N (WCAG 1.4.1, BRD-1 review). */
  pin?: boolean;
}

/** O2-07: safe external PR link builder for `Link::Pr` (`https://github.com/<owner/repo>/pull/<n>`). */
export function prLinkUrl(repo: string, num: number): string | null {
  if (!/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repo) || !Number.isInteger(num) || num <= 0) return null;
  return webUrl(`https://github.com/${repo}/pull/${num}`);
}

/** O2-07: compact `PR #N` chip for a Work Item's linked pull request. */
export function prChipItem(t: T, link: Extract<ItemLink, { kind: 'pr' }>): ChipItem {
  const label = t('board.item.prChip', { n: link.number });
  const href = prLinkUrl(link.repo, link.number);
  const tip = `${link.repo}#${link.number}`;
  const node = href ? (
    <a
      className="bitem-pr"
      data-chip="pr"
      href={href}
      title={tip}
      aria-label={label}
      onPointerDown={stop}
      onKeyDown={(e) => stop(e)}
      onClick={(e) => {
        e.preventDefault();
        stop(e);
        void openExternal(href);
      }}
    >
      {label}
    </a>
  ) : (
    <span className="bitem-pr" data-chip="pr" title={tip}>
      {label}
    </span>
  );
  return { key: `pr:${link.repo}#${link.number}`, label, node };
}
/** Max chips shown on a card face before folding the rest into a compact `+N` overflow chip (BRD-1). */
export const MAX_CARD_CHIPS = 2;

export function attachmentChip(t: T, a: Attachment, onOpen: (id: string) => void): ChipItem {
  const [tone, shape, word] = a.label === null ? (['o', 'old', 'board.task.gone'] as const) : a.state === 'working' || a.state === 'needs_decision' ? DOT[a.state] : IDLE;
  const role = a.role || '—';
  const label = a.label === null ? `${role} · ${t(word)}` : `${role} · ${a.label} · ${t(word)}`;
  const inner = (
    <>
      <b>{role}</b>
      <span data-tone={tone}>
        {a.label ?? ''} <StatusMark state={shape} /> {t(word)}
      </span>
    </>
  );
  // needs 171: a live chip opens its session; a gone one (label null) is plain text. Neither falls through to the card.
  const node =
    a.label === null ? (
      <span className="bra" data-state={a.state ?? GONE} title={`${role} · ${t(word)}`}>
        {inner}
      </span>
    ) : (
      <button type="button" className="bra" data-state={a.state ?? GONE} title={t('board.card.openSession', { label: `${role} · ${a.label}` })} onPointerDown={stop} onKeyDown={(e) => stop(e)} onClick={(e) => (stop(e), onOpen(a.session_id))}>
        {inner}
      </button>
    );
  return { key: `att:${a.session_id}`, label, node, pin: a.label !== null && a.state === 'needs_decision' };
}

/**
 * Compact bottom chip row: past `max` chips the rest fold into a `+N` button whose tooltip lists them. Callers put
 * pinned chips first; pinned chips always show, even past `max`.
 */
export function ChipRow({ t, items, max = MAX_CARD_CHIPS, className = 'bmt bchips' }: { t: T; items: ChipItem[]; max?: number; className?: string }) {
  const [open, setOpen] = useState(false);
  if (!items.length) return null;
  const keep = Math.max(max, items.filter((c) => c.pin).length);
  const hidden = items.slice(keep);
  const shown = hidden.length && !open ? items.slice(0, keep) : items;
  const list = hidden.map((c) => c.label).join(t('board.chips.sep'));
  const name = open ? t('board.chips.less') : t('board.chips.more', { n: hidden.length, list });
  return (
    <span className={className}>
      {shown.map((c) => (
        <span key={c.key} className="bchip-slot">
          {c.node}
        </span>
      ))}
      {hidden.length > 0 && (
        <button type="button" className="bchip-more" aria-expanded={open} aria-label={name} title={name} onPointerDown={stop} onKeyDown={(e) => stop(e)} onClick={(e) => (stop(e), setOpen(!open))}>
          {open ? '−' : `+${hidden.length}`}
        </button>
      )}
    </span>
  );
}

export function Stale({ t, minutes }: { t: T; minutes: number }) {
  const text = t('board.task.stale', { n: minutes });
  return (
    <span className="bstale" role="img" aria-label={text} title={t('board.task.staleHint')}>
      <Icon name="clock" size={11} />
      <span aria-hidden>{text}</span>
    </span>
  );
}

const MOVED = { undo: 'board.hist.undone', move: 'board.hist.moved' } as const;
const hm = (at: number) => new Date(at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });

type TimelineRow =
  | { at: number; src: 'change'; change: NonNullable<Card['history']>[number] }
  | { at: number; src: 'event'; event: ItemEvent };

/** Newest first: board Change rows merged with O2-07 item lifecycle events (signal, verdict, wait, ask, custody, alert) + Undo. */
export function History({ t, card, columns, off, onUndo }: { t: T; card: Card; columns: Column[]; off: boolean; onUndo: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const name = (id: string | null) => {
    const c = id === null ? undefined : columns.find((x) => x.id === id);
    return c ? columnTitle(t, c) : (id ?? '');
  };
  const who = (actor: string) => (actor === 'owner' ? t('board.hist.you') : actor);
  const changeRows: TimelineRow[] = (card.history ?? []).map((change) => ({ at: change.at, src: 'change', change }));
  const eventRows: TimelineRow[] = (card.item_events ?? []).map((event) => ({ at: event.at, src: 'event', event }));
  const rows = [...changeRows, ...eventRows].reverse().sort((a, b) => b.at - a.at);
  // The change undo would take back: the newest board Change that changed the card (draft B marks it).
  const last = card.can_undo ? rows.findIndex((r) => r.src === 'change' && r.change.kind !== 'refused') : -1;
  const what = (h: NonNullable<Card['history']>[number]) =>
    h.kind === 'create'
      ? t('board.hist.created', { to: name(h.to) })
      : h.kind === 'edit'
        ? t('board.hist.edited')
        : h.kind === 'refused'
          ? t('board.hist.refused', { from: name(h.from ?? card.column), to: name(h.to), reason: h.reason ?? '' })
          : t(h.kind === 'undo' ? MOVED.undo : MOVED.move, { from: name(h.from), to: name(h.to) });
  return (
    <div className="bhist" role="group" aria-label={t('board.hist.label')} onPointerDown={stop} onClick={stop} onKeyDown={(e) => stop(e)}>
      <ol>
        {rows.map((r, i) =>
          r.src === 'change' ? (
            <li key={`c-${r.at}-${i}`} data-kind={r.change.kind} data-last={i === last || undefined}>
              <time dateTime={new Date(r.at).toISOString()}>{hm(r.at)}</time>
              <span>
                <b>{who(r.change.actor)}</b> {what(r.change)}
              </span>
            </li>
          ) : (
            <li key={`e-${r.at}-${i}`} data-kind={r.event.kind} data-item-event="true">
              <time dateTime={new Date(r.at).toISOString()}>{hm(r.at)}</time>
              <span>
                <b>{who(r.event.actor)}</b> {r.event.text}
              </span>
            </li>
          ),
        )}
      </ol>
      <button
        type="button"
        className="bundo"
        disabled={!card.can_undo || busy || off}
        title={off ? t('board.hist.unavailable') : card.can_undo ? t('board.hist.undoHint') : t('board.hist.nothing')}
        onClick={() => {
          setBusy(true);
          void onUndo().finally(() => setBusy(false));
        }}
      >
        <svg viewBox="0 0 24 24" aria-hidden><path d="M9 14L4 9l5-5M4 9h10a6 6 0 0 1 0 12h-3" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" /></svg>
        {t('board.hist.undo')}
      </button>
    </div>
  );
}
