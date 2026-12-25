import type { Key } from '../i18n';
import type { Place, PlaceOp } from './tasks';

type Rules = Pick<Place, 'ask_main' | 'ask_merge'>;
export type MergeChoice = 'default' | 'every' | 'never';

/** The stored pair as one choice; `custom` is the pair that no choice makes. */
export function choiceOf(p: Rules): MergeChoice | 'custom' {
  const [main, task] = [p.ask_main !== false, p.ask_merge === true];
  return main ? (task ? 'every' : 'default') : task ? 'custom' : 'never';
}

type Write = [Extract<PlaceOp, 'main-ask' | 'merge-ask'>, 'on' | 'off'];
/** A choice always writes both rules, whatever is stored. Asking goes on before it goes off, and the default branch stops
 *  asking last: a failure in between asks more, not less. */
const WRITES: Record<MergeChoice, [Write, Write]> = {
  default: [['main-ask', 'on'], ['merge-ask', 'off']],
  every: [['main-ask', 'on'], ['merge-ask', 'on']],
  never: [['merge-ask', 'off'], ['main-ask', 'off']],
};

/** The core took a write, but not both of the choice. */
export class PartSaved extends Error {}

type Save = { writes: Write[]; done: Promise<void> };
type Send = (...w: Write) => Promise<unknown>;
const saves = new WeakMap<object, Map<string, Save>>(); // the save that runs for a project, also after its page is gone

/** Stores `want` for `project`. The newest choice wins: one made while a save runs starts its own writes in that save. */
export function saveChoice(core: object, project: string, want: MergeChoice, send: Send): Promise<void> {
  const ofCore = saves.get(core) ?? new Map<string, Save>();
  saves.set(core, ofCore);
  const writes = [...WRITES[want]]; // a new list for each choice, so `run` sees a newer one, also of the same name
  const runs = ofCore.get(project);
  if (runs) return (runs.writes = writes), runs.done;
  const save: Save = { writes, done: Promise.resolve() };
  ofCore.set(project, save);
  return (save.done = run(save, send, () => ofCore.delete(project)));
}

async function run(save: Save, send: Send, end: () => void) {
  let some = false;
  try {
    for (let writes: Write[] = []; writes !== save.writes; ) {
      writes = save.writes;
      try {
        for (const w of writes) {
          await send(...w);
          some = true;
          if (writes !== save.writes) break;
        }
      } catch (e) {
        if (writes === save.writes) throw some ? new PartSaved() : e; // else it was an older choice
      }
    }
  } finally {
    end();
  }
}

/** What happens at a merge with the stored rules, in one or two sentences. */
export function mergeNotes(p: Place): Key[] {
  const choice = choiceOf(p);
  const automatic = !p.default_branch; // every branch then counts as the default one, so only `ask_main` decides
  if (automatic && p.ask_main !== false) return ['lead.merge.noteAutomatic'];
  if (choice === 'every') return ['lead.merge.noteEvery'];
  const note = `lead.merge.note${automatic ? 'NeverAutomatic' : choice === 'default' ? 'Default' : choice === 'custom' ? 'Custom' : 'Never'}` as const;
  return p.way === 'solo' ? [note, 'lead.merge.noteManual'] : [note];
}
