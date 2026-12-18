// The chat turn rail: a 6px tick per message the user sent, in the transcript's left gutter, with a preview, a jump
// and previous/next arrows. It sits over the pane beside the scroller, so it never scrolls with the rows.
import type { VirtualItem } from '@tanstack/react-virtual';
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type RefObject } from 'react';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { heldStart, windowSize, windowStart, type Turn } from './turnRail';
import './turn-rail.css';

/** A pane this narrow (a side chat split) keeps its whole width for reading. */
const NARROW = 440;
/** Below this the smallest rail (12 ticks and two arrows) does not fit. */
const SHORT = 120;
/** Milliseconds a jump's rows take to be measured and placed. */
const SETTLE = 500;

interface Props {
  t: T;
  turns: Turn[];
  scroller: RefObject<HTMLDivElement | null>;
  /** The list's row positions, read when the rail needs them. */
  measured: () => VirtualItem[];
  /** The list's height: rows were added or re-measured. */
  total: number;
  /** History older than the loaded turns exists. */
  more: boolean;
  older: () => void;
  onJump: (turn: Turn) => void;
}

export function TurnRail({ t, turns, scroller, measured, total, more, older, onJump }: Props) {
  const [pane, setPane] = useState({ width: 0, height: 0, top: 0 });
  const [activeKey, setActive] = useState<number | null>(null);
  const [preview, setPreview] = useState<number | null>(null);
  // The first drawn turn while the pointer is over the rail or a tick has keyboard focus: a jump must not slide the
  // ticks under either. A key, not an index, because older history loads in front of it.
  const [held, setHeld] = useState<number | null>(null);
  const card = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const id = useId();
  // The turn last jumped to stays the active one while it is in view: near the end of the transcript it cannot reach
  // the top, and the position alone would name a later turn. The user's own scrolling lets it go, and so does a new
  // turn (`last` was the newest at the jump) while the view is at the end. `start` is where the turn's row lay.
  const pin = useRef<{ key: number; at: number; last: number; start?: number } | null>(null);
  const now = useRef({ turns, measured });
  now.current = { turns, measured };

  const track = useCallback(() => {
    const el = scroller.current;
    const { turns, measured } = now.current;
    if (!el || !turns.length) return;
    const rows = measured();
    const jumped = pin.current;
    const held = turns.find((x) => x.key === jumped?.key);
    const row = held && rows[held.index];
    const atEnd = el.scrollHeight - el.scrollTop - el.clientHeight < 8;
    if (jumped && row && !(atEnd && jumped.last !== turns[turns.length - 1].key)) {
      // While a jump settles, rows above are measured and the target can be out of view for a moment: a quick second
      // press of an arrow then counted from a neighbour and skipped a turn. An older page moves it the same way, long
      // after the jump, so every move of the row starts the wait again (the scroll position catches up later).
      if (row.start !== jumped.start) {
        jumped.start = row.start;
        jumped.at = performance.now();
      }
      if (performance.now() - jumped.at < SETTLE || (row.end > el.scrollTop && row.start < el.scrollTop + el.clientHeight)) return setActive(held.key);
    }
    pin.current = null;
    let i = turns.length - 1;
    if (!atEnd) {
      const line = el.scrollTop < 8 ? 0 : el.scrollTop + Math.min(120, el.clientHeight / 3);
      i = Math.max(0, turns.findLastIndex((x) => (rows[x.index]?.start ?? Infinity) <= line));
    }
    setActive(turns[i].key);
  }, [scroller]);

  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    let sized = 0;
    let scrolled = 0;
    // Both read and set a frame later: a layout read inside the observer makes WebKit report a ResizeObserver loop.
    const ro = new ResizeObserver(() => {
      cancelAnimationFrame(sized);
      sized = requestAnimationFrame(() => setPane({ width: el.offsetWidth, height: el.offsetHeight, top: el.offsetTop }));
    });
    ro.observe(el);
    const onScroll = () => {
      scrolled ||= requestAnimationFrame(() => {
        scrolled = 0;
        track();
      });
    };
    const letGo = () => (pin.current = null);
    const inputs = ['wheel', 'touchstart', 'pointerdown', 'keydown'] as const;
    el.addEventListener('scroll', onScroll, { passive: true });
    for (const type of inputs) el.addEventListener(type, letGo, { passive: true });
    return () => {
      ro.disconnect();
      cancelAnimationFrame(sized);
      cancelAnimationFrame(scrolled);
      el.removeEventListener('scroll', onScroll);
      for (const type of inputs) el.removeEventListener(type, letGo);
    };
  }, [scroller, track]);
  useEffect(track, [turns, total, pane, track]);

  useEffect(() => {
    if (preview === null) return;
    const close = (e: globalThis.KeyboardEvent) => e.key === 'Escape' && setPreview(null);
    window.addEventListener('keydown', close, true);
    return () => window.removeEventListener('keydown', close, true);
  }, [preview]);

  const found = turns.findIndex((x) => x.key === activeKey);
  const at = found < 0 ? turns.length - 1 : found;
  const size = windowSize(pane.height);
  const kept = turns.findIndex((x) => x.key === held);
  const start = kept < 0 ? windowStart(turns.length, size, at) : Math.max(0, Math.min(kept, turns.length - size));
  const drawn = turns.slice(start, start + size);
  const hovered = drawn.findIndex((x) => x.key === preview);
  // The one tick that takes Tab: the active one, or the first drawn one while a held slice does not hold it.
  const stop = drawn[at - start] ? at - start : 0;
  const shown = turns.length >= 2 && pane.width > NARROW && pane.height >= SHORT;

  // A rail that goes away sends no leave or blur event.
  useEffect(() => {
    if (!shown) setHeld(null);
  }, [shown]);

  // Beside its tick, and held inside the pane at both ends.
  useLayoutEffect(() => {
    const el = card.current;
    const tick = list.current?.children[hovered];
    const chat = el?.parentElement;
    if (!el || !tick || !chat) return;
    const top = tick.getBoundingClientRect().top - chat.getBoundingClientRect().top - 26;
    el.style.top = `${Math.max(8, Math.min(top, chat.clientHeight - el.offsetHeight - 8))}px`;
  });

  if (!shown) return null;
  const go = (turn: Turn) => {
    pin.current = { key: turn.key, at: performance.now(), last: turns[turns.length - 1].key };
    setActive(turn.key);
    onJump(turn);
  };
  const step = (by: 1 | -1) => {
    const to = turns[at + by];
    if (to) {
      if (held !== null) setHeld(turns[heldStart(turns.length, size, start, at, at + by)].key);
      go(to);
    } else if (by < 0 && more) older();
  };
  const hold = () => setHeld((key) => key ?? drawn[0].key);
  const onKey = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') return;
    e.preventDefault();
    const next = e.key === 'ArrowUp' ? e.currentTarget.previousElementSibling : e.currentTarget.nextElementSibling;
    (next as HTMLElement | null)?.focus();
  };
  const arrow = (by: 1 | -1) => {
    const label = t(by < 0 ? 'turnRail.previous' : 'turnRail.next');
    return (
      <button type="button" className="trarrow" data-by={by} aria-label={label} title={label} disabled={by < 0 ? at === 0 && !more : at === turns.length - 1} onClick={() => step(by)}>
        <Icon name="chevron-down" size={12} />
      </button>
    );
  };
  const peek = hovered < 0 ? null : drawn[hovered];
  return (
    <>
      <nav
        className="trail"
        aria-label={t('turnRail.nav')}
        style={{ top: pane.top + pane.height / 2 }}
        onMouseEnter={hold}
        onMouseLeave={(e) => !e.currentTarget.querySelector('.trtick:focus-visible') && setHeld(null)}
        // A tick the mouse clicked keeps focus in Chromium: only keyboard focus may hold the slice.
        onFocus={(e) => e.target.matches('.trtick:focus-visible') && hold()}
        onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && !e.currentTarget.matches(':hover') && setHeld(null)}
      >
        {arrow(-1)}
        <div className="trticks" ref={list} onMouseLeave={() => setPreview(null)}>
          {drawn.map((turn, i) => (
            <button
              key={turn.key}
              type="button"
              className="trtick"
              data-key={turn.key}
              data-active={start + i === at ? '' : undefined}
              data-you={turn.needsYou ? '' : undefined}
              data-near={hovered >= 0 && Math.abs(i - hovered) <= 2 ? Math.abs(i - hovered) : undefined}
              tabIndex={i === stop ? 0 : -1}
              aria-label={t('turnRail.turn', { n: start + i + 1 })}
              aria-describedby={turn.key === preview ? id : undefined}
              onMouseEnter={() => setPreview(turn.key)}
              onFocus={() => setPreview(turn.key)}
              onBlur={() => setPreview(null)}
              onKeyDown={onKey}
              onClick={() => go(turn)}
            >
              <span />
            </button>
          ))}
        </div>
        {arrow(1)}
      </nav>
      {peek && (
        <div className="trpop glass" role="tooltip" id={id} ref={card}>
          <div className="trq">{peek.prompt || t('turnRail.image')}</div>
          {peek.reply && <div className="tra">{peek.reply}</div>}
        </div>
      )}
    </>
  );
}
