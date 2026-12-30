// What the Usage page may not say: a week that mixes two countings, a calm sentence from a read that stopped early, one name
// for two accounts, and numbers that a late answer brings back. The core's answers are stood in for on the socket.
import type { Page } from '@playwright/test';
import type { Bucket, Detail } from '../src/usage/UsageDetail';
import { dedupeFleetLimits, mergeDetails } from '../src/usage/fleetMerge';
import { expect, test } from './fixtures';
import { accountRow as row, answer, macs, openUsagePage as openUsage, today, type Mac } from './usage-answers';

const MIN = 60_000;
const FLEET = 'nunchiro.usage.fleetCache.v1';
const spent = (usd: number, days = 30): Detail => answer(days, (p, back) => (p === 'claude' && back === 0 ? { tokens: 1000 * usd, cost_micro: usd * 1_000_000 } : undefined));
const recent = (r: ReturnType<typeof row>) => ({ ...r, weekly_at: r.limits_at });
const cost = (app: Page) => app.locator('#s-usage [data-mode="cost"]').click();
const changed = (app: Page) => app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:machines-changed')));
const headline = (app: Page) => app.locator('#s-usage .u5-headline-val');

/** 90 days as 13 weeks, with `usd` in the last one. The short week comes first; an older version has it at the end. */
function weeks(usd: number, older = false, ago = 0): Detail {
  const first = today() - ago - 89;
  const none = () => ({ tokens: 0, cost_micro: 0 });
  const series = Array.from({ length: 13 }, (_, w): Bucket => {
    const day = first + (older ? w * 7 : Math.max(0, w * 7 - 1));
    const span_days = w === (older ? 12 : 0) ? 6 : 7;
    return { start: day * 86_400, span_secs: span_days * 86_400, day, span_days, claude: w === 12 ? { tokens: 1000 * usd, cost_micro: usd * 1_000_000 } : none(), codex: none(), antigravity: none() };
  });
  return { ...spent(usd, 90), series };
}
const input = (machineId: string, detail: Detail) => ({ machineId, machineName: machineId, local: machineId === 'this-mac', detail });

test('usage_weeks_never_mixed: weeks with other limits stay out of the weeks, and the total keeps them', () => {
  const last = (d: Detail | null) => d!.series!.at(-1)!.claude.cost_micro / 1e6;
  const same = mergeDetails([input('this-mac', weeks(1)), input('mini', weeks(5))]);
  expect([last(same), same!.total.cost_micro / 1e6, same!.weeks_without]).toEqual([6, 6, undefined]);
  const older = mergeDetails([input('this-mac', weeks(1)), input('mini', weeks(5, true))]);
  expect([last(older), older!.total.cost_micro / 1e6, older!.weeks_without]).toEqual([1, 6, ['mini']]);
  // Kept numbers of an earlier day have other limits too.
  const kept = mergeDetails([input('this-mac', weeks(1)), input('mini', weeks(5, false, 2))]);
  expect([last(kept), kept!.total.cost_micro / 1e6, kept!.weeks_without]).toEqual([1, 6, ['mini']]);
  // Soon after midnight a Mac further west is still on the day before: its weeks start only 14 hours earlier, on other days.
  const west = weeks(5, false, 1);
  west.series = west.series!.map((b) => ({ ...b, start: b.start + 10 * 3600 }));
  const zones = mergeDetails([input('this-mac', weeks(1)), input('mini', west)]);
  expect([last(zones), zones!.total.cost_micro / 1e6, zones!.weeks_without]).toEqual([1, 6, ['mini']]);
  // A Mac that sends no weeks is named when it has numbers, also when it comes first.
  for (const series of [[], undefined]) {
    const bare = [input('mini', { ...spent(5, 90), series }), input('this-mac', weeks(1)), input('idle', { ...spent(0, 90), series })];
    const none = mergeDetails(bare);
    expect([last(none), none!.total.cost_micro / 1e6, none!.weeks_without]).toEqual([1, 6, ['mini']]);
    // No Mac sends weeks: each one with numbers is named.
    const all = mergeDetails([input('this-mac', { ...spent(1, 90), series }), ...bare.filter((i) => !i.local)]);
    expect([all!.total.cost_micro / 1e6, all!.weeks_without]).toEqual([6, ['this-mac', 'mini']]);
  }
  expect(mergeDetails([input('this-mac', spent(1)), input('mini', spent(5))])!.weeks_without, 'days are no weeks').toBeUndefined();
  // The same for a range of days.
  for (const days of [7, 30]) {
    const bare = mergeDetails([input('this-mac', spent(1, days)), input('mini', { ...spent(5, days), series: undefined }), input('idle', { ...spent(0, days), series: [] })]);
    expect([last(bare), bare!.total.cost_micro / 1e6, bare!.weeks_without], `${days} days`).toEqual([1, 6, ['mini']]);
  }
});

test('usage_partial_survives_the_merge: one account keeps the mark of each of its Macs, whichever number wins', () => {
  const at = Date.now();
  const base = row('claude', 80, 2);
  const mac = (machineId: string, partial: boolean, ago: number) => ({ machineId, machineName: machineId, local: machineId === 'this-mac', freshness: 'live' as const, cachedAt: at, fetchedAt: at, rows: [{ ...base, partial, limits_at: base.limits_at! - ago }], agyLimits: null });
  const marks = (...macs: ReturnType<typeof mac>[]) => dedupeFleetLimits(macs, at).accounts.map((a) => a.row.partial);
  expect(marks(mac('this-mac', false, 0), mac('mini', true, 60)), 'this Mac is newer').toEqual([true]);
  expect(marks(mac('this-mac', false, 60), mac('mini', true, 0)), 'the other Mac is newer').toEqual([true]);
  expect(marks(mac('mini', false, 0), mac('air', true, 60)), 'two linked Macs').toEqual([true]);
  expect(marks(mac('this-mac', false, 60), mac('mini', true, 30), mac('air', false, 0)), 'the one between').toEqual([true]);
  expect(marks(mac('this-mac', false, 0), mac('mini', false, 60))).toEqual([false]);
});

test('usage_weeks_name_the_mac: the page says which Mac is not in the weeks', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  let range = 30;
  const sent = (usd: number, older = false) => () => (range === 90 ? weeks(usd, older) : spent(usd));
  await macs(app, { rows: [row('claude', 80, 2)], detail: sent(1) }, { mini: { rows: [row('claude', 40, 5)], detail: sent(5, true) } });
  const root = await openUsage(app);
  await cost(app);
  range = 90;
  await root.locator('[data-days="90"]').click();
  await expect(headline(app)).toHaveText('$6.00');
  await expect(root.locator('.u5-bt tbody tr').first()).toContainText('$1.00');
  await expect(root.locator('[data-weeks-without]').first()).toContainText('mini');
  await expect(root.locator('.u5-peak-lbl'), 'the highest week is not known').toHaveCount(0);
  range = 30;
  await root.locator('[data-days="30"]').click();
  await expect(root.locator('[data-weeks-without]')).toHaveCount(0);
});

test('usage_partial_accounts: a read that stopped early says so on Limits and gives no calm sentence', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const here: Mac = { rows: [recent(row('claude', 80, 2))], detail: () => spent(1) };
  await macs(app, here, {});
  await app.clock.install();
  const root = await openUsage(app);
  const says = root.locator('[data-limits-answer]');
  await expect(says).toBeVisible();
  here.rows = [{ ...recent(row('claude', 80, 5)), partial: true }];
  await app.clock.fastForward(MIN + 1000);
  await expect(root).toContainText('Not every record was read');
  await expect(says).toHaveCount(0);
  // A limit that is reached is still said.
  here.rows = [{ ...recent(row('claude', 0, 2)), partial: true }];
  await app.clock.fastForward(MIN + 1000);
  await expect(says.getByRole('heading')).toContainText('has reached its weekly limit');
});

test('usage_partial_on_a_linked_mac: its account gives no calm sentence while that read is recent, and an old one ends', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const shared = row('claude', 80, 2);
  const here: Mac = { rows: [recent(shared)], detail: () => spent(1) };
  const mini: Mac = { rows: [{ ...recent({ ...shared, limits_at: shared.limits_at! - 60 }), partial: true }], detail: () => spent(1) };
  await macs(app, here, { mini });
  await app.clock.install();
  const root = await openUsage(app);
  const says = root.locator('[data-limits-answer]');
  await expect(root).toContainText('Claude · Default: Not every record was read');
  await expect(root.locator('[data-limit]').first()).toBeVisible();
  await expect(says).toHaveCount(0);
  // It goes offline. After more than 10 minutes its old read says nothing about the limits of the last 10 minutes.
  mini.offline = true;
  await changed(app);
  const later = Math.floor(Date.now() / 1000) + 12 * 60;
  here.rows = [{ ...shared, limits_at: later, weekly_at: later }];
  await app.clock.fastForward(12 * MIN);
  await expect(says.getByRole('heading')).toContainText('No limit reported in the last 10 minutes');
  await expect(root, 'the warning stays').toContainText('Claude · Default: Not every record was read');
});

test('usage_partial_elsewhere: an account without a recent limit keeps its warning and leaves the sentence', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await macs(app, { rows: [recent(row('claude', 80, 2))], detail: () => spent(1) }, { mini: { rows: [{ ...row('codex', 60, 5), partial: true }], detail: () => spent(1) } });
  const root = await openUsage(app);
  await expect(root).toContainText('Codex · Default: Not every record was read');
  await expect(root.locator('[data-limits-answer]').getByRole('heading')).toContainText('No limit reported in the last 10 minutes');
});

test('usage_two_antigravity_accounts: the answer names the Mac of each', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const seconds = Math.floor(Date.now() / 1000);
  const agy = (days: number) => ({ updated_at: seconds, groups: [{ name: 'Gemini Models', buckets: [{ id: 'g7', window: 'weekly' as const, left_pct: 0, resets_at: seconds + days * 86_400 }] }] });
  await macs(app, { rows: [], detail: () => spent(1), agy: agy(2) }, { mini: { rows: [], detail: () => spent(1), agy: agy(5) } });
  const root = await openUsage(app);
  const heading = async () => (await root.locator('[data-limits-answer] h2').innerText()).split(/\s+/).join(' ');
  await expect.poll(heading).toBe('Antigravity · Gemini · This Mac and Antigravity · Gemini · mini have reached a limit');
  await expect(root.locator('[data-limits-answer] li .nm')).toHaveText(['Antigravity · Gemini · This Mac', 'Antigravity · Gemini · mini']);
});

test('usage_two_accounts_of_one_name: the answer names the Mac of each and counts both', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const here: Mac = { rows: [recent(row('claude', 80, 2))], detail: () => spent(1) };
  await macs(app, here, { mini: { rows: [recent(row('claude', 0, 5))], detail: () => spent(1) } });
  await app.clock.install();
  const root = await openUsage(app);
  const heading = async () => (await root.locator('[data-limits-answer] h2').innerText()).split(/\s+/).join(' ');
  await expect.poll(heading).toBe('Claude · Default · mini has reached its weekly limit');
  here.rows = [recent(row('claude', 0, 2))];
  await app.clock.fastForward(MIN + 1000);
  await expect.poll(heading).toBe('Claude · Default · This Mac and Claude · Default · mini have reached a limit');
});

test('usage_failed_read_tried_again: a first read that failed is tried after a minute, and the linked Mac is asked too', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  let fails = true;
  await app.clock.install();
  const asked = await macs(app, { rows: [row('claude', 80, 2)], detail: () => (fails ? new Error('the disk is busy') : spent(1)) }, { mini: { rows: [row('claude', 40, 5)], detail: () => spent(3) } });
  await openUsage(app);
  await cost(app);
  await expect(headline(app)).toHaveText('$3.00');
  await expect.poll(() => asked.filter((a) => a.startsWith('here')).length).toBeGreaterThan(0);
  const before = asked.filter((a) => a.startsWith('mini')).length;
  fails = false;
  await app.clock.fastForward(MIN + 1000);
  await expect(headline(app)).toHaveText('$4.00');
  expect(asked.filter((a) => a.startsWith('mini')).length).toBeGreaterThan(before);
});

test('usage_slow_read_keeps_the_minute: a read that takes eight seconds does not cost the next turn', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  let answerNow = () => {};
  let slow = false;
  let used = 1;
  await app.clock.install();
  const asked = await macs(app, { rows: [row('claude', 80, 2)], detail: () => (slow ? new Promise<Detail>((done) => (answerNow = () => done(spent(used)))) : spent(used)) }, {});
  await openUsage(app);
  await cost(app);
  await expect(headline(app)).toHaveText('$1.00');
  slow = true;
  used = 2;
  const start = asked.length;
  await app.clock.runFor(MIN);
  await expect.poll(() => asked.length).toBe(start + 1);
  await app.clock.runFor(8000);
  answerNow();
  await expect(headline(app)).toHaveText('$2.00');
  slow = false;
  used = 3;
  await app.clock.runFor(MIN - 8000);
  await expect(headline(app)).toHaveText('$3.00');
});

for (const closed of [true, false])
  test(`usage_late_answer_${closed ? 'closed' : 'open'}: an answer after the link went brings no numbers back`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'alpha');
    let answerNow = () => {};
    const linked: Record<string, Mac> = { mini: { rows: [row('claude', 40, 5)], detail: () => new Promise<Detail>((done) => (answerNow = () => done(spent(3)))) } };
    const asked = await macs(app, { rows: [row('claude', 80, 2)], detail: () => spent(1) }, linked);
    await openUsage(app);
    await cost(app);
    await expect.poll(() => asked.filter((a) => a.startsWith('mini')).length).toBeGreaterThan(0);
    const kept = () => app.evaluate((key) => localStorage.getItem(key) ?? '', FLEET);
    await expect.poll(kept, 'its accounts are kept').toContain('mini');
    if (closed) await app.getByRole('button', { name: 'Close Settings' }).click();
    delete linked.mini;
    await changed(app);
    await expect.poll(kept).not.toContain('mini');
    answerNow();
    await app.waitForTimeout(1000);
    expect(await kept()).not.toContain('mini');
  });

test('usage_freshness_of_the_total: a Mac that is not in the total has no line about its age', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await macs(app, { rows: [row('claude', 80, 2), row('codex', 70, 3)], detail: () => spent(1) }, { mini: { rows: [row('codex', 40, 5)], detail: () => new Promise<Detail>(() => {}) } });
  const root = await openUsage(app);
  await cost(app);
  await expect(root.locator('[data-machine-cue="mini"]')).toHaveCount(1);
  await root.getByRole('combobox', { name: 'Account' }).selectOption({ label: 'Claude · Default' });
  await expect(headline(app)).toHaveText('$1.00');
  await expect(root.locator('[data-machine-cue]')).toHaveCount(0);
});

test('usage_days_of_a_mac_not_known: the page names a Mac that sent only its total', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await macs(app, { rows: [row('claude', 80, 2)], detail: () => spent(1, 7) }, { mini: { rows: [row('claude', 40, 5)], detail: () => ({ ...spent(5, 7), series: undefined }) } });
  const root = await openUsage(app);
  await cost(app);
  await root.locator('[data-days="7"]').click();
  await expect(headline(app)).toHaveText('$6.00');
  await expect(root.locator('[data-weeks-without]').first()).toHaveText('The chart leaves out mini: only its total is known. The total includes those numbers.');
});

/** Three accounts of this Mac: with more than two the page has its filter. */
const THREE = [row('claude', 80, 2), row('codex', 70, 3), { ...row('codex', 60, 4), id: 'second' }];
const session = { left_pct: 40, resets_at: Math.floor(Date.now() / 1000) + 3 * 3600 };
for (const [name, more, named] of [
  ['no limit to compare', { weekly: undefined, session, partial: true }, true],
  ['another reset', { partial: true }, false],
  ['a full read', { weekly: undefined, session }, false],
] as const)
  test(`usage_partial_read_and_the_account (${name}): a Mac is outside the chosen account only when its read shows that`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'alpha');
    await macs(app, { rows: THREE, detail: () => spent(1) }, { mini: { rows: [{ ...row('codex', 40, 6), ...more }], detail: () => spent(5) } });
    const root = await openUsage(app);
    await root.getByRole('combobox', { name: 'Account' }).selectOption({ label: 'Codex · Default · This Mac' });
    await cost(app);
    await expect(headline(app)).toHaveText('$1.00');
    const cue = root.locator('[data-machine-cue="mini"]');
    if (named) {
      await expect(cue).toContainText('mini: Not every record was read');
      await expect(root).toContainText('at least 1');
    } else {
      await expect(cue).toHaveCount(0);
      await expect(root).not.toContainText('at least 1');
    }
  });

for (const [name, here, there, named] of [
  ['this Mac', { weekly: undefined, session, partial: true }, {}, ['this-mac']],
  ['the linked Mac', { weekly: undefined, session }, { partial: true }, ['mini']],
  ['both Macs', { weekly: undefined, session, partial: true }, { partial: true }, ['this-mac', 'mini']],
  ['two accounts', { partial: true }, {}, []],
] as const)
  test(`usage_partial_read_names_its_mac (${name}): the line names the Mac of the read that stopped early, whichever account is chosen`, async ({ app, core }) => {
    core.shell(core.project('demo'), 'alpha');
    const rows = [row('claude', 80, 2), { ...row('codex', 70, 3), ...here }];
    await macs(app, { rows, detail: () => spent(1) }, { mini: { rows: [{ ...row('codex', 40, 6), ...there }], detail: () => spent(5) } });
    const root = await openUsage(app);
    await cost(app);
    for (const [mac, usd] of [['mini', '$5.00'], ['This Mac', '$1.00']] as const) {
      await root.getByRole('combobox', { name: 'Account' }).selectOption({ label: `Codex · Default · ${mac}` });
      await expect(headline(app)).toHaveText(usd);
      await expect(root.locator('[data-machine-cue]'), `the account of ${mac}`).toHaveCount(named.length);
      const lines = named.map((id) => `${id === 'mini' ? 'mini' : 'This Mac'}: Not every record was read`);
      await expect(root.locator('[data-machine-cue]'), `the account of ${mac}`).toContainText(lines);
      if (named.length > 0) await expect(root).toContainText('at least 1');
      else await expect(root).not.toContainText('at least 1');
    }
  });

test('usage_antigravity_of_the_chosen_mac: a linked Mac without a reading shows none of this Mac', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const seconds = Math.floor(Date.now() / 1000);
  const agy = { updated_at: seconds, groups: [{ name: 'Gemini Models', buckets: [{ id: 'g7', window: 'weekly' as const, left_pct: 90, resets_at: seconds + 5 * 86_400 }] }] };
  await macs(app, { rows: [recent(row('claude', 80, 2))], detail: () => spent(1), agy }, { mini: { rows: [{ ...row('codex', 60, 5), partial: true }], detail: () => spent(1) } });
  const root = await openUsage(app);
  await expect(root.locator('[data-limit="antigravity:local"]')).toContainText('90% left');
  await root.locator('[data-usage-machine-select]').selectOption('mini');
  await expect(root.locator('[data-limit^="codex:"]')).toHaveCount(1);
  await expect(root.locator('[data-limit^="claude:"]')).toHaveCount(0);
  await expect(root.locator('[data-limit="antigravity:local"]')).not.toContainText('90% left');
  await expect(root.locator('[data-limits-answer]')).toHaveCount(0);
});

test('usage_unread_mac_is_named: a Mac whose accounts were not read stays named until a read shows that it has another account', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const mini: Mac = { rows: [row('codex', 40, 5)], detail: () => spent(5), offline: true };
  await macs(app, { rows: THREE, detail: () => spent(1) }, { mini });
  const root = await openUsage(app);
  await root.getByRole('combobox', { name: 'Account' }).selectOption({ label: 'Claude · Default' });
  await cost(app);
  await expect(headline(app)).toHaveText('$1.00');
  await expect(root.locator('[data-machine-cue="mini"]')).toHaveText('mini · offline · no cached data');
  await expect(root).toContainText('at least 1');
  mini.offline = false;
  await changed(app);
  await expect(root.locator('[data-machine-cue]')).toHaveCount(0);
  await expect(headline(app)).toHaveText('$1.00');
  await expect(root).not.toContainText('at least 1');
});

test('usage_tooltip_inside_320: each value by keyboard stays inside the chart of a page of 320 px', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await macs(app, { rows: [row('claude', 80, 2)], detail: () => answer(7, () => ({ tokens: 1000, cost_micro: 1_000_000 })) }, {});
  const root = await openUsage(app);
  await cost(app);
  await root.locator('[data-days="7"]').click();
  await root.evaluate((e) => (e.style.width = '320px'));
  const chart = root.locator('.u5-chart-svg');
  await expect.poll(async () => (await chart.boundingBox())!.width).toBeLessThanOrEqual(320);
  await chart.focus();
  await app.keyboard.press('Home');
  const out: string[] = [];
  for (let i = 0; i < 7; i++) {
    const over = await root.locator('.u5-chart-tip').evaluate((tip) => {
      const [a, b] = [tip.getBoundingClientRect(), tip.closest('.u5-chart-box')!.getBoundingClientRect()];
      return { left: Math.round(a.left - b.left), right: Math.round(b.right - a.right) };
    });
    if (over.left < 0 || over.right < 0) out.push(`value ${i}: left ${over.left}, right ${over.right}`);
    await app.keyboard.press('ArrowRight');
  }
  expect(out).toEqual([]);
});
