// Page-free checks of "Ask me before a merge": the stored pair as one choice, the note of each choice, and the order of
// the writes.
import { expect, test } from '@playwright/test';
import { en } from '../src/i18n/areas/lead-rules';
import { choiceOf, mergeNotes, PartSaved, saveChoice, type MergeChoice } from '../src/lead/mergeAsk';
import type { Place } from '../src/lead/tasks';

type Pair = { ask_main: boolean; ask_merge: boolean };
const PAIRS: Pair[] = [true, false].flatMap((ask_main) => [true, false].map((ask_merge) => ({ ask_main, ask_merge })));
const CHOICES: MergeChoice[] = ['default', 'every', 'never'];
const EVERY: Pair = { ask_main: true, ask_merge: true };
const place = (over: Partial<Place> = {}): Place => ({ way: 'auto', seats: 'auto', default_branch: 'main', ...over });

/** A core that stores the pair and refuses the write number `failAt`. After `hold()` a write waits for `go()`. */
function store(start: Pair, failAt = 0) {
  const s = { now: { ...start }, writes: [] as string[] };
  let gate = Promise.resolve();
  let go = () => {};
  const write = async (op: 'main-ask' | 'merge-ask', value: 'on' | 'off') => {
    s.writes.push(`${op} ${value}`);
    const n = s.writes.length;
    await gate;
    if (n === failAt) throw new Error('refused');
    s.now = { ...s.now, [op === 'main-ask' ? 'ask_main' : 'ask_merge']: value === 'on' };
  };
  return { s, write, hold: () => void (gate = new Promise((ok) => (go = ok))), go: () => go() };
}

/** One save, with no other of its project. */
const save = (want: MergeChoice, write: ReturnType<typeof store>['write']) => saveChoice({}, 'a', want, write);

test('merge_choice_of_the_stored_pair: fields left out are the default, and the pair with no choice is Custom', () => {
  expect(choiceOf({})).toBe('default');
  expect(choiceOf({ ask_merge: true })).toBe('every');
  expect(choiceOf({ ask_main: false })).toBe('never');
  expect(choiceOf({ ask_main: false, ask_merge: true })).toBe('custom');
});

test('merge_choice_writes_both: every choice is reached from every stored pair, and what is stored is never compared', async () => {
  for (const from of PAIRS) {
    for (const want of CHOICES) {
      const { s, write } = store(from);
      await save(want, write);
      expect(choiceOf(s.now), JSON.stringify({ from, want })).toBe(want);
      expect(s.writes.map((w) => w.split(' ')[0]).sort()).toEqual(['main-ask', 'merge-ask']);
    }
  }
});

test('merge_choice_asks_first: asking goes on before it goes off, the default branch stops asking last, and a failure says what was saved', async () => {
  const cases: [Pair, MergeChoice, string[], MergeChoice][] = [
    [{ ask_main: false, ask_merge: true }, 'default', ['main-ask on', 'merge-ask off'], 'every'],
    [{ ask_main: false, ask_merge: false }, 'every', ['main-ask on', 'merge-ask on'], 'default'],
    [EVERY, 'never', ['merge-ask off', 'main-ask off'], 'default'],
  ];
  for (const [from, want, writes, stop] of cases) {
    const second = store(from, 2);
    await expect(save(want, second.write)).rejects.toBeInstanceOf(PartSaved);
    expect(second.s.writes).toEqual(writes);
    expect(choiceOf(second.s.now)).toBe(stop);
    const first = store(from, 1);
    await expect(save(want, first.write)).rejects.toThrow('refused');
    expect(first.s.now).toEqual(from);
  }
});

test('merge_choice_newest_wins: a choice made while a save runs starts its own two writes, for its own project only', async () => {
  const core = {};
  const a = store(EVERY);
  a.hold();
  const older = saveChoice(core, 'a', 'never', a.write);
  const newer = saveChoice(core, 'a', 'every', () => Promise.reject(new Error('a second save ran')));
  const b = store(EVERY);
  await saveChoice(core, 'b', 'default', b.write);
  expect(choiceOf(b.s.now)).toBe('default');
  a.go();
  await Promise.all([older, newer]);
  expect(a.s.writes).toEqual(['merge-ask off', 'main-ask on', 'merge-ask on']);
  expect(a.s.now).toEqual(EVERY);
  // The save is over: the next choice starts its own.
  const next = store(EVERY);
  await saveChoice(core, 'a', 'never', next.write);
  expect(choiceOf(next.s.now)).toBe('never');
});

test('merge_choice_newest_wins_after_a_refusal: a refused write of an older choice loses no newer one, also when the pair changed outside', async () => {
  for (const want of CHOICES) {
    const core = {};
    const { s, write, hold, go } = store(EVERY, 1);
    hold();
    const older = saveChoice(core, 'a', 'never', write);
    s.now = { ask_main: true, ask_merge: false };
    const newer = saveChoice(core, 'a', want, write);
    go();
    await Promise.all([older, newer]);
    expect(choiceOf(s.now)).toBe(want);
  }
});

test('merge_choice_newest_refused: when the write of the newest choice is refused, that is said', async () => {
  const core = {};
  const { write, hold, go } = store(EVERY, 2);
  hold();
  const older = saveChoice(core, 'a', 'never', write);
  const newer = saveChoice(core, 'a', 'every', write);
  go();
  for (const done of await Promise.allSettled([older, newer])) expect(done.status).toBe('rejected');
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
