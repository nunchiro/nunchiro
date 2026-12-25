// The tab strip of a Settings page; the page hides the blocks of the other tabs.
import { flushSync } from 'react-dom';
import type { KeyboardEvent, ReactNode } from 'react';

export function PageTabs<Id extends string>({ label, tabs, tab, onPick, prefix, panel }: { label: string; tabs: [Id, ReactNode][]; tab: Id; onPick: (tab: Id, byPointer: boolean) => void; prefix: string; panel: (tab: Id) => string }) {
  const move = (e: KeyboardEvent<HTMLElement>) => {
    const at = tabs.findIndex(([id]) => id === tab);
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: tabs.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    e.stopPropagation(); // Settings' own arrow keys walk the page list
    const [id] = tabs[(to + tabs.length) % tabs.length];
    const list = e.currentTarget;
    flushSync(() => onPick(id, false));
    list.querySelector<HTMLElement>(`[data-tab="${id}"]`)?.focus();
  };
  return (
    <div className="ext-tabs" role="tablist" aria-label={label} onKeyDown={move}>
      {tabs.map(([id, name]) => (
        <button key={id} type="button" role="tab" id={`${prefix}-${id}`} data-tab={id} aria-selected={tab === id} aria-controls={panel(id)} tabIndex={tab === id ? 0 : -1} onClick={(e) => onPick(id, e.detail > 0)}>
          {name}
        </button>
      ))}
    </div>
  );
}
