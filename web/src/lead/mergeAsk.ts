import type { Key } from '../i18n';
import type { Place, PlaceOp } from './tasks';

type Rules = Pick<Place, 'ask_main' | 'ask_merge'>;
export type MergeChoice = 'default' | 'every' | 'never';

const ASKS: Record<MergeChoice, { main: boolean; task: boolean }> = {
  default: { main: true, task: false },
  every: { main: true, task: true },
  never: { main: false, task: false },
};

/** The stored pair as one choice; `custom` is the pair that no choice makes. */
export function choiceOf(p: Rules): MergeChoice | 'custom' {
  const [main, task] = [p.ask_main !== false, p.ask_merge === true];
  return main ? (task ? 'every' : 'default') : task ? 'custom' : 'never';
}

type Write = [Extract<PlaceOp, 'main-ask' | 'merge-ask'>, 'on' | 'off'];
/** The next write towards `want`. Asking goes on before it goes off, and the default branch stops asking last: a failure
 *  in between asks more, not less. */
function nextWrite(p: Rules, want: MergeChoice): Write | null {
  const { main, task } = ASKS[want];
  const [mainNow, taskNow] = [p.ask_main !== false, p.ask_merge === true];
  if (main && !mainNow) return ['main-ask', 'on'];
  if (task !== taskNow) return ['merge-ask', task ? 'on' : 'off'];
  return mainNow && !main ? ['main-ask', 'off'] : null;
}

/** The core took a write of the choice, and the stored pair is still not the choice. */
export class PartSaved extends Error {}

type Save = { want: MergeChoice; done: Promise<void> };
type Send = (...w: Write) => Promise<Rules | null>;
const saves = new WeakMap<object, Map<string, Save>>(); // the save that runs for a project, also after its page is gone

/** Stores `want` for `project`. The newest choice wins: one made while a save runs turns that save. */
export function saveChoice(core: object, project: string, p: Rules, want: MergeChoice, send: Send): Promise<void> {
  const ofCore = saves.get(core) ?? new Map<string, Save>();
  saves.set(core, ofCore);
  const runs = ofCore.get(project);
  if (runs) return (runs.want = want), runs.done;
  const save: Save = { want, done: Promise.resolve() };
  ofCore.set(project, save);
  return (save.done = run(p, save, send, () => ofCore.delete(project)));
}

/** Writes until the stored pair is `save.want`; each step starts from the answer of the one before. */
async function run(now: Rules, save: Save, send: Send, end: () => void) {
  let [want, left, saved] = [save.want, 3, false];
  try {
    for (let w; (w = nextWrite(now, save.want)); ) {
      if (want !== save.want) [want, left] = [save.want, 3];
      try {
        const got = left-- ? await send(...w) : null;
        if (!got) throw new PartSaved();
        [now, saved] = [got, true];
      } catch (e) {
        if (want === save.want) throw saved ? new PartSaved() : e;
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
