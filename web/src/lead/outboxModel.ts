import { plain } from '../chat/pending';
import type { T } from '../tree/DecisionLine';
import type { OutboxEffect, OutboxLine } from '../types';

export const HELPER_OPS = new Set(['calendar_create', 'calendar_move', 'reminder_add', 'reminder_complete', 'shortcut_run']);
export const BODY_LABELS = new Set(['Body', 'Description', 'Notes', 'Input']);
const ZERO_DECIMAL_CURRENCIES = new Set(['JPY', 'KRW', 'VND', 'CLP', 'ISK']);

export const helperTitle = (op: string, a: Record<string, unknown>, t: T): string => {
  if (op === 'calendar_create') return t('outbox.card.titleEvent', { subject: plain(String(a.summary ?? '')) });
  if (op === 'calendar_move') return t('outbox.card.titleCalendarMove', { subject: plain(String(a.event_id ?? '')) });
  if (op === 'reminder_add') return t('outbox.card.titleReminderAdd', { title: plain(String(a.title ?? '')) });
  if (op === 'reminder_complete') return t('outbox.card.titleReminderComplete', { title: plain(String(a.title ?? a.reminder_id ?? '')) });
  return t('outbox.card.titleShortcutRun', { name: plain(String(a.name ?? '')) });
};

export const formatMoney = ([minor, currency]: [number, string]): string => {
  const code = plain(currency).trim().toUpperCase();
  if (ZERO_DECIMAL_CURRENCIES.has(code)) return `${minor} ${plain(currency)}`;
  return `${(minor / 100).toFixed(2)} ${plain(currency)}`;
};

export const reversibleLabel = (effect: OutboxEffect, t: T): { text: string; warn: boolean } => {
  if (effect.reversible === 'Yes') return { text: t('outbox.effect.reversibleYes'), warn: false };
  if (effect.reversible === 'No') return { text: t('outbox.effect.reversibleNo'), warn: true };
  return { text: t('outbox.effect.reversibleUndo', { n: effect.reversible.Undo }), warn: false };
};

export const isBodyLine = (line: OutboxLine): boolean => line.value.includes('\n') || BODY_LABELS.has(line.label);

export const shouldSuppressApproveKey = (effect: OutboxEffect | undefined, key: string): boolean =>
  effect?.reversible === 'No' && key === 'Enter';
