// Page-free checks of what the Board claims: a receipt says who vouches for it, and unfinished work is never under Done.
import { expect, test } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import type { Card } from '../src/board/model';
import { ReceiptFacts } from '../src/board/DoneFacts';
import { bucketOf } from '../src/board/watch';
import { makeT } from './i18n-tables';

const item = (over: Partial<Card> = {}): Card => ({
  id: 't1', source: 'item', title: 'Item', note: '', session_id: null, project: null, column: 'done', state: 'done', stale: false,
  updated_at: 1, is_code_item: true, item_status: 'done', receipt: { sha: 'abcdef1234567', command: 'make check', result: 'ok' }, ...over,
});
const receipt = (by: Card['receipt_by']) => renderToStaticMarkup(createElement(ReceiptFacts, { t: makeT('en', 'en') as never, receipt: item().receipt!, by }));

test('receipt_by_core_is_verified_and_by_seat_is_not', () => {
  const core = receipt('core');
  expect(core).toContain('Verified by Nunchiro');
  expect(core).toContain('<svg');
  const seat = receipt('seat');
  expect(seat).toContain('not verified');
  expect(seat).not.toContain('Verified by Nunchiro');
  expect(seat).not.toContain('<svg');
});

test('a_receipt_of_no_known_origin_adds_no_proof_line', () => {
  expect(receipt(null)).toContain('make check · ok');
  expect(receipt(undefined)).not.toContain('brc-proof');
});

test('the_proof_line_shares_no_class_with_another_board_stylesheet', () => {
  const name = receipt('core').match(/<span class="([\w-]+)" data-receipt-by/)![1];
  const dir = path.resolve(import.meta.dirname, '../src/board');
  const styled = fs.readdirSync(dir).filter((f) => f.endsWith('.css') && new RegExp(`\\.${name}(?![\\w-])`).test(fs.readFileSync(path.join(dir, f), 'utf8')));
  expect(styled).toEqual(['board.css']);
});

test('unfinished_items_are_never_in_the_done_bucket', () => {
  // The states the core sends for work that stopped with no result, or with changes requested.
  for (const why of ['stopped with no result', 'changes requested', 'settled as failed', 'settled as blocked'])
    expect(bucketOf(item({ item_status: 'planned', state: 'idle', column: 'todo', receipt: null, why }), []), why).toBe('next');
  expect(bucketOf(item({ item_status: 'review', state: 'review', column: 'review' }), [])).toBe('done');
});
