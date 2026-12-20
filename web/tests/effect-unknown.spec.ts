// An outward action that a crash cut in the middle: its card in Needs you says what it was, for which target and when,
// and that Nunchiro does not know whether it happened. Both buttons settle it in the core's effect store, as
// `nunchiro life reconcile` does. Nothing real is called: the store's file holds an action as the core writes it before
// it sends one off, and the restarted core reads it.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { stripAbove, type Core, expect, nunchiro, openWindow, test } from './fixtures';
import { cardsInThisFile } from './digest-cards';
import { owner } from './leader-990';

cardsInThisFile(test);
test.beforeEach(({ core }) => stripAbove(core)); // the default window has no tray

const FILE = 'outbox-effects.json';
type Stored = { id: string; resource: string; state: Record<string, unknown>; reconciled: boolean };
const record = (id: string, op: string, resource: string) => ({ id, resource, op, args_hash: 'a', binding_hash: 'b', epoch: 1, state: { Executing: { started_at: Date.now() - 2 * 3_600_000 } }, reconciled: false });
/** The actions were on their way when the core went away; the restarted core does not know how they ended. */
async function cutInTheMiddle(app: Page, core: Core, records: ReturnType<typeof record>[]) {
  core.run(['serve', 'stop', '--yes'], 10_000);
  fs.writeFileSync(path.join(core.home, FILE), JSON.stringify({ version: 1, last_wall_ms: Date.now() - 3_600_000, records }), { mode: 0o600 });
  await core.restart();
  await app.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, core.boot());
}
const stateOf = (core: Core, id: string) => Object.keys((JSON.parse(fs.readFileSync(path.join(core.home, FILE), 'utf8')).records as Stored[]).find((r) => r.id === id)!.state)[0];
const card = (app: Page, text: string) => app.locator('.dw [data-unknown-result]').filter({ hasText: text });

test('effect_unknown_card: says what, for which target and when; "It happened" and "It did not" settle it and the card goes', async ({ app, core }) => {
  core.shell(core.project('demo'), 'main');
  await cutInTheMiddle(app, core, [record('eff-yes', 'calendar_create', 'calendar:Work'), record('eff-no', 'shortcut_run', 'shortcut:Morning Brief')]);
  await openWindow(app);
  await app.locator('#icon-decisions').click();
  const yes = card(app, 'calendar:Work');
  await expect(yes).toHaveAccessibleName('Did this happen? New calendar event');
  await expect(yes.locator('[data-target]')).toHaveText('Target: calendar:Work');
  await expect(yes.locator('.tm')).toHaveText(/^(today|yesterday) \d+:\d\d\s[AP]M$/);
  await expect(yes).toContainText('does not know whether it happened');
  await expect(yes).toContainText('Other actions on the same target wait until you answer');
  expect(stateOf(core, 'eff-yes')).toBe('Unknown');
  await yes.getByRole('button', { name: 'It happened', exact: true }).click();
  await expect(yes).toHaveCount(0);
  expect(stateOf(core, 'eff-yes')).toBe('Applied');
  const no = card(app, 'shortcut:Morning Brief');
  // The strip names no session (none asked) and offers no answer: "It did not" is never a Not now there.
  const strip = app.locator('.qstrip').filter({ hasText: 'shortcut:Morning Brief' });
  await expect(strip).toContainText('Outbox · action');
  await expect(strip.getByRole('button', { name: /not now|dismiss|allow/i })).toHaveCount(0);
  await expect(no).toHaveAccessibleName('Did this happen? Run a shortcut');
  await no.getByRole('button', { name: 'It did not', exact: true }).click();
  await expect(no).toHaveCount(0);
  expect(stateOf(core, 'eff-no')).toBe('Refused');
});

test('effect_unknown_owner_only: no answer counts through the socket; settled on the command line, the card goes by itself', async ({ app, core }) => {
  core.shell(core.project('demo'), 'main');
  await cutInTheMiddle(app, core, [record('eff-1', 'reminder_add', 'reminders:Home')]);
  await openWindow(app);
  await app.locator('#icon-decisions').click();
  const one = card(app, 'reminders:Home');
  await expect(one).toBeVisible();
  const item = (await one.getAttribute('data-item'))!;
  for (const type of ['allow_once', 'deny']) expect(owner(core, { op: 'answer', item, answer: { type }, confirmed: true }).Err).toContain('in the Nunchiro window only');
  expect(stateOf(core, 'eff-1')).toBe('Unknown');
  nunchiro(core.env, ['life', 'reconcile', 'eff-1', '--applied']);
  await expect(one).toHaveCount(0);
  expect(stateOf(core, 'eff-1')).toBe('Applied');
});

test('effect_unknown_long_target: a long name wraps inside the 250 px pane, and both buttons stay whole', async ({ app, core }) => {
  core.shell(core.project('demo'), 'main');
  const target = `calendar:${'Quarterly-planning-and-review-of-every-team-'.repeat(4)}end`;
  await cutInTheMiddle(app, core, [record('eff-1', 'calendar_move', target)]);
  await openWindow(app);
  await app.locator('#icon-decisions').click();
  const one = card(app, 'Move a calendar event');
  await expect(one.locator('[data-target]')).toHaveText(`Target: ${target}`);
  expect((await one.boundingBox())!.width).toBeLessThanOrEqual(250);
  for (const l of [one, one.locator('[data-target]'), ...(await one.getByRole('button').all())]) expect(await l.evaluate((e) => e.scrollWidth <= e.clientWidth + 1)).toBe(true);
});

test('effect_unknown_strip_open: clicking Open on the Needs-you strip opens the Decisions pane instead of a phantom owner tab', async ({ app, core }) => {
  core.shell(core.project('demo'), 'main');
  await cutInTheMiddle(app, core, [record('eff-strip', 'calendar_create', 'calendar:Work')]);
  await openWindow(app);
  await expect(card(app, 'calendar:Work')).toHaveCount(0);
  const strip = app.locator('.qstrip').filter({ hasText: 'calendar:Work' });
  await expect(strip).toBeVisible();
  await strip.getByRole('button', { name: 'Open', exact: true }).click();
  await expect(app.locator('.tab[data-tab="owner"]')).toHaveCount(0);
  await expect(card(app, 'calendar:Work')).toBeVisible();
});

test('effect_unknown_waiting_next: waiting.next walks effect_unknown items instead of getting stuck on the first', async ({ app, core }) => {
  core.shell(core.project('demo'), 'main');
  await cutInTheMiddle(app, core, [record('eff-1', 'calendar_create', 'calendar:Work'), record('eff-2', 'shortcut_run', 'shortcut:Morning Brief')]);
  await openWindow(app);
  const first = app.locator('.qstrip .qcard').filter({ hasText: 'calendar:Work' });
  const second = app.locator('.qstrip .qcard').filter({ hasText: 'shortcut:Morning Brief' });
  await expect(first).toBeVisible();
  for (const target of [first, second, first]) {
    await app.keyboard.press('Control+Space');
    await app.keyboard.press('KeyW');
    await expect(target).toBeFocused();
  }
});
