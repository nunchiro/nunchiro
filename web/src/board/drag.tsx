// Card drag with native pointer events (no drag library). BRD-2 adds a real-sized lifted card preview following the
// cursor, an open card-height drop-slot placeholder published to Columns, ~170ms ease-out FLIP landing (disabled under
// prefers-reduced-motion), and 64px horizontal edge auto-scroll over `.bcols`.
import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type PointerEvent as ReactPointerEvent,
  type RefObject,
} from 'react';
import { dropIndexForPointer, edgeScrollVelocity } from './drop';
import { keyOf, type Card } from './model';
import './drag.css';

const DRAG_THRESHOLD_PX = 4;
const LAND_DURATION_MS = 170;
const STRIP_ATTRS = ['id', 'tabindex', 'role', 'data-card', 'data-menu', 'data-menu-arg', 'data-menu-session', 'aria-expanded', 'aria-label', 'aria-controls'];
const INTERACTIVE_SEL = 'a, button, input, select, textarea, [contenteditable]';

export interface DropTarget {
  column: string;
  lane: string;
  index: number;
}

export interface ActiveDrag {
  root: HTMLElement;
  key: string;
  origin: { column: string; lane: string };
  target: DropTarget | null;
  height: number;
}

interface Drag {
  card: Card;
  cardEl: HTMLElement | null;
  x0: number;
  y0: number;
  x: number;
  y: number;
  offsetX: number;
  offsetY: number;
  width: number;
  height: number;
  done: boolean;
  origin: { column: string; lane: string };
  preview: DocumentFragment | null;
  on: boolean;
  target: DropTarget | null;
}

interface Landing {
  key: string;
  fromX: number;
  fromY: number;
  id: number;
}

let activeDrag: ActiveDrag | null = null;
const dragListeners = new Set<() => void>();

function sameTarget(a: DropTarget | null, b: DropTarget | null) {
  return a === b || (!!a && !!b && a.column === b.column && a.lane === b.lane && a.index === b.index);
}

function publishDrag(next: ActiveDrag | null) {
  if (
    activeDrag === next ||
    (activeDrag &&
      next &&
      activeDrag.root === next.root &&
      activeDrag.key === next.key &&
      activeDrag.height === next.height &&
      activeDrag.origin.column === next.origin.column &&
      activeDrag.origin.lane === next.origin.lane &&
      sameTarget(activeDrag.target, next.target))
  ) {
    return;
  }
  activeDrag = next;
  for (const listener of dragListeners) listener();
}

function subscribeDrag(listener: () => void) {
  dragListeners.add(listener);
  return () => dragListeners.delete(listener);
}

/** Subscribes `LaneGrid` to the active drag belonging to its own `.board` root. */
export function useActiveDrag(elRef: RefObject<HTMLElement | null>): ActiveDrag | null {
  const snap = useSyncExternalStore(subscribeDrag, () => activeDrag, () => null);
  return snap && elRef.current && snap.root.contains(elRef.current) ? snap : null;
}

function prefersReducedMotion(): boolean {
  return typeof window !== 'undefined' && typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

function sanitizeClone(root: Element) {
  for (const el of [root, ...root.querySelectorAll('*')]) {
    for (const attr of STRIP_ATTRS) el.removeAttribute(attr);
    if (el instanceof HTMLButtonElement || el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement) {
      el.disabled = true;
    }
    if (el.matches(INTERACTIVE_SEL)) {
      el.removeAttribute('href');
      el.removeAttribute('contenteditable');
      el.setAttribute('tabindex', '-1');
    }
  }
}

/** Clones the dragged card's rendered children into a non-interactive, aria-safe fragment for `.bghost`. */
function cloneCardPreview(cardEl: HTMLElement): DocumentFragment {
  const frag = document.createDocumentFragment();
  for (const node of cardEl.childNodes) {
    const copy = node.cloneNode(true);
    if (copy instanceof Element) sanitizeClone(copy);
    frag.appendChild(copy);
  }
  return frag;
}

function applyGhostPos(el: HTMLElement, d: Pick<Drag, 'x' | 'y' | 'offsetX' | 'offsetY'>) {
  el.style.setProperty('--drag-x', `${d.x - d.offsetX}px`);
  el.style.setProperty('--drag-y', `${d.y - d.offsetY}px`);
}

function measureDragStart(e: ReactPointerEvent, card: Card): Drag {
  const cardEl = (e.currentTarget as HTMLElement).closest<HTMLElement>('.bcard') ?? (e.currentTarget as HTMLElement);
  const rect = cardEl.getBoundingClientRect();
  const cell = cardEl.closest<HTMLElement>('.bcell[data-column]');
  return {
    card,
    cardEl,
    x0: e.clientX,
    y0: e.clientY,
    x: e.clientX,
    y: e.clientY,
    offsetX: e.clientX - rect.left,
    offsetY: e.clientY - rect.top,
    width: Math.max(1, Math.round(rect.width)),
    height: Math.max(36, Math.round(rect.height)),
    done: cardEl.hasAttribute('data-done'),
    origin: { column: cell?.dataset.column ?? card.column, lane: cell?.dataset.lane ?? '' },
    preview: null,
    on: false,
    target: null,
  };
}

function targetAt(root: HTMLElement, x: number, y: number, key: string, originLane: string): DropTarget | null {
  const col = document.elementFromPoint(x, y)?.closest<HTMLElement>('.bcell[data-column]:not([data-folded]):not([data-archive-cell])');
  if (!col || !root.contains(col) || !col.querySelector('.bcards')) return null;
  const column = col.dataset.column!;
  const lane = col.dataset.lane ?? '';
  // Board.tsx dropAt keeps a card in its own swimlane (cross-lane hovers land at the end of origin.lane).
  if (lane !== originLane) return { column, lane: originLane, index: Infinity };
  const boxes = [...col.querySelectorAll<HTMLElement>('[data-card]')]
    .filter((el) => el.dataset.card !== key && !el.closest('[data-drag-hidden="true"]'))
    .map((el) => el.getBoundingClientRect());
  const index = dropIndexForPointer(
    boxes.map((r) => r.top + r.height / 2),
    y,
  );
  return { column, lane, index };
}

function runLandingFlip(root: HTMLElement, landing: Landing): (() => void) | undefined {
  const cardEl = root.querySelector<HTMLElement>(`[data-card="${CSS.escape(landing.key)}"]`);
  const item = cardEl?.closest<HTMLElement>('li') ?? cardEl;
  if (!item) return undefined;
  const rect = item.getBoundingClientRect();
  item.style.transition = 'none';
  item.style.transform = `translate3d(${landing.fromX - rect.left}px, ${landing.fromY - rect.top}px, 0) scale(1.02)`;
  item.setAttribute('data-landing', 'true');
  // Commit initial transform before restoring the CSS transition so Chromium & WebKit animate reliably.
  void item.offsetHeight;
  item.style.transition = '';
  item.style.transform = 'translate3d(0, 0, 0) scale(1)';

  let done = false;
  const finish = () => {
    if (done) return;
    done = true;
    clearTimeout(timer);
    item.removeEventListener('transitionend', onEnd);
    item.removeAttribute('data-landing');
    item.style.transition = '';
    item.style.transform = '';
  };
  const onEnd = (ev: TransitionEvent) => {
    if (ev.target === item && ev.propertyName === 'transform') finish();
  };
  item.addEventListener('transitionend', onEnd);
  const timer = window.setTimeout(finish, LAND_DURATION_MS + 60);
  return finish;
}

/** Manages the rAF horizontal edge auto-scroll loop for `.bcols`, cancelling cleanly on stop or scroll boundary. */
function createEdgeScroller(root: RefObject<HTMLElement | null>, dragRef: RefObject<Drag | null>, onTarget: (d: Drag, t: DropTarget | null) => void) {
  let rafId: number | null = null;
  let lastTs: number | null = null;

  const stop = () => {
    if (rafId !== null) cancelAnimationFrame(rafId);
    rafId = null;
    lastTs = null;
  };

  const tick = (ts: number) => {
    rafId = null;
    const d = dragRef.current;
    const scroller = root.current?.querySelector<HTMLElement>('.bcols');
    if (!d?.on || !root.current || !scroller) return stop();
    const dt = lastTs === null ? 16 : Math.min(50, Math.max(0, ts - lastTs));
    lastTs = ts;
    const maxLeft = scroller.scrollWidth - scroller.clientWidth;
    const speed = edgeScrollVelocity(d.x, d.y, scroller.getBoundingClientRect(), scroller.scrollLeft, maxLeft);
    if (speed === 0) return stop();
    const prev = scroller.scrollLeft;
    scroller.scrollLeft = Math.max(0, Math.min(maxLeft, prev + (speed * dt) / 1000));
    if (scroller.scrollLeft === prev) return stop();
    const nextTarget = targetAt(root.current, d.x, d.y, keyOf(d.card), d.origin.lane);
    if (!sameTarget(d.target, nextTarget)) onTarget(d, nextTarget);
    rafId = requestAnimationFrame(tick);
  };

  const maybeStart = (d: Drag) => {
    if (rafId !== null || !d.on || !root.current) return;
    const scroller = root.current.querySelector<HTMLElement>('.bcols');
    if (!scroller) return;
    const maxLeft = scroller.scrollWidth - scroller.clientWidth;
    if (edgeScrollVelocity(d.x, d.y, scroller.getBoundingClientRect(), scroller.scrollLeft, maxLeft) !== 0) {
      lastTs = null;
      rafId = requestAnimationFrame(tick);
    }
  };

  return { maybeStart, stop };
}

interface DragSessionCtx {
  root: RefObject<HTMLElement | null>;
  dragRef: RefObject<Drag | null>;
  ghostEl: RefObject<HTMLDivElement | null>;
  moved: RefObject<boolean>;
  placeRef: RefObject<(card: Card, column: string, index: number, lane: string) => void>;
  set: (d: Drag | null) => void;
  onLand: (landing: Landing) => void;
  nextLandId: () => number;
}

/** Attaches window pointer/key listeners for an active drag session and returns their cleanup callback. */
function attachDragListeners(ctx: DragSessionCtx): () => void {
  const scroller = createEdgeScroller(ctx.root, ctx.dragRef, (d, target) => ctx.set({ ...d, target }));

  const cancel = () => {
    scroller.stop();
    if (ctx.dragRef.current?.on) ctx.moved.current = true;
    ctx.set(null);
  };

  const move = (e: PointerEvent) => {
    const d = ctx.dragRef.current;
    if (!d || !ctx.root.current) return;
    if (e.buttons === 0) return cancel();
    const on = d.on || Math.hypot(e.clientX - d.x0, e.clientY - d.y0) > DRAG_THRESHOLD_PX;
    const target = on ? targetAt(ctx.root.current, e.clientX, e.clientY, keyOf(d.card), d.origin.lane) : null;
    let preview = d.preview;
    if (on && !preview) {
      const srcEl = d.cardEl?.isConnected
        ? d.cardEl
        : ctx.root.current.querySelector<HTMLElement>(`[data-card="${CSS.escape(keyOf(d.card))}"]`) ?? d.cardEl;
      if (srcEl) preview = cloneCardPreview(srcEl);
    }
    const next: Drag = { ...d, on, preview, cardEl: on ? null : d.cardEl, x: e.clientX, y: e.clientY, target };
    ctx.dragRef.current = next;
    if (ctx.ghostEl.current && on) applyGhostPos(ctx.ghostEl.current, next);
    if (on !== d.on || !sameTarget(d.target, target)) ctx.set(next);
    scroller.maybeStart(next);
  };

  const up = (e: PointerEvent) => {
    scroller.stop();
    const d = ctx.dragRef.current;
    const rootEl = ctx.root.current;
    const t = d?.on && rootEl ? targetAt(rootEl, e.clientX, e.clientY, keyOf(d.card), d.origin.lane) : null;
    ctx.set(null);
    if (!d?.on || !rootEl) return;
    ctx.moved.current = true;
    if (!t) return;
    ctx.placeRef.current(d.card, t.column, t.index, t.lane);
    if (!prefersReducedMotion()) {
      ctx.onLand({ key: keyOf(d.card), fromX: e.clientX - d.offsetX, fromY: e.clientY - d.offsetY, id: ctx.nextLandId() });
    }
  };

  const key = (e: KeyboardEvent) => {
    if (e.key === 'Escape') (e.preventDefault(), cancel());
  };

  window.addEventListener('pointermove', move);
  window.addEventListener('pointerup', up);
  window.addEventListener('keydown', key);
  window.addEventListener('pointercancel', cancel);
  return () => {
    scroller.stop();
    publishDrag(null);
    window.removeEventListener('pointercancel', cancel);
    window.removeEventListener('pointermove', move);
    window.removeEventListener('pointerup', up);
    window.removeEventListener('keydown', key);
  };
}

export function useCardDrag(root: RefObject<HTMLElement | null>, place: (card: Card, column: string, index: number, lane: string) => void) {
  const [drag, setDrag] = useState<Drag | null>(null);
  const [landing, setLanding] = useState<Landing | null>(null);
  const moved = useRef(false);
  const placeRef = useRef(place);
  placeRef.current = place;

  const ref = useRef<Drag | null>(null);
  const ghostEl = useRef<HTMLDivElement | null>(null);
  const landSeq = useRef(0);
  const cancelLanding = useRef<(() => void) | null>(null);

  const set = (d: Drag | null) => {
    ref.current = d;
    setDrag(d);
    if (d?.on && root.current) {
      publishDrag({ root: root.current, key: keyOf(d.card), origin: d.origin, target: d.target, height: d.height });
    } else if (!d) {
      publishDrag(null);
    }
  };

  useLayoutEffect(() => {
    if (!landing || !root.current || prefersReducedMotion()) return;
    const stop = runLandingFlip(root.current, landing);
    cancelLanding.current = stop ?? null;
    return () => {
      cancelLanding.current = null;
      stop?.();
    };
  }, [landing, root]);

  useEffect(() => {
    if (!drag) return;
    return attachDragListeners({ root, dragRef: ref, ghostEl, moved, placeRef, set, onLand: setLanding, nextLandId: () => ++landSeq.current });
  }, [drag !== null, root]); // eslint-disable-line react-hooks/exhaustive-deps

  const attachGhost = (el: HTMLDivElement | null) => {
    ghostEl.current = el;
    const d = ref.current;
    if (!el || !d?.on || !d.preview) return;
    applyGhostPos(el, d);
    const card = el.firstElementChild;
    if (card && !card.hasChildNodes()) card.appendChild(d.preview.cloneNode(true));
  };

  return {
    key: drag?.on ? keyOf(drag.card) : null,
    start(e: ReactPointerEvent, card: Card) {
      if (e.button !== 0) return;
      cancelLanding.current?.();
      cancelLanding.current = null;
      moved.current = false;
      set(measureDragStart(e, card));
    },
    /** True once after a drag, so the release does not also open the card. */
    consumeClick() {
      const m = moved.current;
      moved.current = false;
      return m;
    },
    layer: drag?.on ? (
      <div className="bdrag" aria-hidden="true" inert>
        <div ref={attachGhost} className="bghost" style={{ width: drag.width }}>
          <div
            className="bcard"
            data-source={drag.card.source}
            data-done={drag.done || undefined}
            style={{ minHeight: drag.height }}
          />
        </div>
      </div>
    ) : null,
  };
}
