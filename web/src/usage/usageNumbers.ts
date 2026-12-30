// What the Usage page may say about its numbers: active days, the weeks of 30 days and the average of the chart.
import type { Days, Detail, ProviderId, SeriesPoint, SplitTotals } from './UsageDetail';

/** `Detail.daily` has this many slots, and the last one is the last day of the range. */
const GRID_DAYS = 42;

/** The local day of this Mac, counted as the core counts it: days since 1970-01-01 in local time. */
export const localDay = (ms: number) => Math.floor((ms - new Date(ms).getTimezoneOffset() * 60_000) / 86_400_000);

/**
 * Active days in the answers of the chosen Macs (`macs` of them, some may be missing). Only an answer whose range ends
 * today counts: an old one speaks of other days. Null when nothing is known.
 */
export function activeDays(answers: Detail[], macs: number, days: Days, spot: ProviderId | null, today: number): { n: number; atLeast: boolean } | null {
  const present = answers.filter((d) => d.first_day + GRID_DAYS - 1 === today);
  if (days === '90') {
    // Weeks do not say which days were active, so several Macs give only a lower limit. An older core sends no days of one provider.
    const known = present.map((d) => (spot ? d.active_days_by_provider?.[spot] : d.active_days)).filter((n) => typeof n === 'number');
    return known.length > 0 ? { n: Math.max(...known), atLeast: macs > 1 } : null;
  }
  const withDays = present.filter((d) => d.series && d.series.length > 0);
  if (withDays.length === 0) return null;
  const active = new Set<number>();
  for (const b of withDays.flatMap((d) => d.series ?? [])) {
    if ((spot ? b[spot].tokens : b.claude.tokens + b.codex.tokens + b.antigravity.tokens) > 0) active.add(b.day);
  }
  return { n: active.size, atLeast: withDays.length < macs };
}

/** Two days since 1970 as one range in the form of the language, with a shared month once: "Dec 17–23". */
export function daySpan(from: number, to: number, lang: string | undefined = document.documentElement.lang || undefined): string {
  const [a, b] = [from, to].map((day) => new Date(day * 86_400_000));
  return new Intl.DateTimeFormat(lang, { month: 'short', day: 'numeric', timeZone: 'UTC' }).formatRange(a!, b!).replace(/\s*–\s*/, '–');
}

export const sumSplits = (list: SplitTotals[]): SplitTotals =>
  list.reduce(
    (acc, s) => ({ tokens: acc.tokens + s.tokens, cost_micro: acc.cost_micro + s.cost_micro, unpriced: acc.unpriced + s.unpriced }),
    { tokens: 0, cost_micro: 0, unpriced: 0 },
  );

/** Daily points as weeks of 7 days, the newest first: it ends today, so the oldest one is the short one. */
export function weekRows(series: SeriesPoint[]): SeriesPoint[] {
  const out: SeriesPoint[] = [];
  for (let end = series.length; end > 0; end -= 7) {
    const week = series.slice(Math.max(0, end - 7), end);
    const add = (of: (p: SeriesPoint) => number) => week.reduce((s, p) => s + of(p), 0);
    out.push({
      d: daySpan(week[0].day!, week[week.length - 1].day!),
      short: week[0].short,
      wknd: false,
      c: add((p) => p.c),
      x: add((p) => p.x),
      a: add((p) => p.a),
      total: add((p) => p.total),
      cSplit: sumSplits(week.map((p) => p.cSplit)),
      xSplit: sumSplits(week.map((p) => p.xSplit)),
      aSplit: sumSplits(week.map((p) => p.aSplit)),
      totSplit: sumSplits(week.map((p) => p.totSplit)),
    });
  }
  return out;
}

/**
 * The average of `vals`, the shown value of each point. With a missing price it is only a lower limit, and the point
 * with the highest known cost need not be the peak (`exact` false). Null when no price is known.
 */
export function averageOf(series: SeriesPoint[], vals: number[], spot: ProviderId | null, isCost: boolean): { value: number | null; exact: boolean } {
  const value = vals.length > 0 ? vals.reduce((a, b) => a + b, 0) / vals.length : 0;
  const of = { claude: 'cSplit', codex: 'xSplit', antigravity: 'aSplit' } as const;
  const { tokens, unpriced } = sumSplits(series.map((s) => s[spot ? of[spot] : 'totSplit']));
  if (!isCost || unpriced === 0) return { value, exact: true };
  return { value: unpriced >= tokens ? null : value, exact: false };
}
