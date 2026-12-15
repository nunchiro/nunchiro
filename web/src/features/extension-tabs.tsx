// Settings > Extensions: the four category tabs and the line saying which agents get an item. The page (extensions.tsx)
// owns which tab is shown.
import { flushSync } from 'react-dom';
import type { KeyboardEvent } from 'react';
import { CmdSym, McpSym, PluginSym, SkillSym } from '../chat/symbols';
import type { Key, T } from '../i18n';

export type ExtTab = 'skills' | 'hooks' | 'plugins' | 'mcp';

/** In tab order; a hook is a command the agent runs, so it takes the command symbol. */
const TABS: [ExtTab, Key, () => React.JSX.Element][] = [
  ['skills', 'extTabs.skills', SkillSym],
  ['hooks', 'extTabs.hooks', CmdSym],
  ['plugins', 'extTabs.plugins', PluginSym],
  ['mcp', 'extTabs.mcp', McpSym],
];

export const PANEL = 'ext-panel';

export function ExtTabs({ t, tab, onPick }: { t: T; tab: ExtTab; onPick: (tab: ExtTab, byPointer: boolean) => void }) {
  const move = (e: KeyboardEvent<HTMLElement>) => {
    const at = TABS.findIndex(([id]) => id === tab);
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: TABS.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    e.stopPropagation(); // Settings' own arrow keys walk the page list
    const [id] = TABS[(to + TABS.length) % TABS.length];
    const list = e.currentTarget;
    flushSync(() => onPick(id, false));
    list.querySelector<HTMLElement>(`[data-tab="${id}"]`)?.focus();
  };
  return (
    <div className="ext-tabs" role="tablist" aria-label={t('extTabs.label')} onKeyDown={move}>
      {TABS.map(([id, label, Sym]) => (
        <button key={id} type="button" role="tab" id={`ext-tab-${id}`} data-tab={id} aria-selected={tab === id} aria-controls={PANEL} tabIndex={tab === id ? 0 : -1} onClick={(e) => onPick(id, e.detail > 0)}>
          <Sym />
          {t(label)}
        </button>
      ))}
    </div>
  );
}

/** Product names, not translated; the order is the same on every row. */
const AGENTS = [
  ['claude', 'Claude'],
  ['antigravity', 'Antigravity'],
  ['codex', 'Codex'],
] as const;
type Agent = (typeof AGENTS)[number][0];

/** What reaches which agent: `yes`, `part` (in part, or only in some cases) or absent (not at all). Each value is what the
 *  core's launch passes (sessions/spawn.rs, extensions.rs `codex_flags`); an ACP seat gets none of them. */
export type Reach = Partial<Record<Agent, 'yes' | 'part'>>;

export function ReachDots({ t, reach }: { t: T; reach: Reach }) {
  const names = (want: 'yes' | 'part' | undefined) =>
    AGENTS.filter(([id]) => reach[id] === want)
      .map(([, name]) => name)
      .join(', ');
  const label = (
    [
      [names('yes'), 'extTabs.reach'],
      [names('part'), 'extTabs.reachPart'],
      [names(undefined), 'extTabs.reachNone'],
    ] as const
  )
    .filter(([list]) => list)
    .map(([list, key]) => t(key, { names: list }))
    .join('. ');
  return (
    <span className="ext-reach" role="img" aria-label={label} title={label}>
      {AGENTS.map(([id, name]) => (
        <span key={id} className="ext-agent" data-agent={id} data-reach={reach[id] ?? 'no'}>
          <i aria-hidden="true" />
          {name}
        </span>
      ))}
    </span>
  );
}
