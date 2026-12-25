import type { Key } from '../i18n';
import type { Place } from './tasks';

type Rules = Pick<Place, 'ask_main' | 'ask_merge'>;
export type MergeChoice = 'default' | 'every' | 'never';

/** The stored pair as one choice; `custom` is the pair that no choice makes. */
export function choiceOf(p: Rules): MergeChoice | 'custom' {
  const [main, task] = [p.ask_main !== false, p.ask_merge === true];
  return main ? (task ? 'every' : 'default') : task ? 'custom' : 'never';
}

type Save = { newest: { want: MergeChoice }; done: Promise<void> };
type Send = (want: MergeChoice) => Promise<unknown>;
const saves = new WeakMap<object, Map<string, Save>>(); // the save that runs for a project, also after its page is gone

/** Stores `want` for `project` with one request (the core sets both rules in one write). One save runs at a time; while
 *  it runs only the newest choice waits, and every caller gets the result of that one. */
export function saveChoice(core: object, project: string, want: MergeChoice, send: Send): Promise<void> {
  const ofCore = saves.get(core) ?? new Map<string, Save>();
  saves.set(core, ofCore);
  const newest = { want }; // a new object for each choice, so `run` also sees a newer one of the same name
  const runs = ofCore.get(project);
  if (runs) return (runs.newest = newest), runs.done;
  const save: Save = { newest, done: Promise.resolve() };
  ofCore.set(project, save);
  return (save.done = run(save, send, () => ofCore.delete(project)));
}

async function run(save: Save, send: Send, end: () => void) {
  try {
    for (let sent: Save['newest'] | undefined; sent !== save.newest; ) {
      sent = save.newest;
      try {
        await send(sent.want);
      } catch (e) {
        if (sent === save.newest) throw e; // else it was an older choice
      }
    }
  } finally {
    end(); // in the same step as the last look at `newest`, so no choice falls between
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
