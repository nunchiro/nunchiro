// Thin connector lines and card/stage highlight for related cards on hover, keyboard focus, or open detail.
import { useEffect, useLayoutEffect, useMemo, useState, type FocusEvent as ReactFocusEvent, type PointerEvent as ReactPointerEvent, type RefObject } from 'react';
import { composing } from '../keys';
import { keyOf, type Card } from './model';
import { counts, type Placement } from './road';
import type { Bucket } from './watch';

export type RelTone = 'attention' | 'working' | 'muted';
export interface RelEdge {
  from: string;
  to: string;
  project: string | null;
  tone: RelTone;
}

const EMPTY_SET: ReadonlySet<string> = new Set();
const EMPTY_EDGES: readonly RelEdge[] = [];

/** Tracks the hovered, focused or open card and derives its active relation edges, dimmed state and highlighted stages inside one project. */
export function useRoadRelations({
  root,
  positions,
  cards,
  bucketOf,
  detail,
  disabled,
}: {
  root: RefObject<HTMLElement | null>;
  positions: ReadonlyMap<Card, Placement> | null;
  cards: readonly Card[];
  bucketOf: (c: Card) => Bucket;
  detail: string | null;
  disabled: boolean;
}) {
  const [hover, setHover] = useState<string | null>(null);
  const [focus, setFocus] = useState<string | null>(null);

  useEffect(() => {
    if (disabled) (setHover(null), setFocus(null));
  }, [disabled]);

  const index = useMemo(() => {
    if (!positions) return null;
    const placeByKey = new Map<string, Placement>();
    const bucketByKey = new Map<string, Bucket>();
    const projectByKey = new Map<string, string | null>();
    const seen = new Set<string>();
    const all: { from: string; to: string; project: string | null }[] = [];
    for (const c of cards) projectByKey.set(keyOf(c), c.project);
    for (const [card, place] of positions) {
      const k = keyOf(card);
      placeByKey.set(k, place);
      bucketByKey.set(k, place.bucket);
      projectByKey.set(k, card.project);
    }
    for (const [card, place] of positions) {
      const to = keyOf(card);
      const proj = card.project;
      for (const r of place.first.filter(counts(place))) {
        if (!r.card || projectByKey.get(r.card) !== proj) continue;
        if (!bucketByKey.has(r.card)) bucketByKey.set(r.card, r.bucket);
        const edgeKey = `${r.card}\0${to}`;
        if (seen.has(edgeKey)) continue;
        seen.add(edgeKey);
        all.push({ from: r.card, to, project: proj });
      }
    }
    const yours = (key: string, trail = new Set<string>()): boolean => {
      if (trail.has(key)) return false;
      trail.add(key);
      if (bucketByKey.get(key) === 'attention') return true;
      const p = placeByKey.get(key);
      return !!p && p.first.some((r) => counts(p)(r) && r.card != null && yours(r.card, trail));
    };
    return { placeByKey, bucketByKey, projectByKey, all, yours };
  }, [positions, cards, bucketOf]);

  const activeKey = disabled || !index ? null : (hover ?? focus ?? detail);

  const derived = useMemo(() => {
    if (!index || !activeKey || !index.placeByKey.has(activeKey)) return { dim: false, project: null as string | null, peers: EMPTY_SET, stages: EMPTY_SET, edges: EMPTY_EDGES };
    const activeProject = index.projectByKey.get(activeKey) ?? null;
    const hit = index.all.filter((e) => e.project === activeProject && (e.from === activeKey || e.to === activeKey));
    if (!hit.length) return { dim: false, project: null as string | null, peers: EMPTY_SET, stages: EMPTY_SET, edges: EMPTY_EDGES };
    const peers = new Set<string>();
    const stages = new Set<string>();
    const addStage = (k: string) => {
      const name = index.placeByKey.get(k)?.stage.name;
      if (name) stages.add(name);
    };
    addStage(activeKey);
    const edges: RelEdge[] = hit.map((e) => {
      const other = e.from === activeKey ? e.to : e.from;
      peers.add(other);
      addStage(other);
      const tone: RelTone = index.yours(e.from) ? 'attention' : index.bucketByKey.get(e.from) === 'working' ? 'working' : 'muted';
      return { ...e, tone };
    });
    return { dim: true, project: activeProject, peers, stages, edges };
  }, [index, activeKey]);

  useEffect(() => {
    if (!focus || detail || !derived.edges.length) return;
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || composing(e) || e.defaultPrevented) return;
      const board = root.current;
      if (!board || board.querySelector('.road-add, .road-panel')) return;
      if (document.querySelector('[role="menu"], [role="alertdialog"], dialog[open]')) return;
      if ([...document.querySelectorAll('[role="dialog"]')].some((d) => !d.contains(board))) return;
      e.preventDefault();
      e.stopPropagation();
      setHover(null);
      setFocus(null);
    };
    window.addEventListener('keydown', esc);
    return () => window.removeEventListener('keydown', esc);
  }, [root, focus, detail, derived.edges.length]);

  const keyFrom = (target: EventTarget | null) => {
    const el = target as HTMLElement | null;
    return el?.closest<HTMLElement>('[data-card]')?.dataset.card ?? el?.closest<HTMLElement>('.road-card')?.querySelector<HTMLElement>('[data-card]')?.dataset.card ?? null;
  };

  return {
    dim: derived.dim,
    project: derived.project,
    stages: derived.stages,
    edges: derived.edges,
    relOf: (key: string): 'self' | 'peer' | 'other' | undefined => {
      if (!derived.dim || !index) return undefined;
      if (derived.project && index.projectByKey.get(key) !== derived.project) return 'other';
      return key === activeKey ? 'self' : derived.peers.has(key) ? 'peer' : undefined;
    },
    onPointerOver: (e: ReactPointerEvent) => {
      if (!disabled && index) setHover(keyFrom(e.target));
    },
    onPointerLeave: () => setHover(null),
    onFocus: (e: ReactFocusEvent) => {
      if (!disabled && index) setFocus(keyFrom(e.target));
    },
    onBlur: (e: ReactFocusEvent) => {
      if (!e.currentTarget.contains(e.relatedTarget as Node)) setFocus(null);
    },
  };
}

interface Drawn {
  box: { left: number; top: number; width: number; height: number };
  lines: { key: string; d: string; x2: number; y2: number; tone: RelTone }[];
}

function cardHit(grid: HTMLElement, key: string, project: string | null): { el: HTMLElement; rect: DOMRect } | null {
  const esc = CSS.escape(key);
  const el = (project ? grid.querySelector<HTMLElement>(`.wcol[data-lane="${CSS.escape(`p:${project}`)}"] [data-card="${esc}"]`) : null) ?? grid.querySelector<HTMLElement>(`[data-card="${esc}"]`);
  const box = el?.closest<HTMLElement>('.road-card') ?? el;
  return box ? { el: box, rect: box.getBoundingClientRect() } : null;
}

/** SVG overlay over `.wcols` drawing curved lines between the hovered, focused or open card and its visible relations. */
export function RoadLines({ gridRef, edges, layoutKey }: { gridRef: RefObject<HTMLDivElement | null>; edges: readonly RelEdge[]; layoutKey: string }) {
  const [drawn, setDrawn] = useState<Drawn | null>(null);

  useLayoutEffect(() => {
    const grid = gridRef.current;
    const split = grid?.parentElement;
    if (!grid || !split || !edges.length) {
      setDrawn(null);
      return;
    }
    const measure = () => {
      const gr = grid.getBoundingClientRect();
      const sr = split.getBoundingClientRect();
      if (!gr.width || !gr.height) return setDrawn(null);
      const yOf = (el: HTMLElement, r: DOMRect) => {
        const col = el.closest<HTMLElement>('.wcol')?.getBoundingClientRect();
        const raw = r.top + Math.min(r.height / 2, 30);
        const clamped = col ? Math.max(col.top + 4, Math.min(col.bottom - 4, raw)) : raw;
        return Math.max(4, Math.min(gr.height - 4, clamped - gr.top));
      };
      const lines: Drawn['lines'] = [];
      for (const e of edges) {
        const a = cardHit(grid, e.from, e.project);
        const c = cardHit(grid, e.to, e.project);
        if (!a || !c) continue;
        const y1 = yOf(a.el, a.rect);
        const y2 = yOf(c.el, c.rect);
        let x1: number, x2: number, d: string;
        if (Math.abs(a.rect.left - c.rect.left) < 20) {
          x1 = a.rect.left - gr.left;
          x2 = c.rect.left - gr.left;
          d = `M${x1} ${y1}C${x1 - 17} ${y1} ${x2 - 17} ${y2} ${x2} ${y2}`;
        } else {
          const right = a.rect.left < c.rect.left;
          x1 = (right ? a.rect.right : a.rect.left) - gr.left;
          x2 = (right ? c.rect.left : c.rect.right) - gr.left;
          const m = right ? Math.max(14, (x2 - x1) / 2) : -Math.max(14, (x1 - x2) / 2);
          d = `M${x1} ${y1}C${x1 + m} ${y1} ${x2 - m} ${y2} ${x2} ${y2}`;
        }
        lines.push({ key: `${e.from}\0${e.to}`, d, x2, y2, tone: e.tone });
      }
      setDrawn(lines.length ? { box: { left: gr.left - sr.left, top: gr.top - sr.top, width: gr.width, height: gr.height }, lines } : null);
    };
    measure();
    grid.addEventListener('scroll', measure, { passive: true, capture: true });
    window.addEventListener('resize', measure);
    const ro = typeof ResizeObserver === 'function' ? new ResizeObserver(measure) : null;
    ro?.observe(grid);
    ro?.observe(split);
    // Folding removes grid cells without necessarily resizing the scrolling viewport.
    const rows = new MutationObserver(measure);
    rows.observe(grid, { childList: true });
    return () => {
      rows.disconnect();
      grid.removeEventListener('scroll', measure, { capture: true });
      window.removeEventListener('resize', measure);
      ro?.disconnect();
    };
  }, [gridRef, edges, layoutKey]);

  if (!drawn) return null;
  return (
    <svg className="road-lines" aria-hidden="true" style={drawn.box}>
      {drawn.lines.map((l) => (
        <g key={l.key} data-tone={l.tone}>
          <path d={l.d} />
          <circle cx={l.x2} cy={l.y2} r="3.5" />
        </g>
      ))}
    </svg>
  );
}
