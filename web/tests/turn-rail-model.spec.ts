// The chat turn rail's pure half: which rows are turns, what each preview says, and which slice of them is drawn.
import { expect, test } from '@playwright/test';
import type { Row, Tool } from '../src/chat/model';
import { heldStart, snippet, turnsOf, windowSize, windowStart } from '../src/chat/turnRail';

const user = (key: number, text: string): Row => ({ kind: 'user', key, text, images: [] });
const reply = (key: number, text: string): Row => ({ kind: 'assistant', key, text });
const edit = (key: number, tool_id: string): Row => ({
  kind: 'diff',
  key,
  edit: { kind: 'edit', tool_id, path: 'a.ts', added: 1, removed: 0, hunks: ['+a'] },
  tool: { key, use: { kind: 'tool_use', tool_id, name: 'Edit', input: {} } } as Tool,
});

test('turns: one per user message, with its row index, key and last reply', () => {
  const rows: Row[] = [
    reply(1, 'greeting before any message'),
    user(2, 'first\n  question'),
    reply(3, 'working on it'),
    { kind: 'thinking', key: 4, text: 'private' },
    { kind: 'final', key: 5, text: '**Done.** See `a.ts`.' },
    user(6, 'second'),
    { kind: 'assistant', key: 7, text: 'a progress note', note: true },
  ];
  expect(turnsOf(rows, false)).toEqual([
    { index: 1, key: 2, prompt: 'first question', reply: 'Done. See a.ts.', needsYou: false },
    { index: 5, key: 6, prompt: 'second', reply: '', needsYou: false },
  ]);
});

test('turns: an image-only message is a turn with an empty prompt; an agent image is not', () => {
  const image = { kind: 'image' as const, role: 'user' as const, source: { type: 'base64', media_type: 'image/png' } };
  const rows: Row[] = [
    { kind: 'image', key: 1, role: 'user', images: [image] },
    { kind: 'image', key: 2, role: 'assistant', images: [{ ...image, role: 'assistant' as const }] },
    reply(3, 'a chart'),
  ];
  expect(turnsOf(rows, false)).toEqual([{ index: 0, key: 1, prompt: '', reply: 'a chart', needsYou: false }]);
});

test('turns: a reply to an automatic wake is not the reply to the message before it', () => {
  const rows: Row[] = [user(1, 'start the workers'), reply(2, 'started'), { kind: 'wakes', key: 3, n: 1, team: 1 }, reply(4, 'a worker finished')];
  expect(turnsOf(rows, false)[0].reply).toBe('started');
});

test('turns: needs-you marks the turn holding an answerable card, and the last turn while the session asks', () => {
  const rows: Row[] = [user(1, 'edit a file'), edit(2, 'u1'), user(3, 'and then'), reply(4, 'ok')];
  expect(turnsOf(rows, false).map((t) => t.needsYou)).toEqual([false, false]);
  expect(turnsOf(rows, false, new Map([['u1', {}]])).map((t) => t.needsYou)).toEqual([true, false]);
  expect(turnsOf(rows, true).map((t) => t.needsYou)).toEqual([false, true]);
  expect(turnsOf([], true)).toEqual([]);
});

test('snippet: markdown marks go, words and identifiers stay', () => {
  expect(snippet('## Result\n\n- [x] fixed [the link](https://example.invalid) in *two* places\n> quoted __bold__ and _soft_\n1. step')).toBe('Result fixed the link in two places quoted bold and soft step');
  expect(snippet('Before\n```ts\nconst a = 1;\n```\nAfter `snake_case_name` stays; 2 * 3 * 4 too')).toBe('Before After snake_case_name stays; 2 * 3 * 4 too');
  expect(snippet('| Name | Count |\n|---|---:|\n| rows | 3 |')).toBe('Name Count rows 3');
  expect(snippet('```sh\nan unclosed fence')).toBe('');
  expect(snippet('bidi\u202e and zero\u200bwidth')).toBe('bidi and zerowidth');
  expect(snippet('x'.repeat(5000)).length).toBeLessThanOrEqual(300);
});

test('window: 12 to 28 ticks from the pane height, 32 only on a tall pane', () => {
  expect([0, 200, 260, 308, 700, 999, 1000, 2000].map(windowSize)).toEqual([12, 12, 20, 28, 28, 28, 32, 32]);
});

test('window: everything up to the size, then a slice centred on the active turn and held inside the ends', () => {
  expect(windowStart(2, 28, 1)).toBe(0);
  expect(windowStart(28, 28, 27)).toBe(0);
  expect(windowStart(45, 28, 0)).toBe(0);
  expect(windowStart(45, 28, 14)).toBe(0);
  expect(windowStart(45, 28, 20)).toBe(6);
  expect(windowStart(45, 28, 31)).toBe(17);
  expect(windowStart(45, 28, 44)).toBe(17);
});

test('window held: an arrow press slides an off-centre slice one turn, moves a centred one as before, and keeps the active turn drawn', () => {
  // Held off centre after a click: one turn per press, also where a centred slice would sit at an end.
  expect(heldStart(45, 28, 6, 9, 8)).toBe(5);
  expect(heldStart(80, 28, 40, 40, 39)).toBe(39);
  expect(heldStart(80, 28, 40, 40, 41)).toBe(41);
  // Still centred: at an end it does not move.
  expect(heldStart(45, 28, 17, 44, 43)).toBe(17);
  // The new active turn would leave the slice, which follows it.
  expect(heldStart(45, 28, 10, 37, 38)).toBe(11);
  expect(heldStart(20, 28, 0, 5, 4)).toBe(0);
});
