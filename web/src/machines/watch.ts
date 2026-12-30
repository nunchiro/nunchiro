// Which Macs this window may only watch. No import here: the answers (queue/answer.ts) read it, and fleet.ts loads them in a circle.
let watched: ReadonlySet<string> = new Set();
/** Set with each new list of Macs (fleet.ts). */
export const setWatched = (machines: string[]) => void (watched = new Set(machines));
/** Whether the link to that Mac is Read only: the core refuses each message and answer to it. */
export const watchOnly = (machine?: string) => !!machine && watched.has(machine);
