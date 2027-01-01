// One project on two Macs: the owner's folder link (`Config.projects`) says that a folder here and a folder there are the
// same project, so the other Mac's sessions stand in this Mac's block. For drawing only: `project` and `machine` stay as the
// core sent them, and permissions, trust and accounts belong to one machine and one folder.
import { useMemo } from 'react';
export { byProject } from './marks';
import { useFleet, type FleetMachine } from '../machines/fleet';
import type { Group } from '../tree';
import type { Session } from '../types';

export function folderLink(links: [string, string][], folder: string): { joined?: string; apart?: true } {
  const here = links.filter(([, there]) => there === folder);
  if (here.length === 1) return { joined: here[0][0] };
  return links.some(([mine, there]) => mine === folder && there !== mine) ? { apart: true } : {};
}

/** Sets `joined`, this Mac's folder, on each session whose folder there exactly one folder here is linked to, and `apart` on
 *  one in a folder whose path is also here, linked to another folder there: the equal path is no link. */
export function joinRepos(sessions: Session[], machines: Pick<FleetMachine, 'local' | 'alias' | 'projects'>[]): Session[] {
  const links = new Map(machines.flatMap((m) => (m.local || !m.alias ? [] : [[m.alias, Object.entries(m.projects)] as const])));
  const joined = sessions.map((s): Session => {
    const link = folderLink(links.get(s.machine ?? '') ?? [], s.repo ?? s.project);
    return link.joined || link.apart ? { ...s, ...link } : s;
  });
  return joined.some((s, i) => s !== sessions[i]) ? joined : sessions;
}
export function useJoined(sessions: Session[]): Session[] {
  const { machines } = useFleet();
  return useMemo(() => joinRepos(sessions, machines), [sessions, machines]);
}

/** Whether a block has a folder on this Mac: only a block of another Mac's own sessions has none. */
export const isHere = (g: Pick<Group, 'project' | 'main' | 'worktrees' | 'apart'>, added: string[] = []) => {
  const all = [...g.main, ...g.worktrees.flatMap((w) => w.sessions)];
  return !g.apart && (!all.length || added.includes(g.project) || all.some((s) => !s.machine || !!s.joined));
};
