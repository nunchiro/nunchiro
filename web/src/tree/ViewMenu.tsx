// The sidebar top row's view controls (docs/design/tree-and-permissions.md): the `⊞` View menu, which always holds
// `Show running subagents in sidebar` and, with two or more machines, `Group by`; and the machine filter, shown only with
// two or more machines. The choices are this window's own view state, kept in browser storage (a store that throws
// keeps them for this run only). Sidebar controls, never a rail row or a Settings page.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { StateDot, dotOf } from '../machines/MachinePill';
import type { FleetMachine } from '../machines/fleet';
import type { T } from './state';
import { PLAIN } from '../plainText';

export type TreeView = { kids: boolean; groupBy: 'project' | 'machine'; machine: string | null };
const KEY = 'nunchiro.treeView';
const DEFAULT: TreeView = { kids: false, groupBy: 'project', machine: null };

function read(): TreeView {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? '{}') as Partial<TreeView>;
    return { kids: v.kids === true, groupBy: v.groupBy === 'machine' ? 'machine' : 'project', machine: typeof v.machine === 'string' ? v.machine : null };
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

/** A small menu that closes on Escape (focus back to its button) and on a press outside; arrows move between items. */
function Menu({ label, button, children }: { label: string; button: (open: boolean, toggle: () => void) => ReactNode; children: (close: () => void) => ReactNode }) {
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!open) return;
    box.current?.querySelector<HTMLElement>('[role="menu"] button')?.focus();
    const away = (e: PointerEvent) => !box.current?.contains(e.target as Node) && setOpen(false);
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [open]);
  const keys = (e: React.KeyboardEvent) => {
    const items = [...(box.current?.querySelectorAll<HTMLElement>('[role="menu"] button') ?? [])];
    const at = items.indexOf(document.activeElement as HTMLElement);
    if (e.key === 'Escape') (e.preventDefault(), e.stopPropagation(), setOpen(false), box.current?.querySelector<HTMLElement>(':scope > button')?.focus());
    else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') (e.preventDefault(), items[(at + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length]?.focus());
  };
  return (
    <span className="tvmenu" ref={box} onKeyDown={keys}>
      {button(open, () => setOpen(!open))}
      {open && (
        <span className="tvpop glass" role="menu" aria-label={label}>
          {children(() => setOpen(false))}
        </span>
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
