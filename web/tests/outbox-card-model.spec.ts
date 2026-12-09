// Pure unit tests for OutboxCard helper titles, currency formatting, and irreversible Enter guard. No page, no core.
import { expect, test } from '@playwright/test';
import fs from 'node:fs';
import { formatMoney, helperTitle, shouldSuppressApproveKey } from '../src/lead/outboxModel';
import type { OutboxEffect } from '../src/types';
import { makeT } from './i18n-tables';

const t = makeT('en', 'en');

test('helperTitle uses core argument keys for every helper operation', () => {
  expect(helperTitle('calendar_create', { summary: 'Quarterly review' }, t)).toContain('Quarterly review');
  expect(helperTitle('calendar_move', { event_id: 'evt-42', summary: 'ignored', eventId: 'ignored' }, t)).toContain('evt-42');
  expect(helperTitle('calendar_move', { event_id: 'evt-42', summary: 'ignored' }, t)).not.toContain('ignored');
  expect(helperTitle('reminder_add', { title: 'Renew passport' }, t)).toContain('Renew passport');
  expect(helperTitle('reminder_complete', { reminder_id: 'rem-9', title: 'Buy milk' }, t)).toContain('Buy milk');
  expect(helperTitle('reminder_complete', { reminder_id: 'rem-9' }, t)).toContain('rem-9');
  expect(helperTitle('reminder_complete', { reminderId: 'wrong-key' }, t)).not.toContain('wrong-key');
  expect(helperTitle('shortcut_run', { name: 'Morning Brief' }, t)).toContain('Morning Brief');
});

test('formatMoney formats standard 2-decimal and zero-decimal currencies accurately', () => {
  expect(formatMoney([1500, 'USD'])).toBe('15.00 USD');
  expect(formatMoney([0, 'EUR'])).toBe('0.00 EUR');
  expect(formatMoney([-255, 'GBP'])).toBe('-2.55 GBP');
  for (const code of ['JPY', 'KRW', 'VND', 'CLP', 'ISK']) {
    expect(formatMoney([1500, code])).toBe(`1500 ${code}`);
    expect(formatMoney([0, code])).toBe(`0 ${code}`);
  }
  expect(formatMoney([3000, 'jpy'])).toBe('3000 jpy');
});

test('irreversible cards suppress Enter quick-accept on the Approve button', () => {
  const irreversible: OutboxEffect = { target: 'shortcut:Morning Brief', reversible: 'No' };
  const reversible: OutboxEffect = { target: 'calendar:Work', reversible: 'Yes' };
  const undoable: OutboxEffect = { target: 'mail:alice@example.com', reversible: { Undo: 10 } };

  expect(shouldSuppressApproveKey(irreversible, 'Enter')).toBe(true);
  expect(shouldSuppressApproveKey(irreversible, ' ')).toBe(false);
  expect(shouldSuppressApproveKey(irreversible, 'Escape')).toBe(false);
  expect(shouldSuppressApproveKey(reversible, 'Enter')).toBe(false);
  expect(shouldSuppressApproveKey(undoable, 'Enter')).toBe(false);
  expect(shouldSuppressApproveKey(undefined, 'Enter')).toBe(false);

  const cardSrc = fs.readFileSync(new URL('../src/lead/OutboxCard.tsx', import.meta.url), 'utf8');
  expect(cardSrc).toContain('if (shouldSuppressApproveKey(ask.effect, e.key)) e.preventDefault()');
});
