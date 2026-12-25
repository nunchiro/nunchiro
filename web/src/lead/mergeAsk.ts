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

/** Writes until the stored pair is `want`; each step starts from the answer of the one before. */
export async function saveChoice(p: Rules, want: MergeChoice, write: (...w: Write) => Promise<Rules | null>) {
  let now = p;
  for (let n = 0, w = nextWrite(now, want); w; w = nextWrite(now, want), n++) {
    const got = n < 3 ? await write(...w).catch((e) => (n ? null : Promise.reject(e))) : null;
    if (!got) throw new PartSaved();
    now = got;
  }
}

/** What happens at a merge with the stored rules, in one or two sentences. */
export function mergeNotes(p: Place): Key[] {
  const choice = choiceOf(p);
  const automatic = !p.default_branch; // every branch then counts as the default one, so only `ask_main` decides
  if (automatic && p.ask_main !== false) return ['lead.merge.noteAutomatic'];
  if (choice === 'every') return ['lead.merge.noteEvery'];
  const note = `lead.merge.note${choice === 'default' ? 'Default' : choice === 'custom' && !automatic ? 'Custom' : 'Never'}` as const;
  return p.way === 'solo' ? [note, 'lead.merge.noteManual'] : [note];
}
