// Small truths of the Usage page: an account filter that names one Mac's account, an open page that renews Cost and Tokens,
// two windows that keep numbers in one storage, and the kept numbers of a Mac that is no longer linked.
import type { AccountUsage, Detail } from '../src/usage/UsageDetail';
import { expect, openWindow, test } from './fixtures';
import { accountRow as row, answer, macs, openUsagePage as openUsage, type Mac } from './usage-answers';

const MIN = 60_000;
const KEPT = 'nunchiro.usage.last.v1';
const FLEET = 'nunchiro.usage.fleetCache.v1';
/** Claude used `usd` dollars on the last day. */
const spent = (usd: number, days = 30): Detail => answer(days, (p, back) => (p === 'claude' && back === 0 ? { tokens: 1000 * usd, cost_micro: usd * 1_000_000 } : undefined));

test('usage_account_filter_of_two_macs: "Default" of the other Mac is its own choice and shows only its numbers', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const asked = await macs(app, { rows: [row('claude', 80, 2), row('codex', 70, 3)], detail: () => spent(10) }, { mini: { rows: [row('claude', 40, 5)], detail: () => spent(3) } });
  const root = await openUsage(app);
  const pick = root.getByRole('combobox', { name: 'Account' });
  await expect(pick.locator('option')).toHaveCount(4);
  const values = await pick.locator('option').evaluateAll((all) => all.map((o) => (o as HTMLOptionElement).value));
  expect(new Set(values).size, values.join(' | ')).toBe(4);
  const labels = await pick.locator('option').allTextContents();
  expect(new Set(labels).size, labels.join(' | ')).toBe(4);

  await pick.selectOption({ label: 'Claude · Default · mini' });
  const accounts = root.locator('[data-limit]');
  await expect(accounts).toHaveCount(1);
  await expect(accounts).toContainText('40%');
  await root.locator('[data-mode="cost"]').click();
  await expect(root.locator('.u5-headline-val')).toHaveText('$3.00');
  expect(asked).toContain('mini claude:own');

  await pick.selectOption({ label: 'Claude · Default · This Mac' });
  await expect(root.locator('.u5-headline-val')).toHaveText('$10.00');
  await pick.selectOption({ label: 'All accounts' });
  await expect(root.locator('.u5-headline-val')).toHaveText('$13.00');
});

test('usage_account_on_two_macs: one account that both Macs use is one choice with the numbers of both', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const same = row('claude', 80, 2);
  await macs(app, { rows: [same, row('codex', 70, 3), { ...row('claude', 20, 6), id: 'work-1' }], detail: () => spent(10) }, { mini: { rows: [same], detail: () => spent(3) } });
  const root = await openUsage(app);
  const pick = root.getByRole('combobox', { name: 'Account' });
  await expect(pick.locator('option')).toHaveCount(4);
  await pick.selectOption({ label: 'Claude · Default' });
  await root.locator('[data-mode="cost"]').click();
  await expect(root.locator('.u5-headline-val')).toHaveText('$13.00');
});

test('usage_open_page_renews: Cost and Tokens take new numbers of both Macs each minute, and ask nothing on Limits', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  let used = 1;
  const mac = (rows: AccountUsage[]): Mac => ({ rows, detail: () => spent(used) });
  await app.clock.install();
  const asked = await macs(app, mac([row('claude', 80, 2)]), { mini: mac([row('claude', 40, 5)]) });
  const root = await openUsage(app);
  await expect(root.locator('[data-limit]').first()).toBeVisible();
  await expect.poll(() => asked.length).toBeGreaterThanOrEqual(2);
  const before = asked.length;
  await app.clock.fastForward(MIN + 1000);
  await expect(root.locator('.u5-updated')).toBeVisible();
  expect(asked.length, 'no question for numbers that the page does not show').toBe(before);

  used = 2;
  await root.locator('[data-mode="cost"]').click(); // the kept numbers are over a minute old
  await expect(root.locator('.u5-headline-val')).toHaveText('$4.00');
  used = 5;
  await app.clock.fastForward(MIN + 1000);
  await expect(root.locator('.u5-headline-val')).toHaveText('$10.00');
  await expect(root.locator('[data-machine-cue]')).toHaveCount(0);
});

test('usage_two_windows_keep: a window that saves its numbers leaves the newer ones of another window', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await macs(app, { rows: [row('claude', 80, 2)], detail: () => spent(1) }, {});
  const root = await openUsage(app);
  await root.locator('[data-mode="cost"]').click();
  await expect(root.locator('.u5-headline-val')).toHaveText('$1.00');
  const kept = () => app.evaluate((key) => JSON.parse(localStorage.getItem(key) ?? '{}') as { rows?: { weekly?: { left_pct: number } }[]; details?: [string, { updated: number }][] }, KEPT);
  await expect.poll(async () => (await kept()).details?.length).toBeGreaterThan(0);
  // The other window read the range of 7 days a moment ago.
  await app.evaluate(([key, detail]) => {
    const k = JSON.parse(localStorage.getItem(key as string)!);
    k.details = [['{"days":7}', { detail, updated: Date.now() + 1 }], ...k.details];
    localStorage.setItem(key as string, JSON.stringify(k));
  }, [KEPT, spent(9, 7)] as const);
  await root.getByRole('button', { name: 'Refresh usage' }).click();
  const at = (await kept()).details?.find(([q]) => q === '{"days":30}')?.[1].updated ?? 0;
  await expect.poll(async () => (await kept()).details?.find(([q]) => q === '{"days":30}')?.[1].updated ?? 0).toBeGreaterThanOrEqual(at);
  await root.locator('[data-days="1"]').click();
  await expect.poll(async () => (await kept()).details?.some(([q]) => q === '{"days":1}')).toBe(true);
  expect((await kept()).details!.map(([q]) => q)).toContain('{"days":7}');
});

test('usage_kept_numbers_of_an_unlinked_mac: they go also when the Usage page is closed', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  const mini: Mac = { rows: [row('claude', 40, 5)], detail: () => spent(3) };
  await macs(app, { rows: [row('claude', 80, 2)], detail: () => spent(1) }, { mini });
  await app.addInitScript(([key, detail]) => localStorage.setItem(key as string, JSON.stringify({ v: 1, accounts: [], details: ['mini', 'old-box'].map((m) => ({ key: `${m}|30|mac|`, cachedAt: Date.now(), detail })) })), [FLEET, spent(3)] as const);
  await openWindow(app);
  const kept = () => app.evaluate((key) => localStorage.getItem(key) ?? '', FLEET);
  await expect.poll(kept, 'a forgotten Mac is gone, so a new one with its name starts empty').not.toContain('old-box');
  expect(await kept()).toContain('mini');
});
