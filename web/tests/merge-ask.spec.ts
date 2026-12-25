// Page-free checks of "Ask me before a merge": the stored pair as one choice, the note of each choice, and one save at a
// time.
import { expect, test } from '@playwright/test';
import { en } from '../src/i18n/areas/lead-rules';
import { choiceOf, mergeNotes, saveChoice, type MergeChoice } from '../src/lead/mergeAsk';
import type { Place } from '../src/lead/tasks';

const place = (over: Partial<Place> = {}): Place => ({ way: 'auto', seats: 'auto', default_branch: 'main', ...over });

/** A core that stores a choice, or refuses its `n`th request. After `hold()` a request waits for `go()`. */
function store(refuses: (n: number, want: MergeChoice) => boolean = () => false) {
  const s = { now: 'every' as MergeChoice, sent: [] as MergeChoice[] };
  let gate = Promise.resolve();
  let go = () => {};
  const send = async (want: MergeChoice) => {
    const n = s.sent.push(want);
    await gate;
    if (refuses(n, want)) throw new Error('refused');
    s.now = want;
  };
  return { s, send, hold: () => void (gate = new Promise((ok) => (go = ok))), go: () => go() };
}

test('merge_choice_of_the_stored_pair: fields left out are the default, and the pair with no choice is Custom', () => {
  expect(choiceOf({})).toBe('default');
  expect(choiceOf({ ask_merge: true })).toBe('every');
  expect(choiceOf({ ask_main: false })).toBe('never');
  expect(choiceOf({ ask_main: false, ask_merge: true })).toBe('custom');
});

test('merge_choice_newest_wins: a choice made while a save runs waits for it and is stored last, for its own project only', async () => {
  const core = {};
  const a = store();
  a.hold();
  const older = saveChoice(core, 'a', 'never', a.send);
  const newer = saveChoice(core, 'a', 'default', a.send);
  const b = store();
  await saveChoice(core, 'b', 'never', b.send);
  expect(b.s.now).toBe('never');
  expect(a.s.sent).toEqual(['never']);
  a.go();
  await Promise.all([older, newer]);
  expect(a.s).toEqual({ now: 'default', sent: ['never', 'default'] });
});

test('merge_choice_newest_wins_after_a_refusal: an older save that is refused loses no newer choice and is not told', async () => {
  const core = {};
  const { s, send, hold, go } = store((n) => n === 1);
  hold();
  const older = saveChoice(core, 'a', 'never', send);
  const newer = saveChoice(core, 'a', 'default', send);
  go();
  await Promise.all([older, newer]);
  expect(s.now).toBe('default');
});

test('merge_choice_replaced_is_not_sent: a waiting choice that a newer one replaced never reaches the core, also when the newest is refused', async () => {
  const core = {};
  const { s, send, hold, go } = store((n, want) => n > 1 && want === 'every');
  s.now = 'default';
  hold();
  const choices = (['every', 'never', 'every'] as const).map((want) => saveChoice(core, 'a', want, send));
  go();
  // Each caller gets the result of the newest choice.
  for (const done of await Promise.allSettled(choices)) expect(done.status).toBe('rejected');
  expect(s).toEqual({ now: 'every', sent: ['every', 'every'] });
});

test('merge_choice_newest_refused: a refused save of the newest choice is told, and the next choice is saved', async () => {
  const core = {};
  const { s, send, hold, go } = store((n) => n === 2);
  hold();
  const choices = (['never', 'default'] as const).map((want) => saveChoice(core, 'a', want, send));
  go();
  for (const done of await Promise.allSettled(choices)) expect(done.status).toBe('rejected');
  expect(s.now).toBe('never');
  await saveChoice(core, 'a', 'every', send);
  expect(s.now).toBe('every');
});

test('merge_notes: each choice says what happens, also with an automatic branch and with Reviews on Manual', () => {
  expect(mergeNotes(place())).toEqual(['lead.merge.noteDefault']);
  expect(mergeNotes(place({ ask_merge: true }))).toEqual(['lead.merge.noteEvery']);
  expect(mergeNotes(place({ ask_main: false }))).toEqual(['lead.merge.noteNever']);
  expect(mergeNotes(place({ ask_main: false, ask_merge: true }))).toEqual(['lead.merge.noteCustom']);
  expect(mergeNotes(place({ ask_main: false, way: 'solo' }))).toEqual(['lead.merge.noteNever', 'lead.merge.noteManual']);
  for (const default_branch of [undefined, null, '']) {
    expect(mergeNotes(place({ default_branch }))).toEqual(['lead.merge.noteAutomatic']);
    expect(mergeNotes(place({ default_branch, ask_merge: true }))).toEqual(['lead.merge.noteAutomatic']);
    for (const ask_merge of [true, false]) expect(mergeNotes(place({ default_branch, ask_main: false, ask_merge }))).toEqual(['lead.merge.noteNeverAutomatic']);
  }
  // Without a test command only the default branch still asks (the core's merge route): work into another branch needs the reviews alone.
  expect(en['lead.merge.noteNever']).toBe('Task work joins the branch of the Lead after the reviews pass. The default branch also needs the test command to pass; with no test command, it still asks you.');
});
