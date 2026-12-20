// How the card detail reads an agent's note (board/DoneText.tsx). Page free.
import { expect, test } from '@playwright/test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { blocksOf, DoneText } from '../src/board/DoneText';

const text = (note: string) => blocksOf(note).map((b) => (b.kind === 'p' ? b.spans.map((s) => s.text).join('') : b.items.map((i) => [i.mark, i.spans.map((s) => s.text).join('')].filter(Boolean).join(' '))));

test('done_text_lists: numbers on their own lines, in one line, wrapped or apart; bullets; plain words', () => {
  expect(text('1. a\n2. b')).toEqual([['1. a', '2. b']]);
  expect(text('1) a 2) b')).toEqual([['1) a', '2) b']]);
  expect(text('Done: 1. a. 2. b.')).toEqual(['Done:', ['1. a.', '2. b.']]);
  expect(text('1. a\n   more\n\n2. b\nafter')).toEqual([['1. a\nmore', '2. b'], 'after']);
  expect(text('- a\n* b\n• c • d')).toEqual([['a', 'b', 'c', 'd']]);
  expect(text('one\ntwo\n\nthree')).toEqual(['one\ntwo', 'three']);
  expect(text('')).toEqual([]);
});

test('done_text_prose_stays_prose: versions, arrows, dashes and a lone number in a sentence make no list', () => {
  for (const s of ['Fixed in version 1. Then shipped', 'v1.2.3 is out', '-> Result. Passed', 'a - b - c', '12 passed', 'took 1.5 s']) expect(text(s)).toEqual([s]);
});

test('done_text_code_and_marks: code keeps its own characters, other marks come off, an open backtick stays', () => {
  expect(blocksOf('Run `__a__ 1. b 2. c` **now**')).toEqual([{ kind: 'p', spans: [{ text: 'Run ' }, { text: '__a__ 1. b 2. c', code: true }, { text: ' now' }] }]);
  expect(text('an `open tick')).toEqual(['an `open tick']);
  // A character the parser uses for itself, typed in a note, never names a code span.
  expect(text('\uE0000\uE001 `x`')).toEqual(['0 x']);
});

test('done_text_is_never_markup: tags in a note, in words or code, are escaped', () => {
  const html = renderToStaticMarkup(createElement(DoneText, { text: '<img src=x onerror=1> `<script>`' }));
  expect(html).toContain('&lt;img src=x onerror=1&gt;');
  expect(html).toContain('<code>&lt;script&gt;</code>');
});

test('done_text_is_bounded: a 64 KiB note is read in under 200 ms, with no word lost', () => {
  const size = 64 * 1024;
  for (const unit of ['`', '• ', '1. ', '[', ' 1', '`a` ', '- x\n', '\n']) {
    const note = unit.repeat(size / unit.length);
    const from = performance.now();
    blocksOf(note);
    expect(performance.now() - from, JSON.stringify(unit)).toBeLessThan(200);
  }
  expect(text('x'.repeat(size))).toEqual(['x'.repeat(size)]);
});
