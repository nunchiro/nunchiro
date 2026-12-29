// What a project reads as: the name that the owner gave it (tree.toml), else its folder. App.tsx gives it to the whole window.
// It is a name of this Mac's tree: a path on another Mac goes through `placeOf` of the Settings scope.
import { createContext, useContext, useMemo } from 'react';
import type { Key } from '../i18n';
import { basename } from '../tree';

export type ProjectName = (project: string) => string;
/** The choices that stand in a list beside projects. They reach other sessions, so no project may read as one of them. */
export const SPECIAL_CHOICES: Key[] = ['shell.scope.all', 'settings.extensions.mcpAllProjects', 'settings.extensions.mcpHomeOnly', 'team.home', 'assistants.title', 'notes.scope.project', 'notes.scope.me', 'schedule.projectOther'];

/** A label as a list shows it: spaces joined, and capital letters make no other name. */
const seen = (label: string) => label.normalize('NFC').trim().replace(/\s+/g, ' ').toLowerCase();
/** `base` for each of `projects`, with the full path beside each name that is not the only one of its kind: another
 *  finished label, a special choice of the same lists, or a path. Any other project is not in the tree and stays its path. */
export function distinctNames(base: ProjectName, projects: readonly string[], special: readonly string[]): ProjectName {
  const taken = new Set(special.map(seen));
  // How long each label is: the name, the name and its path, and with a number where a list shows two paths alike.
  const step = new Map([...new Set(projects)].sort().map((p) => [p, seen(base(p)).startsWith('/') ? 1 : 0]));
  const label = (p: string) => {
    const n = step.get(p);
    if (n === undefined) return p;
    return n === 0 ? base(p) : `${base(p)} · ${p}${n > 1 ? ` (${n})` : ''}`;
  };
  for (let changed = true; changed; ) {
    changed = false;
    const by = new Map<string, string[]>();
    for (const p of step.keys()) by.set(seen(label(p)), [...(by.get(seen(label(p))) ?? []), p]);
    for (const [text, alike] of by) {
      const short = alike.filter((p) => step.get(p) === 0);
      const longer = taken.has(text) ? alike : alike.length < 2 ? [] : short.length ? short : alike.slice(1);
      for (const p of longer) step.set(p, step.get(p)! + 1);
      changed ||= longer.length > 0;
    }
  }
  return label;
}

export const ProjectNames = createContext<{ base: ProjectName; projects: readonly string[]; special: readonly string[] }>({ base: basename, projects: [], special: [] });
/** `more`: projects of the caller's own list that the window may not know. */
export function useProjectName(more: readonly string[] = []): ProjectName {
  const { base, projects, special } = useContext(ProjectNames);
  const key = more.join('\n');
  return useMemo(() => distinctNames(base, [...projects, ...(key ? key.split('\n') : [])], special), [base, projects, special, key]);
}
