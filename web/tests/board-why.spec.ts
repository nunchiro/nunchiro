// Every reason that the core gives for a task's state has a plain sentence in the 8 languages. The reasons are read from the
// core's source, so a new one without a sentence fails here.
import fs from 'node:fs';
import path from 'node:path';
import { expect, test } from '@playwright/test';
import * as story from '../src/i18n/areas/board-story';
import type { T } from '../src/board/Board';
import { ACTOR_KEY, whyWords } from '../src/board/why';

const core = (file: string) => fs.readFileSync(path.resolve(import.meta.dirname, '../../crates/nunchiro-core/src', file), 'utf8').replace(/^\s*\/\/.*$/gm, '');
/** The functions that make a reason, by file. */
const MAKERS = { 'ledger/item_ops.rs': ['derive_item_status', 'needs_you_why', 'derive_wait', 'review_why'], 'board/items.rs': ['derive_code', 'last_result', 'derive_reason'] };
const bodies = Object.entries(MAKERS).flatMap(([file, names]) => names.map((name) => {
  const src = core(file);
  const at = src.search(new RegExp(`fn ${name}\\b`));
  expect(at, `${file} ${name}`).toBeGreaterThan(-1);
  return src.slice(at, src.indexOf('\n}\n', at));
}));

/** Words in those functions that are no reason: states, who acts next, notes, and parts of the lines below. */
const OTHER = ['done', 'dropped', 'needs_you', 'waiting', 'working', 'review', 'planned', 'owner', 'none', 'external', 'coordinator', 'writer', 'lead', 'reviewer', 'task', 'event', 'missing', 'failed', 'blocked', 'is missing', 'was dropped', ', ', 'after {ids}', 'PR #{num} checks'];
/** A line with a part from the task, as the core fills it. */
const FILLED: Record<string, string[]> = {
  'closed ({})': ['closed (merged)', 'closed (done)', 'closed (dropped)', 'closed (removed)'],
  'blocker {} {}': ['blocker t9 is missing', 'blocker t9 was dropped'],
  'waiting: {}': ['waiting: the vendor sends the key'],
  'blocked by {ids}': ['blocked by t9', 'blocked by t9, t10'],
  'PR #{num} checks pending': ['PR #12 checks pending'],
  'settled as {word}': ['settled as done', 'settled as failed', 'settled as blocked'],
};
const said = (table: Record<string, string>) => ((key: string, vars: Record<string, string> = {}) => table[key].replace(/\{(\w+)\}/g, (_, k) => vars[k])) as unknown as T;

test('board_why_every_reason: each reason in the core source has a plain sentence in 8 languages', () => {
  const lead = core('ledger/item_ops.rs').match(/const LEAD_WAIT: &str = "([^"]+)"/)![1];
  const literals = new Set([lead, ...bodies.flatMap((b) => [...b.matchAll(/"([^"]*)"/g)].map((m) => m[1]))]);
  const reasons = [...literals].filter((x) => !OTHER.includes(x)).flatMap((x) => FILLED[x] ?? [x]);
  expect(reasons.length).toBeGreaterThan(25);
  for (const [language, table] of Object.entries(story)) {
    const t = said(table);
    expect(reasons.filter((r) => whyWords(t, r) === r), language).toEqual([]);
    expect(reasons.map((r) => whyWords(t, r)).filter((r) => /\{|undefined/.test(r)), language).toEqual([]);
  }
  // A helper that the list above does not know could make a reason unseen.
  const known = Object.values(MAKERS).flat();
  const called = bodies.flatMap((b) => [...b.matchAll(/\b(\w+_why|\w+_reason|\w+_result|derive_wait)\(/g)].map((m) => m[1]));
  expect(called.filter((x) => !known.includes(x))).toEqual([]);
});

test('board_why_who_acts: each word that the core gives for who acts next has words', () => {
  const words = bodies.flatMap((b) => [...b.matchAll(/(?:next_actor|waits_for): (?:held\()?"(\w+)"/g)].map((m) => m[1])).concat(['task', 'event', 'reviewer', 'lead', 'writer']);
  expect(words.filter((x) => !(x in ACTOR_KEY))).toEqual([]);
});

test('board_why_parts: the parts from the task stand in the sentence, and an unknown reason keeps the words of the core', () => {
  const t = said(story.en);
  expect(whyWords(t, 'seat needs decision')).toBe('The worker needs your decision');
  expect(whyWords(t, 'blocker t9 was dropped')).toBe('It waits for task t9, which was dropped');
  expect(whyWords(t, 'blocked by t9, t10')).toBe('It waits for t9, t10 to finish');
  expect(whyWords(t, 'waiting: PR #3 checks pending')).toBe('It waits: PR #3 checks pending');
  expect(whyWords(t, 'a reason of a newer core')).toBe('a reason of a newer core');
  expect(whyWords(t, 'constructor')).toBe('constructor');
});
