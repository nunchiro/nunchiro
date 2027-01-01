// The sidebar top row's view controls (docs/design/tree-and-permissions.md): the `⊞` View menu, which always holds
// `Show running subagents in sidebar` and, with two or more machines, `Group by`; and the machine filter, shown only with
// two or more machines. The choices are this window's own view state, kept in browser storage (a store that throws
// keeps them for this run only). Sidebar controls, never a rail row or a Settings page.
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { StateDot, dotOf } from '../machines/MachinePill';
import type { FleetMachine } from '../machines/fleet';
import type { T } from './state';
import { PLAIN } from '../plainText';

export type TreeView = { kids: boolean; groupBy: 'project' | 'machine'; machine: string | null; peerFolds?: string[] };
const KEY = 'nunchiro.treeView';
const DEFAULT: TreeView = { kids: false, groupBy: 'project', machine: null };

function read(): TreeView {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<TreeView>;
    const peerFolds = Array.isArray(v.peerFolds) ? v.peerFolds.filter((key) => typeof key === 'string') : [];
    return { kids: v.kids === true, groupBy: v.groupBy === 'machine' ? 'machine' : 'project', machine: typeof v.machine === 'string' ? v.machine : null, peerFolds };
  } catch {
    return DEFAULT;
  }
}

export function useTreeView(): [TreeView, (next: Partial<TreeView>) => void] {
  const [v, setV] = useState(read);
  const set = (next: Partial<TreeView>) =>
    setV((old) => {
      const n = { ...old, ...next };
      try {
        localStorage.setItem(KEY, JSON.stringify(n));
      } catch {
        /* this run only */
      }
      return n;
    });
  return [v, set];
}

/** A small menu, drawn on <body> so a narrow sidebar never cuts it, and kept inside the window: under its button (above
 *  with no room), its `align` edge on the button's. It closes on Escape and on a Tab out of it (focus back to its button),
 *  on a press or a focus outside, when its button goes inert, and when a scroll or a resize would move that button; arrows
 *  move between items. */
function Menu({ label, align, button, children }: { label: string; align: 'start' | 'end'; button: (open: boolean, toggle: () => void) => ReactNode; children: (close: () => void) => ReactNode }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  const pop = useRef<HTMLSpanElement>(null);
  const trigger = () => box.current?.querySelector<HTMLElement>(':scope > button');
  // Placed after every render: a search in the list changes its size.
  useLayoutEffect(() => {
    const el = pop.current;
    const at = trigger()?.getBoundingClientRect();
    if (!el || !at) return;
    el.style.left = '0'; // measured with the whole window's width to lay out in
    const [w, h] = [el.offsetWidth, el.offsetHeight];
    const below = at.bottom + 4;
    el.style.left = `${Math.max(8, Math.min(align === 'end' ? at.right - w : at.left, window.innerWidth - w - 8))}px`;
    el.style.top = `${below + h <= window.innerHeight - 8 ? below : Math.max(8, Math.min(at.top - h - 4, window.innerHeight - h - 8))}px`;
  });
  useEffect(() => {
    if (!open) return;
    pop.current?.querySelector<HTMLElement>('button')?.focus();
    const away = (e: Event) => !box.current?.contains(e.target as Node) && !pop.current?.contains(e.target as Node) && setOpen(false);
    // A modal makes the sidebar inert, and <body>, where the menu is, is not: closing keeps it from staying usable above.
    const behind = new MutationObserver(() => box.current?.closest('[inert]') && setOpen(false));
    behind.observe(document.body, { attributes: true, attributeFilter: ['inert'], subtree: true });
    // Only a scroll of something that holds the button moves it: a terminal that scrolls with its output leaves the menu.
    const moved = (e: Event) => (e.target as Node).contains(box.current) && setOpen(false);
    const resized = () => setOpen(false);
    document.addEventListener('pointerdown', away, true);
    document.addEventListener('focusin', away);
    document.addEventListener('scroll', moved, true);
    window.addEventListener('resize', resized);
    return () => (behind.disconnect(), document.removeEventListener('pointerdown', away, true), document.removeEventListener('focusin', away), document.removeEventListener('scroll', moved, true), window.removeEventListener('resize', resized));
  }, [open]);
  const keys = (e: React.KeyboardEvent) => {
    const items = [...(pop.current?.querySelectorAll<HTMLElement>('button') ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === 'Escape') (e.preventDefault(), e.stopPropagation(), setOpen(false), trigger()?.focus());
    else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') (e.preventDefault(), items[(at + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length]?.focus());
    else if (e.key === 'Tab' && open) {
      const stops = [...(pop.current?.querySelectorAll<HTMLElement>('button, input') ?? [])];
      if (document.activeElement !== stops[e.shiftKey ? 0 : stops.length - 1]) return;
      // The menu is at the end of <body>: the Tab goes on from the button, not from there.
      if (e.shiftKey) e.preventDefault();
      (setOpen(false), trigger()?.focus());
    }
  };
  return (
    <span className="tvmenu" ref={box} onKeyDown={keys}>
      {button(open, () => setOpen(!open))}
      {open &&
        createPortal(
          <span className="tvpop glass" role="menu" aria-label={label} ref={pop}>
            {children(() => setOpen(false))}
          </span>,
          document.body,
        )}
    </span>
  );
}

const Check = ({ on }: { on: boolean }) => <span className="tvcheck" aria-hidden>{on ? '✓' : ''}</span>;

/** The `⊞` View menu. */
export function ViewMenu({ view, set, multi, t }: { view: TreeView; set: (next: Partial<TreeView>) => void; multi: boolean; t: T }) {
  const label = t('treeView.menu');
  return (
    <Menu
      label={label}
      align="end"
      button={(open, toggle) => (
        <button type="button" className="tvbtn" data-hint-quiet aria-label={label} title={label} aria-haspopup="menu" aria-expanded={open} onClick={toggle}>
          <svg width={13} height={13} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth={1.5} aria-hidden="true">
            <rect x="2" y="2" width="5" height="5" rx="1" />
            <rect x="9" y="2" width="5" height="5" rx="1" />
            <rect x="2" y="9" width="5" height="5" rx="1" />
            <rect x="9" y="9" width="5" height="5" rx="1" />
          </svg>
        </button>
      )}
    >
      {(close) => (
        <>
          <button type="button" role="menuitemcheckbox" aria-checked={view.kids} className="tvitem" onClick={() => (set({ kids: !view.kids }), close())}>
            <Check on={view.kids} />
            {t('treeView.showKids')}
          </button>
          {multi && (
            <>
              <span className="tvcap" role="presentation">
                {t('treeView.groupBy')}
              </span>
              {(['project', 'machine'] as const).map((g) => (
                <button key={g} type="button" role="menuitemradio" aria-checked={view.groupBy === g} className="tvitem" onClick={() => (set({ groupBy: g }), close())}>
                  <Check on={view.groupBy === g} />
                  {t(g === 'project' ? 'treeView.byProject' : 'treeView.byMachine')}
                </button>
              ))}
            </>
          )}
        </>
      )}
    </Menu>
  );
}

export type MachineLoad = { need: number; active: number };

/** The machine filter: `All machines (N)`, then each machine in the one machine order with its state and load. */
export function MachineFilter({ machines, value, load, elsewhere, onPick, t }: { machines: FleetMachine[]; value: string | null; load: (id: string) => MachineLoad; elsewhere: boolean; onPick: (id: string | null) => void; t: T }) {
  const all = t('treeView.allMachines', { n: machines.length });
  const named = machines.find((m) => m.id === value);
  const [query, setQuery] = useState('');
  const found = machines.filter((m) => m.name.toLowerCase().includes(query.trim().toLowerCase()));
  const say = (m: FleetMachine) => {
    const l = load(m.id);
    if (!m.online) return t('treeView.offline');
    return [l.need && t('treeView.needs', { n: l.need }), l.active && t('treeView.active', { n: l.active })].filter(Boolean).join(' · ') || t('treeView.idle');
  };
  return (
    <Menu
      label={t('treeView.machines')}
      align="start"
      button={(open, toggle) => (
        <button type="button" className="mfilter" aria-haspopup="menu" aria-expanded={open} onClick={() => (setQuery(''), toggle())} title={elsewhere ? t('treeView.elsewhere') : undefined}>
          <span>{named ? named.name : all}</span>
          {elsewhere && <i className="mfdot" role="img" aria-label={t('treeView.elsewhere')} />}
          <span aria-hidden>▾</span>
        </button>
      )}
    >
      {(close) => (
        <>
          {machines.length > 8 && <input {...PLAIN} type="search" className="tvsearch" aria-label={t('treeView.search')} placeholder={t('treeView.search')} value={query} onChange={(e) => setQuery(e.target.value)} />}
          <button type="button" role="menuitemradio" aria-checked={!value} className="tvitem" onClick={() => (onPick(null), close())}>
            <Check on={!value} />
            {all}
          </button>
          {found.map((m) => (
            <button key={m.id} type="button" role="menuitemradio" aria-checked={value === m.id} className="tvitem" onClick={() => (onPick(m.id), close())}>
              <Check on={value === m.id} />
              <StateDot state={dotOf(m)} />
              <span className="tvname">{m.name}</span>
              {m.local && <span className="tvtag">{t('treeView.home')}</span>}
              {m.readOnly && <span className="tvtag">{t('treeView.readOnly')}</span>}
              <span className="tvload">{say(m)}</span>
            </button>
          ))}
        </>
      )}
    </Menu>
  );
}
