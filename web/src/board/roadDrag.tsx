// Roadmap card placement helpers (shared by PlaceButtons and drag) and native pointer drag for the roadmap watch view.
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent, type RefObject } from 'react';
import type { T } from './Board';
import { composing } from '../keys';
import { keyOf, type Card } from './model';
import { planId, type Placement, type Stage } from './road';
import type { Road } from './useRoad';
import { bucketWord } from './WatchGrid';
import type { Bucket } from './watch';
import './drag.css';

const DRAG_THRESHOLD_PX = 4;
const STRIP_ATTRS = ['id', 'tabindex', 'role', 'data-card', 'data-road-id', 'data-stage', 'data-deferred', 'data-menu', 'data-menu-arg', 'data-menu-session', 'aria-expanded', 'aria-label', 'aria-controls'];
const SKIP_DOWN = '.road-rel, .wsub, .wpr, a, input, select, textarea, [contenteditable]';

/** Builds the core road command and Undo label for placing or linking a card. Shared by PlaceButtons and drag. */
export function moveStep(
  t: T,
  id: string,
  title: string,
  place: Placement | undefined,
  stage: string,
  before: string[],
  resume = false,
): { step: string[]; label: string } {
  if (!place) return { step: ['link', id, stage], label: t('board.road.placed', { title, stage }) };
  const body = resume ? { stage, before, former: { by: 'user', not_now: null } } : { stage, before };
  const label = resume
    ? t('board.road.resumed.done', { title })
    : stage === place.stage.name
      ? t('board.road.moved.here', { title })
      : t('board.road.moved', { title, stage });
  return { step: ['place', id, JSON.stringify(body)], label };
}

export const deferStep = (t: T, id: string, title: string, reason: string) => ({
  step: ['defer', id, reason],
  label: t('board.road.deferred.done', { title }),
});

export const resumeStep = (t: T, id: string, title: string) => ({
  step: ['resume', id],
  label: t('board.road.resumed.done', { title }),
});

export type RoadDrop =
  | { kind: 'stage'; project: string; stage: string }
  | { kind: 'order'; project: string; stage: string; anchor: string; side: 'before' | 'after' }
  | { kind: 'end'; project: string; stage: string }
  | { kind: 'defer' }
  | { kind: 'otherProject' }
  | { kind: 'refuse'; bucket: Bucket }
  | { kind: 'stageOnly' };

export type DragRoad = {
  saving: boolean;
  stages: Stage[];
  stage?: Stage;
  place: Road['place'];
  notify: (notice: string) => void;
};

interface DragItem {
  key: string;
  project: string;
  id: string;
  title: string;
  place?: Placement;
  bucket: Bucket;
  failed: boolean;
}

const deferrable = (place: Placement | undefined, failed: boolean) =>
  !!place && !place.deferred && (place.bucket === 'next' || (place.bucket === 'attention' && !failed));

interface DragState extends DragItem {
  pointerId: number;
  srcEl: HTMLElement | null;
  x0: number;
  y0: number;
  x: number;
  y: number;
  offsetX: number;
  offsetY: number;
  width: number;
  height: number;
  preview: DocumentFragment | null;
  on: boolean;
  target: RoadDrop | null;
}

function sameDrop(a: RoadDrop | null, b: RoadDrop | null): boolean {
  if (a === b) return true;
  if (!a || !b || a.kind !== b.kind) return false;
  if (a.kind === 'stage' && b.kind === 'stage') return a.project === b.project && a.stage === b.stage;
  if (a.kind === 'end' && b.kind === 'end') return a.project === b.project && a.stage === b.stage;
  if (a.kind === 'refuse' && b.kind === 'refuse') return a.bucket === b.bucket;
  if (a.kind === 'order' && b.kind === 'order') return a.project === b.project && a.stage === b.stage && a.anchor === b.anchor && a.side === b.side;
  return true;
}

function samePosition(stages: Stage[], id: string, place: Placement | undefined, stage: string, before: string[]): boolean {
  if (!place || place.stage.name !== stage) return false;
  const ids = stages.find((s) => s.name === stage)?.cards.map((e) => e.card.id) ?? [];
  const cur = ids.indexOf(id);
  if (cur < 0) return false;
  const without = ids.filter((x) => x !== id);
  const next = before.length ? without.indexOf(before[0]) : without.length;
  return next === cur;
}

function clonePreview(srcEl: HTMLElement): DocumentFragment {
  const frag = document.createDocumentFragment();
  for (const node of srcEl.childNodes) {
    const copy = node.cloneNode(true);
    if (copy instanceof Element) {
      for (const el of [copy, ...copy.querySelectorAll('*')]) {
        for (const attr of STRIP_ATTRS) el.removeAttribute(attr);
        if (el instanceof HTMLButtonElement || el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement) {
          el.disabled = true;
        }
        el.removeAttribute('href');
        el.removeAttribute('contenteditable');
      }
    }
    frag.appendChild(copy);
  }
  return frag;
}

function applyGhostPos(el: HTMLElement, d: DragState) {
  // Leave the highlighted stage or Not now button visible under the pointer.
  const overButton = d.target?.kind === 'stage' || d.target?.kind === 'defer';
  const gap = 32;
  const beside = d.y + gap + d.height <= window.innerHeight ? d.y + gap : d.y - gap - d.height;
  el.style.setProperty('--drag-x', `${Math.max(0, Math.min(d.x - d.offsetX, window.innerWidth - d.width))}px`);
  el.style.setProperty('--drag-y', `${overButton ? beside : d.y - d.offsetY}px`);
}

function laneProject(el: HTMLElement | null): string | null {
  const col = el?.closest<HTMLElement>('.wcol[data-lane], .wlane[data-project]');
  if (!col) return null;
  if (col.dataset.project) return col.dataset.project;
  const lane = col.dataset.lane;
  return lane?.startsWith('p:') ? lane.slice(2) : lane?.startsWith('peer:') ? lane : null;
}

function hitAt(root: HTMLElement, x: number, y: number, d: DragItem, road: DragRoad): RoadDrop | null {
  const el = document.elementFromPoint(x, y) as HTMLElement | null;
  if (!el || !root.contains(el)) return null;
  const stop = el.closest<HTMLElement>('.road-stop[data-stage], .road-safety[data-stage]');
  if (stop) return { kind: 'stage', project: d.project, stage: stop.dataset.stage! };
  const laneStop = el.closest<HTMLElement>('.road-lane-stops button[data-stage]');
  if (laneStop && root.contains(laneStop)) {
    return laneStop.dataset.project === d.project ? { kind: 'stage', project: d.project, stage: laneStop.dataset.stage! } : { kind: 'otherProject' };
  }
  const overProject = laneProject(el);
  if (overProject && overProject !== d.project) return { kind: 'otherProject' };
  if (el.closest('.road-deferred, .road-drop-defer, .road-divider, .road-card[data-deferred="true"]')) return { kind: 'defer' };
  const col = el.closest<HTMLElement>('.wcol[data-bucket]:not([data-archive-cell])');
  if (!col || !root.contains(col)) return null;
  const bucket = col.dataset.bucket as Bucket;
  if (bucket !== 'next') return { kind: 'refuse', bucket };
  const cardEl = el.closest<HTMLElement>('.road-card[data-road-id]');
  if (cardEl && cardEl.dataset.roadId === d.id) return null;
  if (cardEl && !cardEl.dataset.deferred && cardEl.dataset.stage) {
    if (!d.place) return { kind: 'end', project: d.project, stage: cardEl.dataset.stage };
    const r = cardEl.getBoundingClientRect();
    return { kind: 'order', project: d.project, stage: cardEl.dataset.stage, anchor: cardEl.dataset.roadId!, side: y < r.top + r.height / 2 ? 'before' : 'after' };
  }
  const stage = road.stage?.name ?? d.place?.stage.name;
  return stage ? { kind: 'end', project: d.project, stage } : { kind: 'stageOnly' };
}

// The browser can deliver the release click outside the grid. Escape and a busy
// road can also end the drag before the user releases the button.
function suppressReleaseClick(pointerId: number, released: boolean) {
  const controller = new AbortController();
  const options = { capture: true, signal: controller.signal };
  const clear = () => controller.abort();
  const onRelease = () => {
    window.addEventListener('click', (event) => {
      if (!event.detail || ('pointerId' in event && event.pointerId !== pointerId)) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      clear();
    }, options);
    requestAnimationFrame(clear);
  };
  window.addEventListener('pointerdown', clear, options);
  if (released) onRelease();
  else {
    window.addEventListener('pointerup', (event) => {
      if (event.pointerId === pointerId) onRelease();
    }, options);
    window.addEventListener('pointercancel', clear, options);
    window.addEventListener('blur', clear, options);
  }
  return clear;
}

export function useRoadDrag({
  root,
  roadFor,
  project,
  cards,
  positions,
  bucketOf,
  isFailed,
  t,
}: {
  root: RefObject<HTMLElement | null>;
  roadFor: (project: string) => DragRoad | null;
  project: string | null;
  cards: readonly Card[];
  positions: ReadonlyMap<Card, Placement> | null;
  bucketOf: (c: Card) => Bucket;
  isFailed?: (c: Card) => boolean;
  t: T;
}) {
  const [drag, setDrag] = useState<DragState | null>(null);
  const dragRef = useRef<DragState | null>(null);
  const ghostEl = useRef<HTMLDivElement | null>(null);
  const detachRef = useRef<(() => void) | null>(null);
  const clearClick = useRef<(() => void) | null>(null);
  const env = useRef({ roadFor, isFailed, t });
  env.current = { roadFor, isFailed, t };

  const set = (next: DragState | null) => {
    dragRef.current = next;
    setDrag(next);
  };
  const stop = () => {
    detachRef.current?.();
    detachRef.current = null;
    set(null);
  };
  const cancel = () => {
    const d = dragRef.current;
    if (d?.on) clearClick.current = suppressReleaseClick(d.pointerId, false);
    stop();
  };
  // Register before panels open. Escape belongs to the active drag first.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || !dragRef.current?.on || composing(e)) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      cancel();
    };
    window.addEventListener('keydown', onKey, true);
    return () => {
      window.removeEventListener('keydown', onKey, true);
      clearClick.current?.();
      detachRef.current?.();
    };
  }, []);
  const commit = (d: DragState, target: RoadDrop) => {
    const { roadFor: getRoad, t: tr } = env.current;
    const r = getRoad(d.project);
    if (!r) return;
    if (target.kind === 'otherProject') {
      r.notify(tr('board.road.drag.sameProject'));
      return;
    }
    if (target.kind === 'refuse') {
      r.notify(tr('board.road.drag.follows', { bucket: bucketWord(tr, target.bucket) }));
      return;
    }
    if (target.kind === 'stageOnly') {
      r.notify(tr('board.road.drag.stageOnly'));
      return;
    }
    if (target.kind === 'defer') {
      if (d.place?.deferred) return;
      if (!deferrable(d.place, d.failed)) {
        r.notify(tr('board.road.drag.noDefer', { bucket: bucketWord(tr, 'next'), attention: bucketWord(tr, 'attention') }));
        return;
      }
      const { step, label } = deferStep(tr, d.id, d.title, tr('board.road.back.ask'));
      void r.place(d.id, step, label);
      return;
    }
    if (target.kind === 'stage') {
      if (d.place?.stage.name === target.stage) return;
      const { step, label } = moveStep(tr, d.id, d.title, d.place, target.stage, []);
      void r.place(d.id, step, label);
      return;
    }
    const resume = !!d.place?.deferred;
    if (target.kind === 'end') {
      if (!resume && samePosition(r.stages, d.id, d.place, target.stage, [])) return;
      const { step, label } = moveStep(tr, d.id, d.title, d.place, target.stage, [], resume);
      void r.place(d.id, step, label);
      return;
    }
    const stageObj = r.stages.find((s) => s.name === target.stage);
    if (!stageObj) return;
    const others = stageObj.cards.map((e) => e.card.id).filter((id) => id !== d.id);
    const at = others.indexOf(target.anchor);
    if (at < 0) return;
    const before = others.slice(target.side === 'before' ? at : at + 1);
    if (!resume && samePosition(r.stages, d.id, d.place, target.stage, before)) return;
    const { step, label } = moveStep(tr, d.id, d.title, d.place, target.stage, before, resume);
    void r.place(d.id, step, label);
  };
  const move = (e: PointerEvent) => {
    const d = dragRef.current;
    if (!d || e.pointerId !== d.pointerId || !root.current) return;
    if (e.buttons === 0) return cancel();
    const r = env.current.roadFor(d.project);
    if (!r) return cancel();
    const on = d.on || Math.hypot(e.clientX - d.x0, e.clientY - d.y0) > DRAG_THRESHOLD_PX;
    if (on && r.saving) {
      clearClick.current = suppressReleaseClick(d.pointerId, false);
      stop();
      r.notify(env.current.t('board.road.busy'));
      return;
    }
    const target = on ? hitAt(root.current, e.clientX, e.clientY, d, r) : null;
    let preview = d.preview;
    if (on && !preview && d.srcEl) preview = clonePreview(d.srcEl);
    const next: DragState = { ...d, on, preview, srcEl: on ? null : d.srcEl, x: e.clientX, y: e.clientY, target };
    dragRef.current = next;
    if (ghostEl.current && on) applyGhostPos(ghostEl.current, next);
    if (on !== d.on || !sameDrop(d.target, target)) set(next);
  };
  const up = (e: PointerEvent) => {
    const d = dragRef.current;
    if (!d || e.pointerId !== d.pointerId) return;
    const rootEl = root.current;
    const r = env.current.roadFor(d.project);
    const target = d.on && rootEl && r ? hitAt(rootEl, e.clientX, e.clientY, d, r) : null;
    stop();
    if (!d.on) return;
    clearClick.current = suppressReleaseClick(e.pointerId, true);
    if (r?.saving) {
      r.notify(env.current.t('board.road.busy'));
      return;
    }
    if (target) commit(d, target);
  };

  const attachGhost = (el: HTMLDivElement | null) => {
    ghostEl.current = el;
    const d = dragRef.current;
    if (!el || !d?.on || !d.preview) return;
    applyGhostPos(el, d);
    const box = el.firstElementChild;
    if (box && !box.hasChildNodes()) box.appendChild(d.preview.cloneNode(true));
  };

  const onPointerDown = (e: ReactPointerEvent) => {
    if (dragRef.current) return;
    if (e.button !== 0 || !positions) return;
    const raw = e.target as HTMLElement | null;
    if (!raw || raw.closest(SKIP_DOWN)) return;
    const cardEl = raw.closest<HTMLElement>('[data-card]') ?? raw.closest<HTMLElement>('.road-card')?.querySelector<HTMLElement>('[data-card]') ?? null;
    if (!cardEl?.dataset.card) return;
    const key = cardEl.dataset.card;
    const card = cards.find((c) => keyOf(c) === key);
    if (!card) return;
    const cardProject = project ?? card.project;
    if (!cardProject) return;
    const ownerRoad = env.current.roadFor(cardProject);
    if (!ownerRoad || !ownerRoad.stages.length) return;
    const place = positions.get(card);
    const bucket = place?.bucket ?? bucketOf(card);
    if (bucket === 'done') return;
    const live = card.created != null && card.project === cardProject && (card.source === 'item' || card.task);
    const id = place?.entry.card.id ?? (live ? planId(card) : null);
    if (!id) return;
    const srcEl = cardEl.closest<HTMLElement>('.road-card') ?? cardEl;
    const rect = srcEl.getBoundingClientRect();
    set({
      pointerId: e.pointerId,
      key,
      project: cardProject,
      id,
      title: card.title,
      place,
      bucket,
      failed: !!env.current.isFailed?.(card),
      srcEl,
      x0: e.clientX,
      y0: e.clientY,
      x: e.clientX,
      y: e.clientY,
      offsetX: e.clientX - rect.left,
      offsetY: e.clientY - rect.top,
      width: Math.max(1, Math.round(rect.width)),
      height: Math.max(36, Math.round(rect.height)),
      preview: null,
      on: false,
      target: null,
    });
    const onCancel = (event: PointerEvent) => {
      if (event.pointerId === dragRef.current?.pointerId) stop();
    };
    const onVisibility = () => {
      if (document.hidden) stop();
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', onCancel);
    window.addEventListener('blur', stop);
    document.addEventListener('visibilitychange', onVisibility);
    detachRef.current = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', onCancel);
      window.removeEventListener('blur', stop);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  };

  const active = drag?.on ? drag : null;
  const target = active?.target ?? null;

  return {
    active: !!active,
    draggingId: active?.id ?? null,
    draggingProject: active?.project ?? null,
    canDefer: !!(active && deferrable(active.place, active.failed)),
    target,
    onPointerDown,
    layer: active ? (
      <div className="bdrag" aria-hidden="true" inert>
        <div ref={attachGhost} className="bghost" style={{ width: active.width }}>
          <div className="road-card road-drag-ghost" style={{ minHeight: active.height }} />
        </div>
      </div>
    ) : null,
  };
}

export type RoadDrag = ReturnType<typeof useRoadDrag>;
