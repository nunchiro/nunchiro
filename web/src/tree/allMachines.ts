// A display projection only. Local edits and folder permissions always use the original tree.
import { basename, buildTree, emptyGroup, homeOfPath, withListed, withNames, withoutClosedHeads, type Group, type ListedWorktree } from '../tree';
import type { Decision, Session, TreeState } from '../types';
import type { FleetMachine, TreeProject } from '../machines/fleet';
import { folderLink } from './joinRepos';
import { blockId, byProject } from './marks';
import { waitingItems } from './decisions';

export const barePeer = (g: Group) => !!g.addedOn?.length && !g.addedOn.includes('') && !g.main.length && !g.worktrees.length;

type Filing = TreeProject & { on: string[] };
const compare = (a: string, b: string) => a < b ? -1 : a > b ? 1 : 0;
const position = (a: Filing) => a.group?.[2] ?? a.added ?? Infinity;
const groupOrder = (a: NonNullable<Filing['group']>, b: NonNullable<Filing['group']>) =>
  a[1] - b[1] || compare(a[0], b[0]) || a[2] - b[2];

export function sidebarTree(sessions: Session[], order: string[], board: Decision[] | undefined, tree: TreeState, listed: ListedWorktree[], fleet: Pick<FleetMachine, 'alias' | 'projects' | 'tree'>[]) {
  const base = buildTree(sessions, order, board, tree.added);
  if (!fleet.some((m) => m.tree)) return { live: withNames(withListed(withoutClosedHeads(base, tree), listed), tree), layout: tree };

  const filings = new Map<string, Filing>();
  // An explicit name wins over a folder name. Resolve ties without preferring the watching Mac.
  function merge(id: string, machine: string, p: TreeProject) {
    const old = filings.get(id);
    const on = old?.on ?? [];
    if (p.added != null) on.push(machine);
    if (!old) return void filings.set(id, { ...p, on });
    if (p.named === old.named ? p.name < old.name : p.named) {
      old.name = p.name;
      old.named = p.named;
    }
    old.pinned ||= p.pinned;
    if (p.added != null && (old.added == null || p.added < old.added)) old.added = p.added;
    if (p.group && (!old.group || groupOrder(p.group, old.group) < 0)) old.group = p.group;
  }
  const localAdded = (tree.added ?? []).map((p) => homeOfPath(p, sessions));
  const members = new Map(tree.groups.flatMap((g, i) => g.projects.map((p, j) => [p, [g.name, i, j] as const] as const)));
  const local = withListed(base.filter((m) => m.name === 'this Mac'), listed)[0];
  for (const g of local?.groups ?? []) {
    const key = g.project, name = tree.names?.[key], index = localAdded.indexOf(key);
    merge(key, '', { key, name: name ?? basename(key), named: !!name, added: index < 0 ? null : index, pinned: tree.pins.includes(key), group: members.get(key) });
  }
  // A joined session still carries its own repository name, even without any saved filing.
  for (const s of sessions) {
    if (!s.machine || !s.joined) continue;
    const key = s.repo ?? s.project;
    merge(s.joined, s.machine, { key, name: basename(key), named: false, added: null, pinned: false });
  }
  for (const { alias, projects, tree: rows } of fleet) {
    if (!alias || !rows) continue;
    const links = Object.entries(projects);
    let machine = base.find((m) => m.name === alias);
    if (!machine) base.push((machine = { name: alias, groups: [] }));
    const seen = new Set(machine.groups.map(blockId));
    for (const p of rows) {
      const { joined, apart } = folderLink(links, p.key);
      const project = joined ?? p.key;
      const id = blockId({ project, apart: apart ? alias : undefined });
      merge(id, alias, p);
      if (p.added != null && !seen.has(id)) {
        machine.groups.push({ ...emptyGroup(project), apart: apart ? alias : undefined });
        seen.add(id);
      }
    }
  }
  const groups = new Map<string, { rank: number; projects: string[] }>();
  const pins: string[] = [];
  const all = byProject([...(local ? [local] : []), ...base.filter((m) => m.name !== 'this Mac')]);
  for (const d of board ?? []) {
    if (!d.peer || !d.scope) continue;
    const machine = fleet.find(m => m.alias === d.peer?.machine);
    const { joined, apart } = folderLink(Object.entries(machine?.projects ?? {}), d.scope);
    const group = all.find(g => g.project === (joined ?? d.scope) && g.apart === (apart ? d.peer?.machine : undefined));
    if (group && !group.items.some(item => item.id === d.id)) group.items.push(d);
  }
  for (const group of all) {
    const seats = [...group.main, ...group.worktrees.flatMap(w => w.sessions)];
    const waiting = waitingItems(seats, group.items);
    if (waiting.length) group.urgency = 'waiting';
    // Local Board rows have their own place on the head, including those without a card in Decisions.
    group.counts.waiting = waiting.length + group.items.filter(d => d.kind === 'board' && !d.owner).length;
  }
  const visible = all.filter((g) => {
    const filing = filings.get(blockId(g));
    if (filing) {
      g.name = filing.name;
      g.addedOn = filing.on;
      if (filing.pinned) pins.push(g.project);
      if (filing.on.length || filing.pinned || filing.group) return true;
    }
    return g.worktrees.some((w) => !w.sessions.length) || [...g.main, ...g.worktrees.flatMap((w) => w.sessions)].some((s) => s.state !== 'closed');
  });
  const rank = (g: Group) => {
    const p = filings.get(blockId(g));
    return p ? position(p) : Infinity;
  };
  visible.sort((a, b) => rank(a) - rank(b) || compare(a.name, b.name));
  for (const g of visible) {
    const group = filings.get(blockId(g))?.group;
    if (!group) continue;
    const [name, index] = group;
    const part = groups.get(name) ?? { rank: index, projects: [] };
    part.rank = Math.min(part.rank, index);
    part.projects.push(g.project);
    groups.set(name, part);
  }
  const sorted = [...groups].sort(([a, x], [b, y]) => x.rank - y.rank || compare(a, b));
  const layout = { ...tree, pins, groups: sorted.map(([name, g]) => ({ name, projects: g.projects })) };
  return { live: visible.length ? [{ name: 'all', groups: visible }] : [], layout };
}
