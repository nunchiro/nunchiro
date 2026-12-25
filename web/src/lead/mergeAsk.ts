import type { Key } from '../i18n';
import type { Place } from './tasks';

type Rules = Pick<Place, 'ask_main' | 'ask_merge'>;
export type MergeChoice = 'default' | 'every' | 'never';

/** The stored pair as one choice; `custom` is the pair that no choice makes. */
export function choiceOf(p: Rules): MergeChoice | 'custom' {
  const [main, task] = [p.ask_main !== false, p.ask_merge === true];
  return main ? (task ? 'every' : 'default') : task ? 'custom' : 'never';
}

const saves = new WeakMap<object, Map<string, Promise<unknown>>>(); // the newest save of a project, also after its page is gone

/** Stores `want` for `project` with one request (the core sets both rules in one write). One save runs at a time, so the
 *  newest choice is stored last. A refused save is told only while no newer choice was made. */
export async function saveChoice(core: object, project: string, want: MergeChoice, send: (want: MergeChoice) => Promise<unknown>): Promise<void> {
  const ofCore = saves.get(core) ?? new Map<string, Promise<unknown>>();
  saves.set(core, ofCore);
  const save = (ofCore.get(project) ?? Promise.resolve()).catch(() => {}).then(() => send(want));
  ofCore.set(project, save);
  try {
    await save;
  } catch (e) {
    if (ofCore.get(project) === save) throw e;
  } finally {
    if (ofCore.get(project) === save) ofCore.delete(project);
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
