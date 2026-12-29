// The numbers of the Usage page say what is known: active days, weeks of 30 days, and the cost average without a price.
import { expect, test } from './fixtures';
import { answer, openUsage, short, today } from './usage-answers';

const one = { tokens: 1000, cost_micro: 1_000_000 };
/** The days of a week, with the month once when it is the same: "Dec 17–23". */
const span = (a: number, b: number) => {
  const [from, to] = [short(a), short(b)];
  return from.split(' ')[0] === to.split(' ')[0] ? `${from}–${to.split(' ')[1]}` : `${from}–${to}`;
};
/** This Mac: Claude on the last three days, Codex today. In 90 days it was active on 40 days. */
const mine = (days: number) =>
  answer(days, (p, back) => ((p === 'claude' && back < 3) || (p === 'codex' && back === 0) ? one : undefined), days === 90 ? { active_days: 40, active_days_by_provider: { claude: 38, codex: 5, antigravity: 0 } } : {});

test('usage_active_days_belong_to_the_shown_provider', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  // The other Mac has an older core: it does not send the days of each provider.
  const book = (days: number) => answer(days, (p, back) => (p === 'claude' && back === 5 ? one : undefined), days === 90 ? { active_days: 60 } : {});
  const root = await openUsage(app, mine, [{ machine: 'book', detail: book }]);
  const sub = root.locator('.u5-headline-sub');
  await expect(root.locator('.u5-headline-val')).toHaveText('$5.00');
  await expect(sub).toContainText(' · 4/30 active days');
  await root.locator('[data-spot="codex"]').click();
  await expect(sub).toContainText(' · 1/30 active days');

  await root.locator('[data-days="90"]').click();
  await expect(sub).toContainText(' · at least 5/90 active days');
  await root.locator('[data-spot-clear]').click();
  await expect(sub).toContainText(' · at least 60/90 active days');

  await root.locator('[data-usage-machine-select]').selectOption('this-mac');
  await expect(sub).toContainText(' · 40/90 active days');
  await root.locator('[data-spot="claude"]').click();
  await expect(sub).toContainText(' · 38/90 active days');
  await root.locator('[data-usage-machine-select]').selectOption('book');
  await expect(sub).toHaveText('1k tokens · 1 session');
});

test('usage_active_days_of_an_old_answer_do_not_count', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const old = (days: number) => answer(days, () => one, {}, 10);
  const root = await openUsage(app, mine, [{ machine: 'attic', detail: old }]);
  const sub = root.locator('.u5-headline-sub');
  await expect(sub).toContainText(' · at least 3/30 active days');
  await root.locator('[data-days="90"]').click();
  await expect(sub).toContainText(' · at least 40/90 active days');
  await root.locator('[data-usage-machine-select]').selectOption('attic');
  await expect(sub).toHaveText('270k tokens · 3 sessions');
});

test('usage_weeks_of_30_days_have_7_days_and_end_today', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const root = await openUsage(app, (days) => answer(days, (p) => (p === 'claude' ? one : undefined)));
  const rows = root.locator('table.u5-bt tbody tr');
  await expect(root.locator('[data-gran="week"]')).toHaveAttribute('aria-pressed', 'true');
  await expect(rows).toHaveCount(5);
  await expect(rows.first()).toContainText(span(today() - 6, today()));
  await expect(rows.first()).toContainText('$7.00');
  await expect(rows.last()).toContainText(span(today() - 29, today() - 28));
  await expect(rows.last()).toContainText('$2.00');
});

test('usage_average_without_a_price_is_a_lower_limit_and_has_no_peak', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  // 30 USD of Claude in 30 days, and one Codex day with a model that has no price.
  const unknown = { tokens: 500, cost_micro: 0, unpriced: 500 };
  const root = await openUsage(app, (days) => answer(days, (p, back) => (p === 'claude' ? one : p === 'codex' && back === 4 ? unknown : undefined)));
  const svg = root.locator('svg.u5-chart-svg');
  for (const kind of ['trend', 'bars']) {
    await root.locator(`[data-chart="${kind}"]`).click();
    await expect(svg.locator('.u5-avg-lbl')).toContainText('≥$1.00/d');
    await expect(svg.locator('.u5-avg-lbl title')).toHaveText('Some tokens have no list price');
    await expect(svg.getByText('Avg', { exact: true })).toBeVisible();
    await expect(svg).toHaveAttribute('aria-label', /\. Average ≥\$1\.00\/d\. /);
    await expect(svg).not.toHaveAttribute('aria-label', /Peak/);
    await expect(svg.locator('.u5-peak-lbl')).toHaveCount(0);
  }
  // Every price of Claude is known.
  await root.locator('[data-spot="claude"]').click();
  await expect(svg.locator('.u5-avg-lbl')).toHaveText('$1.00/d');
  await expect(svg.locator('.u5-peak-lbl')).toContainText('$1.00');
  await expect(svg).toHaveAttribute('aria-label', /Peak \$1\.00 · .+, average \$1\.00\/d\. /);
  // No price of Codex is known.
  await root.locator('[data-spot="codex"]').click();
  await expect(svg.locator('.u5-avg-lbl')).toContainText('—');
  await expect(svg.locator('.u5-peak-lbl')).toHaveCount(0);
  await expect(svg.locator('.u5-avg-line')).toHaveCount(0);
  // Tokens need no price.
  await root.locator('[data-mode="tokens"]').click();
  await expect(svg.locator('.u5-peak-lbl')).toContainText('500');
  await expect(svg).not.toContainText('≥');
});
