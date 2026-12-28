// Where the tree puts a worktree folder that shows no session: the rule of the line "No session · N". Pure, no page.
import { expect, test } from '@playwright/test';
import { placeOf } from '../src/tree/noSession';
import { listedFact, type ListedWorktree, type WorktreeFact } from '../src/tree';

const NOW = 1_800_000_000_000;
const DAY = 24 * 60 * 60_000;
type Facts = NonNullable<ListedWorktree['facts']>;
const folder = (facts: Partial<Facts> | null = {}, over: Partial<ListedWorktree> = {}): ListedWorktree => ({
  project: '/p/r', path: '/w/a', branch: 'a', label: '', missing: false,
  ...(facts ? { facts: { uncommitted: 0, unpushed: 0, upstream: false, ahead: 0, made_at: NOW - 2 * DAY, ...facts } } : {}),
  ...over,
});
const place = (l: ListedWorktree, over: Partial<WorktreeFact> = {}, hadSession = false) => placeOf(l, { ...listedFact(l, []), ...over }, hadSession, NOW);
const merged = { tip: 'a1', pr: 7 };

test('one_place_for_each_folder: uncommitted files first, then the proof, then commits, then nothing', () => {
  expect(place(folder({ uncommitted: 2, ahead: 3, merged }))).toBe('dirty');
  expect(place(folder({ ahead: 3, merged }))).toBe('finished'); // a squash merge leaves its commits outside main
  expect(place(folder({ merged }))).toBe('finished'); // merged as it is: not "No changes"
  expect(place(folder({ ahead: 3 }))).toBe('unmerged');
  expect(place(folder({ upstream: true, ahead: 1 }))).toBe('unmerged'); // pushed, not merged
  expect(place(folder())).toBe('same');
});

test('a_folder_that_needs_you_keeps_its_row: failed checks, or new and without a session yet', () => {
  expect(place(folder({ uncommitted: 1 }), { pr: { number: 7, state: 'checks_fail' } })).toBe('row');
  expect(place(folder({ uncommitted: 1 }), { pr: { number: 7, state: 'open' } })).toBe('dirty');
  const fresh = folder({ made_at: NOW - DAY + 1000 });
  expect(place(fresh)).toBe('row');
  expect(place(fresh, {}, true)).toBe('same');
  expect(place(folder({ made_at: NOW - DAY }))).toBe('same');
  expect(place(folder({ made_at: undefined }))).toBe('same'); // a file system without that time
  expect(place(folder({ made_at: NOW - 1000, merged }))).toBe('row'); // also when the work is merged at once
  expect(place(folder({ made_at: NOW - 1000, merged }), {}, true)).toBe('finished');
  expect(place(folder({ merged }), { pr: { number: 7, state: 'checks_fail' } }, true)).toBe('row');
});

test('a_folder_that_cannot_be_read_is_never_lost: it keeps its row, with a session that ended too', () => {
  expect(place(folder(null))).toBe('row');
  expect(place(folder(null), {}, true)).toBe('row');
});

test('a_folder_without_a_count_is_never_lost: the core did not count, or is an older one', () => {
  const bare = (facts: Partial<Facts> = {}) => folder({ ahead: undefined, made_at: undefined, ...facts });
  // Its sessions ended, so it has no row of its own: it stands in the line.
  expect(place(bare({ uncommitted: 1 }), {}, true)).toBe('dirty');
  expect(place(bare(), {}, true)).toBe('unmerged'); // not proved as merged
  expect(place(bare({ made_at: NOW - 2 * DAY }), {}, true)).toBe('unmerged');
  expect(place(bare({ merged }), {}, true)).toBe('finished');
  expect(place(bare(), { pr: { number: 7, state: 'checks_fail' } }, true)).toBe('row');
  // Without a session it has a row today, and keeps it.
  expect(place(bare({ uncommitted: 1 }))).toBe('row');
  expect(place(bare({ made_at: NOW - 2 * DAY }))).toBe('row');
  expect(place(bare({ merged }))).toBe('finished');
  expect(place(folder({}, { missing: true }))).toBeUndefined(); // gone from the disk: its record leaves by itself
});
