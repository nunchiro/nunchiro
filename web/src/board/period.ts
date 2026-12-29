// The period of Done: today, the last 7 or 30 days, or a first and a last day. A day is a local calendar day, from midnight
// to midnight. Days are counted with the calendar and never as 24 hours: a day has 23 or 25 hours when the clocks change.
export interface DayRange {
  /** Local days, YYYY-MM-DD; both count whole. */
  from: string;
  to: string;
}
export type Period = 1 | 7 | 30 | DayRange;
export const DAYS = [1, 7, 30] as const;

const two = (n: number) => String(n).padStart(2, '0');
export const dayOf = (d: Date) => `${String(d.getFullYear()).padStart(4, '0')}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
export function dateOf(day: string, plus = 0): Date {
  const [y, m, d] = day.split('-').map(Number);
  return new Date(y, m - 1, d + plus);
}
export const addDays = (day: string, n: number) => dayOf(dateOf(day, n));
/** The same day of another month, or that month's last day when it is shorter. */
export function addMonths(day: string, n: number): string {
  const d = dateOf(day);
  const last = new Date(d.getFullYear(), d.getMonth() + n + 1, 0);
  return dayOf(d.getDate() < last.getDate() ? new Date(last.getFullYear(), last.getMonth(), d.getDate()) : last);
}
/** The days of the month that holds `day`, and the empty cells before the first in a week that starts on Monday. */
export function monthOf(day: string): { blanks: number; days: string[] } {
  const d = dateOf(day);
  const first = new Date(d.getFullYear(), d.getMonth(), 1);
  const n = new Date(d.getFullYear(), d.getMonth() + 1, 0).getDate();
  return { blanks: (first.getDay() + 6) % 7, days: Array.from({ length: n }, (_, i) => addDays(dayOf(first), i)) };
}

/** The first moment of the last `days` days, today as the first of them. */
export const daysBack = (days: number, now: number) => dateOf(dayOf(new Date(now)), 1 - days).getTime();

/** The first moment of the period, and the first moment after it. */
export function limits(period: Period, now: number): { start: number; end: number } {
  if (typeof period === 'object') return { start: dateOf(period.from).getTime(), end: dateOf(period.to, 1).getTime() };
  return { start: daysBack(period, now), end: dateOf(dayOf(new Date(now)), 1).getTime() };
}

const isDay = (x: unknown): x is string => typeof x === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(x) && dayOf(dateOf(x)) === x;
/** A saved period, or null when nothing good was saved. */
export function parsePeriod(x: unknown): Period | null {
  if (DAYS.includes(x as 1)) return x as Period;
  const { from, to } = (x && typeof x === 'object' ? x : {}) as Record<string, unknown>;
  return isDay(from) && isDay(to) && from <= to ? { from, to } : null;
}
