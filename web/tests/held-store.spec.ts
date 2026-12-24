// A held first message (chat/held.ts) belongs to one window: its copy is in sessionStorage, never in the drafts that all
// windows share. Pure: the modules need no page.
import { expect, test } from '@playwright/test';
import * as held from '../src/chat/held';
import { flushDrafts, getDraft, setDraft } from '../src/composer-drafts';

const memory = () => {
  const all = new Map<string, string>();
  return { getItem: (k: string) => all.get(k) ?? null, setItem: (k: string, v: string) => void all.set(k, v), removeItem: (k: string) => void all.delete(k), text: () => JSON.stringify([...all]) };
};
const before = (['localStorage', 'sessionStorage'] as const).map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)] as const);
let shared = memory();
let own = memory();
test.beforeEach(() => {
  shared = memory();
  own = memory();
  Object.defineProperty(globalThis, 'localStorage', { value: shared, configurable: true });
  Object.defineProperty(globalThis, 'sessionStorage', { value: own, configurable: true });
});
test.afterAll(() => {
  for (const [name, was] of before) if (was) Object.defineProperty(globalThis, name, was);
  else delete (globalThis as Record<string, unknown>)[name];
});

test('held_words_stay_in_their_own_window', () => {
  held.holdText('one', 'only this window');
  setDraft('other', 'a draft'); // a save of all drafts
  flushDrafts();
  expect(shared.text()).toContain('a draft');
  expect(shared.text()).not.toContain('only this window');
  expect(own.text()).toContain('only this window');
  expect(held.takeHeld('one')).toBe('only this window'); // Edit or Delete
  expect(own.text()).not.toContain('only this window');
});

test('held_words_are_a_draft_after_a_reload', () => {
  held.holdText('two', 'held words');
  setDraft('two', 'typed since');
  held.restoreHeld(); // as the reloaded window does when it loads the module
  expect(getDraft('two')).toBe('held words\ntyped since');
  expect(shared.text()).toContain('held words'); // saved before its own copy goes
  expect(own.text()).not.toContain('held words');
  held.restoreHeld();
  expect(getDraft('two')).toBe('held words\ntyped since');
  held.takeHeld('two');
});

test('held_words_on_their_way_keep_the_copy_until_the_send_starts', () => {
  held.holdText('three', 'on its way');
  expect(held.takeHeld('three', true)).toBe('on its way');
  expect(own.text()).toContain('on its way'); // the send may still wait for a folder
  held.forgetHeld('three');
  expect(own.text()).not.toContain('on its way');
});

test('held_words_store_no_env_value', () => {
  held.holdText('four', 'claude mcp add my-server -e KEY=hunter2 -- npx my-server');
  expect(own.text()).toContain('my-server');
  expect(own.text()).not.toContain('hunter2');
  expect(held.takeHeld('four')).toContain('hunter2'); // the message itself is whole
});
