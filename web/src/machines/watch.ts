// Which Macs this window may only watch. No import here: the answers (queue/answer.ts) read it, and fleet.ts loads them in a circle.
let watched: ReadonlySet<string> = new Set();
const subs = new Set<() => void>();
let refresh: (() => Promise<unknown> | void) | null = null;
let checking: Promise<unknown> | null = null;

const sameSet = (a: ReadonlySet<string>, b: ReadonlySet<string>) => a.size === b.size && [...a].every((x) => b.has(x));

/** Set with each new list of Macs (fleet.ts). */
export function setWatched(machines: string[]) {
  const next = new Set(machines);
  const changed = !sameSet(watched, next);
  watched = next;
  if (changed) subs.forEach((f) => f());
}
export const onWatched = (f: () => void) => (subs.add(f), () => void subs.delete(f));
/** Registers the live window's fleet loader so a stopped write can ask for a fresh snapshot once. */
export function setFleetRefresh(load: (() => Promise<unknown> | void) | null): () => void {
  refresh = load;
  if (!load) checking = null;
  return () => {
    if (refresh === load) {
      refresh = null;
      checking = null;
    }
  };
}
/** Asks for a fresh fleet snapshot when none is in flight (single flight), so a link widened in another window unblocks the next key. */
export function recheckFleet() {
  if (!refresh || checking) return;
  const p = Promise.resolve(refresh());
  checking = p;
  void p.finally(() => {
    if (checking === p) checking = null;
  });
}
/** Whether the link to that Mac is Read only: the core refuses each message and answer to it. */
export const watchOnly = (machine?: string) => !!machine && watched.has(machine);
/** Whether this window may write into that session (local, or a link not known to be Read only). */
export const mayWrite = (session: { machine?: string } | null | undefined) => !watchOnly(session?.machine);
