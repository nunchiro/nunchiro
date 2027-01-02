// A head's four state icons (docs/design/tree-and-permissions.md), the marks of the rows: working, needs you, failed, done,
// in that order. Each counts every seat of the project, the children the sidebar hides included, so a child that waits or
// fails always reaches its head. 0 draws nothing, 1 the icon, 2 or more the icon and its number. One working, waiting or
// failed item jumps to its session; more, and any done item, open a popover in the shared row grammar.
import { useEffect, useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { sessionName } from '../sessionNames';
import { useTeamNow } from '../lead/lead';
import { leadName } from './leadName';
import type { Decision, Session } from '../types';
import { asks, waitingItems } from './decisions';
import { BAR_TONES, barOrder, barTone, sessionSlot, type BarTone } from './marks';
import { Provider, RowSlot, StatusMark } from './RowIcon';
import type { T } from './state';

const WORD: Record<BarTone, 'treeView.bar.work' | 'treeView.bar.need' | 'treeView.bar.fail' | 'treeView.bar.done'> = { work: 'treeView.bar.work', need: 'treeView.bar.need', fail: 'treeView.bar.fail', done: 'treeView.bar.done' };

export interface HeadBarsProps {
  /** Every seat of the block, hidden children included. */
  sessions: Session[];
  /** Finished sessions of today (Level 1 only; a finished child is in Lineage's history). */
  done: Session[];
  /** Merged or gone worktrees waiting for a clean; they count as done and `Clean N merged` takes them. */
  merged: number;
  /** Child → its owning Lead's id: a popover row of a child sits under its Lead. */
  owners: ReadonlyMap<string, string>;
  /** A Lead's face and its `· N`, which opens its Lineage; null for any other session. */
  leadOf: (s: Session) => { face: ReactNode; n: number; label: string; onOpen: () => void } | null;
  /** The pill of a row on another machine (the popover reads against This Mac). */
  machineOf: (s: Session) => ReactNode;
  name: string;
  onJump: (s: Session, tone: BarTone) => void;
  items?: Decision[];
  onDecision?: (id: string) => void;
  onClean?: () => void;
  onHistory?: () => void;
  t: T;
}

export function HeadBars(p: HeadBarsProps) {
  const [pop, setPop] = useState<{ tone: BarTone; anchor: HTMLButtonElement } | null>(null);
  const lists = new Map<BarTone, Session[]>(BAR_TONES.map((tone) => [tone, tone === 'done' ? p.done : p.sessions.filter((s) => barTone(s) === tone)]));
  const need = lists.get('need')!;
  const waiting = waitingItems(p.sessions, p.items ?? []);
  // A limited seat or a screen waiting without a projected prompt still has a mark.
  const needs = waiting.length + need.filter(s => !asks(s.pending).length).length;
  const count = (tone: BarTone) => tone === 'need'
    ? needs
    : lists.get(tone)!.length + (tone === 'done' ? p.merged : 0);
  return (
    <span className="hbars" data-hint-quiet>
      {BAR_TONES.filter((tone) => count(tone) > 0).map((tone) => {
        const n = count(tone);
        const list = lists.get(tone)!;
        const popover = tone === 'done' || (list.length > 1 && !(tone === 'need' && waiting.some(item => !item.s)));
        const jump = () => {
          const seat = tone === 'need' ? waiting.find(item => item.s)?.s ?? list[0] : list[0];
          if (seat) p.onJump(seat, tone);
          else if (waiting.length) p.onDecision?.(waiting[0].d.id);
        };
        return (
          <button
            key={tone}
            type="button"
            className="hb"
            data-tone={tone}
            data-n={n}
            data-ids={list.map((s) => s.id).join(' ')}
            aria-label={p.t(WORD[tone], { n })}
            title={p.t(WORD[tone], { n })}
            aria-haspopup={popover ? 'dialog' : undefined}
            aria-expanded={popover ? pop?.tone === tone : undefined}
            onPointerDown={(e) => e.stopPropagation()} // not a project drag
            onClick={(e) => (e.stopPropagation(), popover ? setPop(pop?.tone === tone ? null : { tone, anchor: e.currentTarget }) : jump())}
          >
            <StatusMark state={tone} />
            {n > 1 && <span className="hbn">{n}</span>}
          </button>
        );
      })}
      {pop && <BarPop {...p} tone={pop.tone} anchor={pop.anchor} list={lists.get(pop.tone)!} onClose={(back) => (setPop(null), back && pop.anchor.focus())} />}
    </span>
  );
}

type Row = { s: Session; child: boolean; lead?: true };

/** Children under their Lead: a Lead that is not in the list itself heads its children as a quiet row. */
function grouped(list: Session[], owners: ReadonlyMap<string, string>, all: Session[]): Row[] {
  const rows: Row[] = [];
  const placed = new Set<string>();
  for (const s of list) {
    if (placed.has(s.id)) continue;
    const owner = owners.get(s.id);
    if (!owner) {
      rows.push({ s, child: false });
      placed.add(s.id);
    } else if (!placed.has(owner)) {
      const lead = all.find((x) => x.id === owner);
      if (lead) rows.push(list.includes(lead) ? { s: lead, child: false } : { s: lead, child: false, lead: true });
      placed.add(owner);
    }
    if (owner) {
      for (const k of list.filter((x) => owners.get(x.id) === owner && !placed.has(x.id))) (rows.push({ s: k, child: true }), placed.add(k.id));
    }
  }
  return rows;
}

function BarPop({ tone, anchor, list, onClose, ...p }: HeadBarsProps & { tone: BarTone; anchor: HTMLElement; list: Session[]; onClose: (back: boolean) => void }) {
  const team = useTeamNow();
  const box = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState({ left: 0, top: 0 });
  useLayoutEffect(() => {
    const r = anchor.getBoundingClientRect();
    const w = box.current?.offsetWidth ?? 0;
    const h = box.current?.offsetHeight ?? 0;
    // Under the icon; with no room there, above it; never past either edge of the window.
    const below = r.bottom + 4;
    const top = below + h <= window.innerHeight - 8 ? below : Math.max(8, Math.min(r.top - h - 4, window.innerHeight - h - 8));
    setAt({ left: Math.max(8, Math.min(r.right - w, window.innerWidth - w - 8)), top });
    box.current?.querySelector<HTMLElement>('button')?.focus();
  }, [anchor]);
  useEffect(() => {
    const away = (e: PointerEvent) => !box.current?.contains(e.target as Node) && !anchor.contains(e.target as Node) && onClose(false);
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && (e.stopPropagation(), onClose(true));
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('keydown', esc, true);
    return () => (document.removeEventListener('pointerdown', away, true), document.removeEventListener('keydown', esc, true));
  }, [anchor, onClose]);
  const now = Date.now();
  const uid = useId();
  // Working and done list Level 1 rows only: a Lead carries its count pill, its finished children are in Lineage.
  const level1 = tone === 'work' || tone === 'done';
  const shown = tone === 'done' ? [...list].sort((a, b) => (b.ended_at ?? b.closed_at ?? 0) - (a.ended_at ?? a.closed_at ?? 0)) : barOrder(tone, list);
  const rows: Row[] = level1 ? [...new Map(shown.map((s) => [p.owners.get(s.id) ?? s.id, s])).keys()].map((id) => ({ s: p.sessions.find((x) => x.id === id) ?? shown.find((x) => x.id === id)!, child: false })) : grouped(shown, p.owners, p.sessions);
  const head = p.t('treeView.pop.head', { name: p.name, what: p.t(WORD[tone], { n: list.length + (tone === 'done' ? p.merged : 0) }) });
  return createPortal(
    <div ref={box} className="hpop glass" role="dialog" aria-label={head} style={{ left: at.left, top: at.top }} data-tone={tone}>
      <div className="hpop-h">{head}</div>
      {rows.map(({ s, child, lead }) => {
        const slot = sessionSlot(s, now);
        const info = child ? null : p.leadOf(s);
        const name = info ? leadName(s, team) : sessionName(s);
        const [nameId, slotId] = [`${uid}-n-${s.id}`, `${uid}-s-${s.id}`];
        return (
          // The row's button lies under its words, so the Lead's count can be a button of its own right after the name.
          <div key={s.id} className="hpop-row" data-row={s.id} data-menu="treerow" data-menu-session={s.id} data-menu-title={name} data-child={child || undefined} data-lead-group={lead || undefined} data-mark={lead ? undefined : slot.mark}>
            <button type="button" className="hpop-go" aria-labelledby={lead ? nameId : `${nameId} ${slotId}`} onClick={() => (onClose(false), p.onJump(s, tone))} />
            {info ? (
              <span className="lface" aria-hidden>
                {info.face}
              </span>
            ) : (
              <span className="pm" aria-hidden>
                <Provider s={s} />
              </span>
            )}
            <span className="hpop-n">
              <span className="hpop-nm" id={nameId}>
                {name}
              </span>
              {info && info.n > 0 && (
                <button type="button" className="cpill hpop-kids" aria-label={info.label} title={info.label} onClick={() => (onClose(false), info.onOpen())}>
                  · {info.n}
                </button>
              )}
              {p.machineOf(s)}
            </span>
            {!lead && (
              <span id={slotId} className="hpop-slot">
                <RowSlot state={slot.mark} ms={slot.ms} asks={slot.asks} resumable={slot.resumable} t={p.t} />
              </span>
            )}
          </div>
        );
      })}
      {tone === 'done' && (
        <div className="hpop-ft">
          {p.merged > 0 && p.onClean && (
            <button type="button" className="btn sm hpop-clean" onClick={() => (onClose(false), p.onClean!())}>
              {p.t('treeView.clean', { n: p.merged })}
            </button>
          )}
          {p.onHistory && (
            <button type="button" className="hpop-more" onClick={() => (onClose(false), p.onHistory!())}>
              {p.t('history.viewAll')} →
            </button>
          )}
        </div>
      )}
    </div>,
    document.body,
  );
}
