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
/** The next write towards `want`. Asking goes on before it goes off, so a failure in between asks more, not less. */
export function nextWrite(p: Rules, want: MergeChoice): Write | null {
  const { main, task } = ASKS[want];
  const left: Write[] = [];
  if ((p.ask_main !== false) !== main) left.push(['main-ask', main ? 'on' : 'off']);
  if ((p.ask_merge === true) !== task) left.push(['merge-ask', task ? 'on' : 'off']);
  return left.find(([, value]) => value === 'on') ?? left[0] ?? null;
}

/** Writes until the stored pair is `want`; each step starts from the answer of the one before. */
export async function saveChoice(p: Rules, want: MergeChoice, write: (...w: Write) => Promise<Rules | null>) {
  let now: Rules | null = p;
  for (let w = nextWrite(p, want), n = 0; now && w && n < 3; w = now && nextWrite(now, want), n++) now = await write(...w);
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
