// Settings > Extensions: the four category tabs and the line saying which agents get an item. The page (extensions.tsx)
// owns which tab is shown.
import { CmdSym, McpSym, PluginSym, SkillSym } from '../chat/symbols';
import type { Key, T } from '../i18n';
import { PageTabs } from '../settings/shell/PageTabs';

export type ExtTab = 'skills' | 'hooks' | 'plugins' | 'mcp';

/** In tab order; a hook is a command the agent runs, so it takes the command symbol. */
const TABS: [ExtTab, Key, () => React.JSX.Element][] = [
  ['skills', 'extTabs.skills', SkillSym],
  ['mcp', 'settings.extensions.mcp', McpSym],
  ['hooks', 'extTabs.hooks', CmdSym],
  ['plugins', 'extTabs.plugins', PluginSym],
];

export const PANEL = 'ext-panel';

/** `counts`: how many rows a tab has; no number while its list is not read. */
export function ExtTabs({ t, tab, counts, onPick }: { t: T; tab: ExtTab; counts: Partial<Record<ExtTab, number>>; onPick: (tab: ExtTab, byPointer: boolean) => void }) {
  const tabs = TABS.map(([id, label, Sym]): [ExtTab, React.JSX.Element] => [
    id,
    <>
      <Sym />
      {t(label)}
      {counts[id] !== undefined && <small> {counts[id]}</small>}
    </>,
  ]);
  return <PageTabs label={t('extTabs.label')} tabs={tabs} tab={tab} onPick={onPick} prefix="ext-tab" panel={() => PANEL} />;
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
