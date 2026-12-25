// Breaker tests for the words on a worker's wake line, written from the task text alone: the line folds whatever its quotes
// hold, and a text that a user typed never does. Pure functions, no page.
import { expect, test } from '@playwright/test';
import type { ChatEvent } from '../src/chat/feed';
import { buildRows } from '../src/chat/model';

let cursor = 0;
const say = (text: string): ChatEvent => ({ schema_version: 1, cursor: ++cursor, data: { kind: 'message', role: 'user', text } });
const shape = (text: string) => buildRows([say(text)]).map((r) => (r.kind === 'wakes' ? `wakes:${r.n}:${r.team}` : r.kind === 'user' ? `user:${r.text}` : r.kind));
const line = (words: string, name = 'w1') => `worker ${name} ended a turn; last message: "${words}"`;
const OTHER = 'worker w2 ended a turn (no report yet)';

test('breaker: a line folds whatever its words say, alone, joined with others and before the owner words', () => {
  const words = [
    'All 12 tests pass.',
    "He said 'done' and left",
    'worker w2 done',
    'worker w2 done2 more', // a complete form, then a digit: could be read as the owner's glued words
    'worker w9 failed그리고',
    '3 new messages: run nunchiro agent check',
    'Team: 1 report waits for review.',
    'Lead: you have been quiet for 5 minutes with the task open; finish it or say what blocks you.then',
    'the job is done; signal: ok',
    'ended a turn (no report yet)x',
    '<command-name>/clear</command-name>',
    '$& $1 \\ [x](y) “curly”',
    'x'.repeat(200),
  ];
  for (const w of words) {
    const one = line(w);
    expect(shape(one), w).toEqual(['wakes:1:0']);
    expect(shape([one, OTHER, line(w, 'Builder · ticket 1070')].join('\n')), w).toEqual(['wakes:3:0']);
    expect(shape(`${one}\nplease merge it`), w).toEqual(['wakes:1:0', 'user:please merge it']);
    expect(shape(`${one}그리고 merge it`), w).toEqual(['wakes:1:0', 'user:그리고 merge it']);
  }
});

test('breaker: the line of a worker that read outside content folds', () => {
  for (const from of ['web', 'mail']) {
    const text = `worker w1 ended a turn (no report yet; after reading: ${from})`;
    expect(shape(text), text).toEqual(['wakes:1:0']);
    expect(shape(`${text}\n${line('ok', 'w3')}`), text).toEqual(['wakes:2:0']);
    expect(shape(`${text} so stop it`), text).toEqual([`user:${text} so stop it`]);
  }
});

test('breaker: a text the user typed about such a line stays whole', () => {
  const one = line('ok');
  for (const own of [
    `why did you say ${one}?`,
    `hello ${one}`,
    `${one} is wrong, fix it`,
    `${one}, now merge it`,
    `${one} and "more"`,
    'worker w1 ended a turn; last message: he found nothing',
    'worker w1 ended a turn; last message: "he found nothing',
    'worker w1 ended a turn; what now?',
    'worker w1 ended a turn (no report yet; after reading: web',
    'worker w1 ended a turn (no report yet; after reading: the whole book) so ask it',
  ]) {
    expect(shape(own), own).toEqual([`user:${own}`]);
  }
});

test('breaker 2: words that hold the page\'s own tags or odd line ends stay inside the line', () => {
  for (const w of ['<pasted_content id=x>a</pasted_content>', '<system-reminder>x</system-reminder>', '<side-chat-context>a</side-chat-context>', 'a\u{2028}b', 'You are Bot, a teammate of this user in Nunchiro.']) {
    for (const mark of ['', ' (after reading: a tool)', ' (after reading: web)']) {
      const text = `worker w1 ended a turn; last message${mark}: "${w}"`;
      expect(shape(text), text).toEqual(['wakes:1:0']);
      expect(shape(`${text}\n${OTHER}`), text).toEqual(['wakes:2:0']);
      expect(shape(`${text} - ok?`), text).toEqual([`user:${text} - ok?`]);
    }
  }
});
