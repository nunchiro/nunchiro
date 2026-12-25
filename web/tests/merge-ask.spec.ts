// Page-free checks of "Ask me before a merge": the stored pair as one choice, the note of each choice, and the order of
// the writes.
import { expect, test } from '@playwright/test';
import { en } from '../src/i18n/areas/lead-rules';
import { choiceOf, mergeNotes, PartSaved, saveChoice, type MergeChoice } from '../src/lead/mergeAsk';
import type { Place } from '../src/lead/tasks';

type Pair = { ask_main: boolean; ask_merge: boolean };
const PAIRS: Pair[] = [true, false].flatMap((ask_main) => [true, false].map((ask_merge) => ({ ask_main, ask_merge })));
const CHOICES: MergeChoice[] = ['default', 'every', 'never'];
const place = (over: Partial<Place> = {}): Place => ({ way: 'auto', seats: 'auto', default_branch: 'main', ...over });

/** A core that stores the pair, answers each write with it and refuses the write number `failAt`. */
function store(start: Pair, failAt = 0) {
  const s = { now: { ...start }, writes: [] as string[] };
  const write = async (op: 'main-ask' | 'merge-ask', value: 'on' | 'off') => {
    s.writes.push(`${op} ${value}`);
    if (s.writes.length === failAt) throw new Error('refused');
    s.now = { ...s.now, [op === 'main-ask' ? 'ask_main' : 'ask_merge']: value === 'on' };
    return { ...s.now };
  };
  return { s, write };
}

/** One save, with no other of its project. */
const save = (from: Pair, want: MergeChoice, write: ReturnType<typeof store>['write']) => saveChoice({}, 'a', from, want, write);

test('merge_choice_of_the_stored_pair: fields left out are the default, and the pair with no choice is Custom', () => {
  expect(choiceOf({})).toBe('default');
  expect(choiceOf({ ask_merge: true })).toBe('every');
  expect(choiceOf({ ask_main: false })).toBe('never');
  expect(choiceOf({ ask_main: false, ask_merge: true })).toBe('custom');
});

test('merge_choice_writes: every choice is reached from every stored pair with the needed writes only', async () => {
  for (const from of PAIRS) {
    for (const want of CHOICES) {
      const { s, write } = store(from);
      await save(from, want, write);
      expect(choiceOf(s.now), JSON.stringify({ from, want })).toBe(want);
      expect(s.writes.length).toBeLessThanOrEqual(2);
      if (choiceOf(from) === want) expect(s.writes).toEqual([]);
    }
  }
});

test('merge_choice_asks_first: asking goes on before it goes off, the default branch stops asking last, and a failure says what was saved', async () => {
  const cases: [Pair, MergeChoice, string[], MergeChoice][] = [
    [{ ask_main: false, ask_merge: true }, 'default', ['main-ask on', 'merge-ask off'], 'every'],
    [{ ask_main: false, ask_merge: false }, 'every', ['main-ask on', 'merge-ask on'], 'default'],
    [{ ask_main: true, ask_merge: true }, 'never', ['merge-ask off', 'main-ask off'], 'default'],
  ];
  for (const [from, want, writes, stop] of cases) {
    const second = store(from, 2);
    await expect(save(from, want, second.write)).rejects.toBeInstanceOf(PartSaved);
    expect(second.s.writes).toEqual(writes);
    expect(choiceOf(second.s.now)).toBe(stop);
    const first = store(from, 1);
    await expect(save(from, want, first.write)).rejects.toThrow('refused');
    expect(first.s.now).toEqual(from);
  }
});

test('merge_choice_ends: a pair that never gets there stops after three writes and does not pass for saved', async () => {
  let n = 0;
  await expect(save({ ask_main: true, ask_merge: true }, 'never', async () => (n++, { ask_main: true, ask_merge: true }))).rejects.toBeInstanceOf(PartSaved);
  expect(n).toBe(3);
});

/** A store that waits for `go` before it takes a write. */
function slow(start: Pair, failAt = 0) {
  const { s, write } = store(start, failAt);
  let go!: () => void;
  const gate = new Promise<void>((ok) => (go = ok));
  return { s, go, write: async (...w: Parameters<typeof write>) => (await gate, write(...w)) };
}

test('merge_choice_newest_wins: a choice made while a save runs turns that save, for its own project only', async () => {
  const core = {};
  const every = { ask_main: true, ask_merge: true };
  const a = slow(every);
  const older = saveChoice(core, 'a', every, 'never', a.write);
  // The newer choice comes with the pair that its own page read in between; the running save knows better.
  const newer = saveChoice(core, 'a', { ask_main: true, ask_merge: false }, 'every', () => Promise.reject(new Error('a second save ran')));
  const b = store(every);
  await saveChoice(core, 'b', every, 'default', b.write);
  expect(choiceOf(b.s.now)).toBe('default');
  a.go();
  await Promise.all([older, newer]);
  expect(a.s.writes).toEqual(['merge-ask off', 'merge-ask on']);
  expect(a.s.now).toEqual(every);
  // The save is over: the next choice starts its own.
  const next = store(every);
  await saveChoice(core, 'a', every, 'never', next.write);
  expect(choiceOf(next.s.now)).toBe('never');
});

test('merge_choice_newest_wins_after_a_refusal: the refused step of the older choice does not end the newer one', async () => {
  const core = {};
  const every = { ask_main: true, ask_merge: true };
  const { s, go, write } = slow(every, 1);
  const older = saveChoice(core, 'a', every, 'never', write);
  const newer = saveChoice(core, 'a', every, 'default', write);
  go();
  await Promise.all([older, newer]);
  expect(s.writes).toEqual(['merge-ask off', 'merge-ask off']);
  expect(choiceOf(s.now)).toBe('default');
});

test('merge_choice_follows_the_answer: a pair that changed elsewhere is set right from the answer of the first write', async () => {
  const { s, write } = store({ ask_main: true, ask_merge: true });
  await save({ ask_main: true, ask_merge: false }, 'never', write);
  expect(choiceOf(s.now)).toBe('never');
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
