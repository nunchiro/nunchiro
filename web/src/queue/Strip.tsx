// Needs you tray content: a fixed one-line slot where the user placed it (the default window has none).
// Shows a calm muted state line when 0 items wait (never 0 px, never layout jump).
// Arrivals never take focus. While the pointer, focus, IME composition, or a recent scroll
// is on the tray its order is frozen: new items append at the tail behind "new N" and retired
// cards keep their line as a calm receipt without swapping a Yes control underneath.
// Child session asks (carrying `session.parent`) show as `Lead ▸ child` and open the child thread.
import { useEffect, useId, useMemo, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { CHECK_MS, checking, kindKey, safeKindKey, withResumed, type Decision, type Session } from '../types';
import { answerOnce, plan, summary, withNote, type Act, type Plan } from './answer';
import { uniqueWaiting, type Item } from '../tree/decisions';
import { boardWho, resolveBoard } from './board'; // v1b-18
import { BOARD_LEVEL, NotifyLevel, type Level } from './notify'; // v1b-18
import { tEn, type Key } from '../i18n';
import { useHtmlLangT } from '../i18n/lib/useHtmlLangT';
import { sessionName } from '../Sidebar';
import { ResizeFrame } from '../chrome/ResizeHandles';
import { openExternal } from '../sandbox/link'; // v1b-18
import { PermissionSheet } from '../approval/PermissionSheet'; // v1a-23
import './queue.css';
import { lineError, rawError } from '../errors';
import { words } from '../layout/store';
import { AfterReading } from '../decisions/StepCard';
import { useReviewStash } from '../chat/reviewStash';
import { top } from '../room/room';

const base = (p: string) => p.replace(/\/+$/, '').split('/').pop() || p;

/** Ticket 473: two unlabeled sessions of one agent in one project read apart. Ticket 491: by the one rule the tab, tree,
 *  palette and card use (sessionNames.ts: a number by place among the project's open same-name sessions), not a number
 *  among the askers only, so the tray's "New Claude session 2" is the tab's too. Child sessions carrying `session.parent`
 *  resolve their Lead ancestor via `top` and render as `Lead ▸ child`; board items use the board label. */
export function trayWho(s: Session | undefined, d: Decision, byId: ReadonlyMap<string, Session>): string {
  if (d.board) return boardWho(d.board); // v1b-18: board
  if (d.owner?.type === 'effect_unknown') return words()('outbox.card.kindHelper'); // the core's own card: no session asked
  if (d.owner?.type === 'lessons') return words()('notes.title'); // the core's own week: no session asked
  if (d.owner?.type === 'install') return d.owner.name; // a bot template's card: no session asked
  if (!s) return words()('decisions.someSession');
  const child = sessionName(s);
  if (s.parent) {
    const lead = top(s, byId);
    if (lead.id !== s.id) return `${sessionName(lead)} ▸ ${child}`;
  }
  return child;
}

// `queue.focus` can fire while an overlay hides the tray; the tray picks it up when it mounts.
let request: { id: string; at: number } | null = null;
const listeners = new Set<(id: string) => void>();
window.addEventListener('nunchiro:queue.focus', (e) => {
  const id = (e as CustomEvent<{ id: string }>).detail.id;
  request = { id, at: Date.now() };
  listeners.forEach((f) => f(id));
});

interface Props {
  sessions: Session[];
  core: CoreClient;
  hint: string;
  /** Opens the item's session thread and stashes any active composer draft + selection for review return. */
  onOpen: (d: Decision) => void;
  /** Restores a stashed draft + selection after leaving a review; returns true if a stash was restored. */
  onRestoreDraft?: () => boolean;
  /** v1b-18: board decision items (kind `board`), queued with the session items. */
  board?: Decision[];
  /** v1b-18: the board decisions' notification level and its setter. */
  boardLevel?: { level: Level; set: (l: Level) => void };
  /** v1a-23: what sessions asked the owner to do (kind `owner`), queued with the session items. */
  owner?: Decision[];
}

/** The tray's order, which waiting.next walks too: oldest first, with stale flags after the items that need an
 * answer, so a flag never pushes one into "+N". */
export const waitingOrder = (sessions: Session[], board: Decision[], owner: Decision[]) =>
  uniqueWaiting([...sessions.flatMap((s) => s.pending), ...board, ...owner], d => d)
    .sort((a, b) => Number(a.kind === 'stale') - Number(b.kind === 'stale') || a.observed_at - b.observed_at);

/** One prompt filed again under a new id: same session and kind, and the same line, or its drawn dialog (screen only)
 *  taken over by its hook ask, whose command or file that dialog shows. */
const samePrompt = (old: Decision, d: Decision) =>
  d.id !== old.id && d.session_id === old.session_id && d.kind === old.kind &&
  (summary(d) === summary(old) || (!old.sources?.includes('hook') && !!d.sources?.includes('hook') && old.text.includes(summary(d))));

const SCROLL_FREEZE_MS = 600;

export function Strip({ sessions, core, hint, onOpen, onRestoreDraft, board = [], boardLevel, owner = [] }: Props) {
  const t = useHtmlLangT();
  const rawId = useId();
  const reviewStash = useReviewStash();
  const byId = useMemo(() => withResumed(new Map(sessions.map((s) => [s.id, s])), sessions), [sessions]); // a resumed asker's item keeps its old id
  const live = useMemo(() => waitingOrder(sessions, board, owner), [sessions, board, owner]);
  const liveById = useMemo(() => new Map(live.map((d) => [d.id, d])), [live]);
  const last = useRef(new Map<string, Decision>());
  live.forEach((d) => last.current.set(d.id, d));

  const [want, setWant] = useState<{ id: string; n: number; at: number; follow?: boolean } | null>(null);
  const [held, setHeld] = useState<{ shown: string[]; order: string[]; known: Set<string> } | null>(null);
  const [result, setResult] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState<string | null>(null);
  // v1a-23: the widget an owner item asks to approve, open in the permission sheet.
  const [sheet, setSheet] = useState<{ name: string; subject: 'widget' | 'source' | 'setup' } | null>(null);
  // V2-1b: when this window first saw each restored item; past CHECK_MS without fresh proof it offers its terminal.
  const restored = useRef(new Map<string, number>());
  const [, setLate] = useState(0);
  const now = Date.now();
  live.filter(checking).forEach((d) => restored.current.has(d.id) || restored.current.set(d.id, now));
  const firstDue = Math.min(...live.filter(checking).map((d) => (restored.current.get(d.id) ?? now) + CHECK_MS).filter((t) => t > now));
  useEffect(() => {
    if (!Number.isFinite(firstDue)) return;
    const timer = setTimeout(() => setLate((n) => n + 1), firstDue - Date.now());
    return () => clearTimeout(timer);
  }, [firstDue]);
  const pointer = useRef(false);
  const composing = useRef(false);
  const scrollFreezeUntil = useRef(0);
  const scrollTimer = useRef<number | null>(null);
  const before = useRef<HTMLElement | null>(null);
  const root = useRef<HTMLDivElement>(null);

  let ids: string[] = [];
  const target = want && liveById.has(want.id) ? want.id : null;
  if (target) ids = [target];
  else ids = live.slice(0, 1).map((d) => d.id);
  const shown = held?.shown ?? ids;
  const freshList = held ? live.filter((d) => !held.known.has(d.id)) : [];
  const fresh = freshList.length;
  const more = Math.max(0, live.length - shown.filter((id) => liveById.has(id)).length - fresh);

  // When the wanted card's item vanishes, note when: a redraw of the same prompt may re-file it (see below).
  // shortcut: read during render and timed by the next render (snapshots arrive every 100 ms while items
  // change); move to an effect with a timer if renders ever stop arriving during the 3 s.
  const gone = useRef<{ id: string; at: number } | null>(null);
  if (want && !liveById.has(want.id) && gone.current?.id !== want.id) gone.current = { id: want.id, at: Date.now() };
  const following = !!want && !liveById.has(want.id) && Date.now() - (gone.current?.at ?? 0) < 3000;
  const hold = () => {
    // Freeze even when empty so an arrival never pops a card directly under a resting pointer (F6).
    if (!held) setHeld({ shown: ids, order: live.map((d) => d.id), known: new Set(live.map((d) => d.id)) });
  };
  const release = () => {
    // Focus is read from the DOM: a focused button removed with its line leaves focus on the body without
    // a blur event in Chromium, so a flag would keep the tray frozen.
    const active = document.activeElement;
    if (pointer.current || composing.current || Date.now() < scrollFreezeUntil.current) return;
    if (active && active !== document.body && root.current?.contains(active)) return;
    setHeld(null);
    setResult({});
    if (!following) setWant(null);
  };

  // A line removed from under the pointer can cost the tray its pointerleave (Chromium): while frozen, any
  // pointer move outside it counts as leaving.
  const holdRef = useRef(hold);
  holdRef.current = hold;
  const releaseRef = useRef(release);
  releaseRef.current = release;
  useEffect(() => {
    const onComp = (e: Event) => {
      if (!(e.target instanceof Node) || !root.current?.contains(e.target)) return;
      composing.current = e.type === 'compositionstart';
      if (composing.current) holdRef.current();
      else releaseRef.current();
    };
    document.addEventListener('compositionstart', onComp, true);
    document.addEventListener('compositionend', onComp, true);
    return () => {
      document.removeEventListener('compositionstart', onComp, true);
      document.removeEventListener('compositionend', onComp, true);
      if (scrollTimer.current !== null) clearTimeout(scrollTimer.current);
    };
  }, []);
  useEffect(() => {
    if (!held) return;
    const move = (e: PointerEvent) => {
      if (pointer.current && !root.current?.contains(e.target as Node)) {
        pointer.current = false;
        releaseRef.current();
      }
    };
    document.addEventListener('pointermove', move);
    return () => document.removeEventListener('pointermove', move);
  }, [held]);
  useEffect(() => {
    const ask = (id: string) => {
      if (document.activeElement instanceof HTMLElement && !root.current?.contains(document.activeElement)) before.current = document.activeElement;
      setHeld(null);
      setWant((w) => ({ id, n: (w?.n ?? 0) + 1, at: Date.now() }));
    };
    listeners.add(ask);
    if (request && Date.now() - request.at < 2000) ask(request.id);
    request = null;
    return () => void listeners.delete(ask);
  }, []);
  // A card opens only on the user's click or key; focus it once it is drawn. A followed redraw keeps focus
  // only where it still is: if the user went back to typing, it stays there.
  useEffect(() => {
    if (!want) return;
    const active = document.activeElement;
    if (want.follow && active && active !== document.body && !root.current?.contains(active)) return;
    root.current?.querySelector<HTMLElement>(`.qcard[data-item="${CSS.escape(want.id)}"]`)?.focus();
  }, [want]);
  // Opening a tab for the first time fits its terminal; the PTY resize makes the agent redraw, and the core
  // may file the redrawn prompt under a new id. Follow the focused card to it: same session, kind and text,
  // within 3 s. A different prompt never inherits focus.
  useEffect(() => {
    if (!want || !following) return;
    const old = last.current.get(want.id);
    const next = old && live.find((d) => samePrompt(old, d));
    if (!next) return;
    setHeld((h) => h && {
      shown: h.shown.map((x) => (x === old.id ? next.id : x)),
      order: h.order.map((x) => (x === old.id ? next.id : x)),
      known: new Set([...h.known, next.id]),
    });
    setWant({ ...want, id: next.id, follow: true });
    // No dependency list on purpose: it must see every snapshot during the 3 s.
  });
  // A line held under the pointer follows the same prompt to its new id too (its drawn dialog is filed first and its hook
  // ask takes over under a new id ms later): it stays the line it was, never "gone" with the prompt as "new 1". An
  // answered line, another prompt or one filed 3 s later is a different item and waits as new.
  useEffect(() => {
    if (!held) return;
    const swap = new Map<string, string>();
    for (const id of held.shown) {
      const old = liveById.has(id) || result[id] === 'answered' ? undefined : last.current.get(id);
      const next = old && live.find((d) => !held.known.has(d.id) && samePrompt(old, d) && d.observed_at - old.observed_at < 3000);
      if (next) swap.set(id, next.id);
    }
    if (swap.size) {
      setHeld({
        shown: held.shown.map((x) => swap.get(x) ?? x),
        order: held.order.map((x) => swap.get(x) ?? x),
        known: new Set([...held.known, ...swap.values()]),
      });
    }
  });

  /** Leaves a card: restores any stashed review draft/selection, or returns focus to where the user was. */
  const leave = () => {
    if (onRestoreDraft?.()) {
      before.current = null;
      release();
      return;
    }
    const back = before.current;
    before.current = null;
    if (back) back.focus();
    else if (root.current?.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
    // Focus may have dropped to the body with no blur event (its line was replaced first): release here too.
    release();
  };
  // Ticket 199 + F6 frozen order: "+N" walks the frozen order (wrapping) without reordering or pulling in new tail items.
  const next = () => {
    const baseOrder = held
      ? held.order.filter((id) => liveById.has(id))
      : live.map((d) => d.id);
    if (baseOrder.length <= 1) return;
    const at = baseOrder.indexOf(shown[0]);
    const nextId = baseOrder[(at + 1) % baseOrder.length];
    if (!nextId || nextId === shown[0]) return;
    if (held) setHeld({ ...held, shown: [nextId] });
    setWant((w) => ({ id: nextId, n: (w?.n ?? 0) + 1, at: Date.now() }));
  };
  // Clicking the "new N" pill appends the new tail items into the frozen order and opens the first new item.
  const showNew = () => {
    if (!freshList.length) return;
    const first = freshList[0];
    setHeld((h) => h && {
      shown: [first.id],
      order: [...h.order, ...freshList.map((d) => d.id)],
      known: new Set([...h.known, ...freshList.map((d) => d.id)]),
    });
    setWant((w) => ({ id: first.id, n: (w?.n ?? 0) + 1, at: Date.now() }));
  };
  // When Open was last clicked: the second click of a double-click there answers nothing.
  const openedAt = useRef(0);
  const send = (d: Decision, a: Act) => {
    if (busy) return;
    // V2-8e: one answer per item across the tray, the tree rows, the peek and the card.
    const once = answerOnce(d.id, () => (d.board ? resolveBoard(core, d.board) : core.request({ op: 'answer', item: d.id, answer: withNote(d.id, a.answer), confirmed: false }))); // v1b-18
    if (!once) return;
    setBusy(d.id);
    once
      .then(() => {
        setResult((r) => ({ ...r, [d.id]: 'answered' }));
        // The ack can land after the user moved on to another card: only the answered card closes or
        // gives focus back.
        setWant((w) => (w?.id === d.id ? null : w));
        const active = document.activeElement as HTMLElement | null;
        // Its line may already be gone with the focused button, leaving focus on the body.
        const onIt = !active || active === document.body || !!root.current?.querySelector(`.qcard[data-item="${CSS.escape(d.id)}"]`)?.contains(active);
        if (onIt) leave();
      })
      .catch((e: Error) => setResult((r) => ({ ...r, [d.id]: rawError(e) })))
      .finally(() => setBusy(null));
  };

  const cards = shown.map((id) => {
    const d = liveById.get(id);
    const seen = d ?? last.current.get(id);
    if (!seen) return null;
    if (d?.peer) return (
      <div key={id} className="qcard" data-item={id} data-peer-decision={d.peer.machine} data-offline={d.peer.offline || undefined} tabIndex={0}>
        <span className="what">{d.text}</span>
        <span className="note">{t('decisions.answerOn', { machine: d.peer.machine })}</span>
        {d.peer.offline && <span className="note">{t('decisions.offline')}</span>}
      </div>
    );
    const s = byId.get(seen.session_id);
    const who = trayWho(s, seen, byId);
    const isChild = !seen.board && !!s?.parent && who.includes(' ▸ ');
    if (!d)
      return (
        <div key={`gone-${id}`} className="qcard gone" data-gone={id}>
          <span className="who" data-lineage={isChild ? 'child' : undefined}>{who}</span>
          <span className="what">{result[id] === 'answered' ? t('rest.shell.strip.answered') : t('rest.shell.strip.gone')}</span>
        </div>
      );
    // The core refuses an answer from here (`rowPlan`): the line says so and keeps the way to the card, also with the focus.
    const own = plan(d, s, t);
    const dead = !own.note && d.kind === 'permission' && !!(d as Item).terminal_only;
    const p: Plan = dead ? { acts: [], terminal: [], note: t('rest.shell.strip.inTerminal') } : own;
    const late = checking(d) && now - (restored.current.get(d.id) ?? now) >= CHECK_MS; // V2-1b
    if (late) p.note = t('own.ans.notProved');
    const text = d.board || d.owner ? d.text : summary(d); // v1b-18: a board question is plain text; v1a-23: so is an owner item
    const project = d.board ? d.board.project : s?.project; // v1b-18
    const error = result[id] && result[id] !== 'answered' ? result[id] : null;
    return (
      <div
        key={id}
        className="qcard"
        data-item={id}
        data-kind={d.kind}
        data-checking={checking(d) || undefined}
        tabIndex={0}
        onFocus={() => want?.id !== id && setWant({ id, n: want?.n ?? 0, at: Date.now() })}
        role="group"
        aria-label={`${who}, ${project ? base(project) : ''}: ${t(safeKindKey(d.kind))}. ${text}`}
        onKeyDown={(e) => {
          // A key that belongs to an IME composition is the IME's, never an answer (keyCode 229 alone is not
          // composing: a Korean input source sends it for every key, 07a).
          if (e.nativeEvent.isComposing || e.metaKey || e.ctrlKey || e.altKey) return;
          // v1b-18: an open full-text panel closes first (the browser closes it on this Escape).
          if (e.code === 'Escape' && e.currentTarget.querySelector('.rzf:popover-open')) return;
          if (e.code === 'Escape') return e.preventDefault(), leave();
          const act = p.acts.find((a) => a.code && a.code === e.code);
          if (act) e.preventDefault(), send(d, act);
        }}
      >
        <span className="tg">{t((Object.hasOwn(kindKey, d.kind) ? `a11y.chip.${d.kind}` : 'a11y.chip.owner') as Key)}</span>
        <span className="who" data-lineage={isChild ? 'child' : undefined}>{who}</span>
        <span className="what" title={d.text}>
          {text}
        </span>
        {/* A rule change keeps its yes here: it says what the session read first, as calm metadata. */}
        {(d.owner?.type === 'permission_answers' || d.owner?.type === 'lead_accounts') && <AfterReading d={d} t={t} />}
        <span className="dim">{project ? base(project) : ''}</span>
        {p.terminal.length > 0 && (
          <span className="qterm" title={p.terminal.join('\n')}>
            {p.terminal.join(' · ')} · {t('rest.shell.strip.inTerminal')}
          </span>
        )}
        {(error ?? p.note) && (
          <span className={error ? 'note err' : 'note'} role={error ? 'alert' : undefined} title={error ?? undefined} aria-describedby={error ? `${rawId}${encodeURIComponent(id)}` : undefined}>
            {error ? lineError(t, error) : p.note}
          </span>
        )}
        {error && (
          <span hidden id={`${rawId}${encodeURIComponent(id)}`}>
            {error}
          </span>
        )}
        {/* No focus on press, so the card does not swap this for the answer buttons under the pointer. */}
        <button type="button" className={dead ? 'btn' : 'btn qopen'} onMouseDown={(e) => e.preventDefault()} onClick={() => ((openedAt.current = Date.now()), onOpen(d))}>
          {late ? t('rest.shell.strip.openTerminal') : t('rest.shell.strip.open')}
        </button>
        <span className="qacts">
          {p.acts.map((a) => (
            <button type="button" key={a.label} className="btn" disabled={busy === id} onClick={(e) => (e.detail > 0 && Date.now() - openedAt.current < 500 ? undefined : send(d, a))}>
              {a.label}
            </button>
          ))}
          {/* v1a-23: the core approves only what the sheet shows, at the hash it shows. */}
          {d.owner?.type === 'approval' && (
            <button type="button" className="btn" onClick={() => d.owner?.type === 'approval' && setSheet({ name: d.owner.name, subject: d.owner.subject })}>
              {t('rest.shell.strip.review')}
            </button>
          )}
          {/* Ticket 259: the setup sheet reads the script from the worktree and approves exactly what it shows. */}
          {d.owner?.type === 'setup' && (
            <button type="button" className="btn" onClick={() => d.owner?.type === 'setup' && setSheet({ name: d.owner.path, subject: 'setup' })}>
              {t('rest.shell.strip.review')}
            </button>
          )}
          {/* v1b-18: the full question in the top layer, so nothing in the window moves; the link opens in the
              user's browser. */}
          {d.board && (
            <>
              <button type="button" className="btn" popoverTarget={`qfull-${id}`}>
                {t('rest.shell.strip.fullText')}
              </button>
              {d.board.url && (
                <button type="button" className="btn" onClick={() => void openExternal(d.board!.url!)}>
                  {t('rest.shell.strip.open')}
                </button>
              )}
            </>
          )}
        </span>
        {d.board && (
          <ResizeFrame name="question" min={{ w: 320, h: 160 }} popover={`qfull-${id}`}>
          <div className="qfull" role="dialog" aria-label={t('rest.shell.strip.fullQuestion', { name: who })}>
            <div className="qfull-h">
              {who}
              {project ? ` · ${base(project)}` : ''} · {d.board.title}
            </div>
            <p>{d.text}</p>
          </div>
          </ResizeFrame>
        )}
      </div>
    );
  });

  return (
    <div
      ref={root}
      className="qstrip"
      data-empty={shown.length === 0 ? '' : undefined}
      onPointerEnter={() => ((pointer.current = true), hold())}
      onPointerLeave={() => ((pointer.current = false), release())}
      onScroll={() => {
        scrollFreezeUntil.current = Date.now() + SCROLL_FREEZE_MS;
        hold();
        if (scrollTimer.current !== null) clearTimeout(scrollTimer.current);
        scrollTimer.current = window.setTimeout(() => ((scrollTimer.current = null), releaseRef.current()), SCROLL_FREEZE_MS);
      }}
      onFocus={hold}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node)) release();
      }}
    >
      {shown.length === 0 && <span className="qquiet">{t('needsYou.empty')}</span>}
      <div className="sh">
        <span className="sr">
          {t('shell.widget.needs_you')}
          <span aria-live="polite">{live.length > 0 ? ` · ${live.length} · ${t('rest.shell.strip.keepsFocus')}` : ''}</span>
        </span>
        <span className="sp" />
        {fresh > 0 ? (
          <button type="button" className="qnew qnew-btn" onClick={showNew}>
            {t('rest.shell.strip.new', { n: fresh })}
          </button>
        ) : (
          <span className="qnew" />
        )}
        {more > 0 && (
          <button type="button" className="qmore" title={t('chat.strip.next')} aria-label={`+${more}, ${t('chat.strip.next')}`} onClick={next}>
            +{more}
          </button>
        )}
        {reviewStash && onRestoreDraft && (
          <button type="button" className="btn qback" title={t('needsYou.backToDraftTip')} onClick={() => onRestoreDraft()}>
            {t('needsYou.backToDraft')}
          </button>
        )}
        {boardLevel && board.length > 0 && <NotifyLevel t={tEn} session={BOARD_LEVEL} label={t('rest.shell.strip.boardDecisions')} level={boardLevel.level} onChange={(_, l) => boardLevel.set(l)} />}
        {shown.length > 0 && <span className="kbd">{hint}</span>}
      </div>
      {shown.length > 0 && <span className="qto">{t('rest.shell.strip.toCard')}</span>}
      {shown.length > 0 && <div className="qcards">{cards}</div>}
      {/* v1a-23: outside the cards, so keys typed in the sheet never reach a card's answer keys. */}
      {sheet && <PermissionSheet core={core} name={sheet.name} subject={sheet.subject} onClose={() => setSheet(null)} onGranted={() => setSheet(null)} />}
    </div>
  );
}
