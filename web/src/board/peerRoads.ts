// The Board stages of the other Macs, as the core keeps them. They go round the plans of this Mac (useRoad, useRoads), so
// drag, place, convert, add and Undo never see a card of another Mac.
import type { FleetMachine, OldRoads } from '../machines/fleet';
import type { Key } from '../i18n';
import { basename } from '../tree';
import { folderLink } from '../tree/joinRepos';
import type { Stage } from './road';
import type { Card } from './model';
import type { Lane } from './tasks';

/** `lane`: the lane that holds its cards. `home`: this Mac's project that the owner linked to it. */
export type PeerRoad = { id: string; lane: string; home?: string; name: string; machine: FleetMachine; old?: OldRoads; stages: Stage[] };

/** An older core sends no stages. Once it sent some, the last ones stay. */
export const sendsStages = (m: FleetMachine) => !!m.roads && (m.roads.old !== 'unsupported' || Object.keys(m.roads.projects).length > 0);

/** Why there are no newer stages, in words. An older core has no words: its Mac is named as one that sends none. */
export const WHY: Partial<Record<OldRoads, Key>> = { failed: 'board.road.peerFailed', too_large: 'board.road.peerLarge' };

const landed = (state: string) => state === 'done' || state === 'merged';

/** `only`: the chosen project; null: all of them. */
export function peerRoads(machines: FleetMachine[], roots: readonly string[] | undefined, only: string | null, nameOf: (project: string) => string): PeerRoad[] {
  const all = machines.flatMap((machine) => Object.entries(machine.roads?.projects ?? {}).map(([key, road]) => ({ machine, key, road })));
  return all.flatMap(({ machine, key, road }) => {
    // A read-only link keeps its folders as notes. On a writable one, a note can outlive a folder that was removed.
    const notes = Object.entries(machine.folders).flatMap(([here, f]): [string, string][] => (f.path && f.source !== 'excluded' ? [[here, f.path]] : []));
    const { joined: home, apart } = folderLink(machine.readOnly ? notes : Object.entries(machine.projects), key);
    if (only !== null && only !== (home ?? (apart ? null : key))) return [];
    const id = `${machine.id}:${key}`;
    // Its sessions may have a lane under that path already. A path that is also here, or on two Macs, names more than one project.
    const own = !home && !apart && key.startsWith('/') && !roots?.includes(key) && all.filter((x) => x.key === key).length === 1;
    return [{
      id, machine, home,
      lane: own ? `p:${key}` : `peer:${id}`,
      name: home ? nameOf(home) : (machine.tree?.find((p) => p.key === key)?.name ?? (key.startsWith('/') ? basename(key) : machine.name)),
      old: road.old ?? machine.roads?.old,
      stages: road.stages.map((s): Stage => ({
        name: s.name, goal: null, kind: s.kind ?? null, landed: s.cards.filter((c) => landed(c.state)).length,
        cards: s.cards.map(({ state, edges, not_now, ...card }) => ({ card: { ...card, held: not_now }, state: state as Stage['cards'][number]['state'], edges, rev: '' })),
      })),
    }];
  });
}

/** Puts each road in its lane: the one of its path, else a lane of its own after the project here that it is linked to. */
export function withPeers(lanes: Lane[], peers: PeerRoad[], cards: readonly Card[]): Lane[] {
  const out = [...lanes];
  for (const p of peers) {
    const mine = cards.filter((c) => c.project === p.id);
    const at = out.findIndex((l) => l.key === p.lane);
    if (at >= 0) {
      out[at] = { ...out[at], cards: [...out[at].cards, ...mine] };
      continue;
    }
    let after = p.home ? out.findIndex((l) => l.key === `p:${p.home}`) + 1 : 0;
    while (after && out[after]?.key.startsWith('peer:')) after++;
    out.splice(after || out.length, 0, { key: p.lane, name: p.name, kind: 'project', cards: mine });
  }
  return out;
}
