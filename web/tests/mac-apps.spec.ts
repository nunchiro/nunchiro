// Settings > Permissions & Approvals > Mac apps, the same settings on a bot's own page, what Pause everything says of Mac
// apps, and the Digest row of a run. The core's side (who may change what, the seal, the budgets) is in
// crates/nunchiro-core/src/server/hands_autonomy_tests.rs; here the core's answers are played on the socket.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { mates, tokenClaude } from './leader-990';
import { KEYNOTE, macApps, macAppsCore, NOTES, ROSTER, SLACK } from './mac-apps-seed';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const list = (app: Page) => app.getByRole('region', { name: 'Mac apps' });
const row = (app: Page, bundle: string) => list(app).locator(`[data-app="${bundle}"]`);
const chip = (app: Page, name: string) => list(app).getByRole('button', { name, exact: true });

async function open(app: Page, core: Core, page = macApps(), more: Parameters<typeof macAppsCore>[2] = {}) {
  tokenClaude(core);
  mates(core, ROSTER);
  const wire = await macAppsCore(app, page, more);
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'approvals');
  await expect(list(app).locator('.ma-list, [data-row="macAppsNone"]')).toBeVisible();
  return wire;
}

test('mac_apps_by_app: each app says how far it goes, which bots start in it and how, with its own icon or a plain one', async ({ app, core }) => {
  await open(app, core);
  await expect(list(app)).toContainText('only while this Mac is unlocked and awake');
  await expect(list(app).locator('.ma-who h3')).toHaveText(['Notes', 'Calendar', 'Keynote', 'Slack']);
  const notes = row(app, NOTES);
  await expect(notes.getByRole('radio', { name: 'Smooth' })).toBeChecked();
  await expect(notes.getByRole('switch', { name: 'Read text, Notes' })).toBeChecked();
  await expect(notes.locator('.ma-chip.auto')).toHaveText('Nova· Auto');
  await expect(notes.locator('.ma-chip.ask')).toHaveText('Morning-Chief· Ask');
  await expect(notes.locator('.ma-chip .face')).toHaveCount(2); // the bots' own faces
  // A Trusted app never lifts Auto past Smooth, and the chip says it.
  await expect(row(app, KEYNOTE).locator('.ma-chip.auto')).toHaveText('Nova· Auto (Smooth)');
  // The app's own icon; an app with none gets a plain mark.
  await expect(notes.locator('img.ma-icon')).toHaveCount(1);
  await expect(row(app, KEYNOTE).locator('.ma-l1 [data-no-icon]')).toHaveCount(1);
  // A web-based app stops at Smooth, and the page says why.
  await expect(row(app, SLACK).getByRole('radio', { name: 'Trusted' })).toBeDisabled();
  await expect(row(app, NOTES).getByRole('radio', { name: 'Trusted' })).toBeEnabled();
});

test('mac_apps_changes: a profile, the text switch and a bot chip each send one change', async ({ app, core }) => {
  const wire = await open(app, core);
  const notes = row(app, NOTES);
  await notes.getByRole('radio', { name: 'Trusted' }).click({ force: true });
  await expect(notes.locator('.ma-chip.auto')).toHaveText('Nova· Auto (Smooth)');
  await notes.getByRole('switch', { name: 'Read text, Notes' }).click();
  await chip(app, 'Morning-Chief in Notes: Ask').click();
  const menu = app.getByRole('menu');
  await expect(menu.getByRole('menuitemradio', { name: /^Ask/ })).toBeFocused(); // opens on the choice as it is
  await expect(menu).toContainText('One budget per run, Smooth at most.');
  await app.keyboard.press('ArrowUp');
  await app.keyboard.press('Enter');
  await expect(menu).toHaveCount(0);
  await expect(chip(app, 'Morning-Chief in Notes: Auto (Smooth)')).toBeFocused();
  // Escape closes the menu and not Settings.
  await app.keyboard.press('Enter');
  await expect(menu).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(list(app)).toBeVisible();
  expect(wire.changes()).toEqual([
    { kind: 'profile', bundle_id: NOTES, profile: 'trusted_app' },
    { kind: 'read_text', bundle_id: NOTES, on: false },
    { kind: 'bot', bundle_id: NOTES, bot: 'bot-chief', start: 'auto' },
  ]);
});

test('mac_apps_add_and_remove_a_bot: a new bot starts at Ask, and a removal has an Undo', async ({ app, core }) => {
  const wire = await open(app, core);
  await chip(app, 'Add bot to Notes').click();
  // Only a bot that may use Mac apps, and only one that is not here yet.
  await expect(app.getByRole('menu').getByRole('menuitem')).toHaveText(['Receipts-Clerk']);
  await app.getByRole('menu').getByRole('menuitem', { name: 'Receipts-Clerk' }).click();
  await expect(chip(app, 'Receipts-Clerk in Notes: Ask')).toBeVisible();
  await chip(app, 'Nova in Notes: Auto').click();
  await app.getByRole('menu').getByRole('menuitem', { name: 'Remove' }).click();
  await expect(chip(app, 'Nova in Notes: Auto')).toHaveCount(0);
  await expect(chip(app, 'Add bot to Notes')).toBeFocused(); // the focus does not fall out of the page
  const line = app.locator('.undoline');
  await expect(line).toContainText('Nova removed from Notes. Its control ended.');
  await line.getByRole('button', { name: /Undo/ }).dispatchEvent('click');
  await expect(chip(app, 'Nova in Notes: Auto')).toBeVisible();
  expect(wire.changes()).toEqual([
    { kind: 'bot', bundle_id: NOTES, bot: 'bot-clerk', start: 'ask' },
    { kind: 'bot', bundle_id: NOTES, bot: 'bot-nova', start: 'remove' },
    { kind: 'bot', bundle_id: NOTES, bot: 'bot-nova', start: 'auto' },
  ]);
});

test('mac_apps_drawer: the exact limits, the starting choice for text, each remembered button, and Remove app', async ({ app, core }) => {
  const wire = await open(app, core);
  const notes = row(app, NOTES);
  const well = notes.locator('.ma-well');
  await expect(well).toBeHidden();
  const fold = notes.getByRole('button', { name: '2 buttons, Notes' });
  await fold.click();
  await expect(fold).toHaveAttribute('aria-expanded', 'true');
  await expect(well).toContainText('2 hours or 300 steps · ends after 15 min idle · batches safe steps · asks before every change');
  await expect(well).toContainText('On. What the window shows goes to the AI provider.');
  await well.getByRole('button', { name: 'Forget “New Note” in Notes' }).click();
  await expect(well.locator('.ma-rules li')).toHaveText(['Add to Folder']);
  await notes.getByRole('radio', { name: 'Careful' }).click({ force: true });
  await expect(well).toContainText('1 hour or 150 steps · ends after 10 min idle · asks before every change');
  await notes.getByRole('radio', { name: 'Trusted' }).click({ force: true });
  await expect(well).toContainText('Until the chat ends or 500 steps · ends after 30 min idle');
  await well.getByRole('button', { name: 'Remove Notes' }).click();
  await expect(notes).toHaveCount(0);
  await expect(list(app).getByRole('status')).toHaveText('Notes removed. Agents must ask for it again.');
  await expect(chip(app, 'Add running app…')).toBeFocused();
  expect(wire.changes()[0]).toEqual({ kind: 'forget', rule_id: 'r1' });
  expect(wire.sent.at(-2)).toEqual({ op: 'hands_app_revoke', bundle_id: NOTES });
});

test('mac_apps_live: a lease shows its steps as they go, in blue, and one press stops it', async ({ app, core }) => {
  const page = macApps();
  const wire = await open(app, core, page);
  const live = row(app, NOTES).locator('[data-live]');
  await expect(live).toContainText('Nova working · 12 / 300 steps');
  page.apps[0]!.leases = [{ ...page.apps[0]!.leases[0]!, ops_left: 260 }];
  await expect(live).toContainText('40 / 300 steps');
  const [dot, accent] = await live.locator('.ma-dot').evaluate((e) => {
    const probe = e.appendChild(document.createElement('i'));
    probe.style.color = 'var(--accent)';
    const c = getComputedStyle(probe).color;
    probe.remove();
    return [getComputedStyle(e).backgroundColor, c];
  });
  expect(dot).toBe(accent);
  await live.getByRole('button', { name: 'Stop Nova in Notes' }).click();
  await expect(live).toHaveCount(0);
  await expect(list(app).getByRole('status')).toHaveText('Stopped. Nova no longer controls Notes.');
  expect(wire.sent).toContainEqual({ op: 'hands_lease_revoke', lease_id: 'l1', session_id: 's1', bundle_id: NOTES });
});

test('mac_apps_live_after_a_stricter_profile: the steps never count below none', async ({ app, core }) => {
  const page = macApps();
  page.apps[0]!.leases = [{ ...page.apps[0]!.leases[0]!, ops_left: 290, ops_total: 150 }];
  await open(app, core, page);
  await expect(row(app, NOTES).locator('[data-live]')).toContainText('0 / 150 steps');
  await expect(row(app, NOTES).locator('[data-live]')).not.toContainText('-');
});

test('mac_apps_by_bot_live: a bot the owner let in once shows its work and Stop, also without a setting for the app', async ({ app, core }) => {
  const page = macApps();
  page.apps[0]!.bots = page.apps[0]!.bots.filter((b) => b.bot !== 'bot-nova');
  const wire = await open(app, core, page);
  await list(app).getByRole('radio', { name: 'By bot' }).check({ force: true });
  const live = list(app).locator('[data-bot="bot-nova"] [data-live]');
  await expect(live).toContainText('Working in Notes · 12 / 300 steps');
  await expect(list(app).locator('[data-live]')).toHaveCount(1);
  await live.getByRole('button', { name: 'Stop Nova in Notes' }).click();
  await expect(live).toHaveCount(0);
  expect(wire.sent).toContainEqual({ op: 'hands_lease_revoke', lease_id: 'l1', session_id: 's1', bundle_id: NOTES });
});

test('mac_apps_by_bot: the same settings from the bot’s side', async ({ app, core }) => {
  const wire = await open(app, core);
  await list(app).getByRole('radio', { name: 'By bot' }).check({ force: true });
  const bot = (id: string) => list(app).locator(`[data-bot="${id}"]`);
  await expect(list(app).locator('.ma-who h3')).toHaveText(['Nova', 'Morning-Chief', 'Receipts-Clerk', 'Plain']);
  await expect(bot('bot-nova').locator('.ma-sum')).toHaveText('2 Auto · 1 Ask');
  await expect(bot('bot-nova').locator('.ma-chip:not(.add)')).toHaveText(['Notes· Auto· Smooth', 'Keynote· Auto (Smooth)· Trusted', 'Slack· Ask· Careful']);
  await expect(bot('bot-nova').locator('[data-live]')).toContainText('Working in Notes · 12 / 300 steps');
  await expect(bot('bot-plain')).toContainText('May not use Mac apps');
  await expect(bot('bot-plain').getByRole('button')).toHaveCount(0);
  await chip(app, 'Allow an app for Receipts-Clerk').click();
  await app.getByRole('menu').getByRole('menuitem', { name: 'Calendar' }).click();
  await expect(chip(app, 'Receipts-Clerk in Calendar: Ask')).toBeVisible();
  expect(wire.changes()).toEqual([{ kind: 'bot', bundle_id: 'com.apple.iCal', bot: 'bot-clerk', start: 'ask' }]);
  // Its menu leads to the app's own row, unfolded.
  await chip(app, 'Nova in Keynote: Auto (Smooth)').click();
  await app.getByRole('menu').getByRole('menuitem', { name: 'Open Keynote settings' }).click();
  await expect(row(app, KEYNOTE).locator('.ma-well')).toBeVisible();
});

test('mac_apps_add_running: a running app is added from its list and starts at Careful', async ({ app, core }) => {
  const wire = await open(app, core, { ...macApps(), apps: [] });
  await expect(list(app)).toContainText('No apps yet. Add a running app to start');
  await chip(app, 'Add running app…').click();
  await expect(app.getByRole('menu')).toContainText('Starts at Careful, with Read text off.');
  await expect(app.getByRole('menu')).toContainText('Password managers, terminals, browsers and System Settings cannot be added here.');
  await app.getByRole('menu').getByRole('menuitem', { name: 'TextEdit' }).click();
  await expect(row(app, 'com.apple.TextEdit').getByRole('radio', { name: 'Careful' })).toBeChecked();
  expect(wire.changes()).toEqual([{ kind: 'add', bundle_id: 'com.apple.TextEdit' }]);
});

const CLAIM = { digest: 'd1', profiles: [{ app: 'Notes', profile: 'trusted_app' as const }], bots: [{ app: 'Notes', bot: 'bot-nova' }], rules: [{ app: 'Notes', name: 'Delete all' }], read_text: [{ app: 'Notes' }] };
const unconfirmed = () => {
  const page = macApps();
  for (const a of page.apps) Object.assign(a, { profile: 'careful', read_text: false, bots: [], rules: [], leases: [] });
  return { ...page, standing: 'confirm' as const, claim: CLAIM };
};

test('mac_apps_confirm: settings that do not verify count for nothing until the owner reads and confirms them', async ({ app, core }) => {
  const wire = await open(app, core, unconfirmed());
  const seal = list(app).locator('[data-seal="confirm"]');
  await expect(seal).toContainText('Confirm Mac app settings');
  await expect(seal).toContainText('Until you confirm, every app is Careful');
  await expect(seal.locator('li')).toHaveText(['Notes: Trusted App', 'Nova starts on its own in Notes', '“Delete all” in Notes asks no more', 'Read text is on in Notes']);
  // Nothing else can be changed before it; an app can still be removed.
  await expect(row(app, NOTES).getByRole('radio', { name: 'Smooth' })).toBeDisabled();
  await expect(row(app, NOTES).getByRole('button', { name: 'Add bot to Notes' })).toHaveCount(0);
  await expect(row(app, NOTES).getByRole('switch')).toHaveAttribute('aria-disabled', 'true');
  await seal.getByRole('button', { name: 'Use these settings' }).click();
  await expect(seal).toHaveCount(0);
  await expect(row(app, NOTES).getByRole('radio', { name: 'Smooth' })).toBeEnabled();
  expect(wire.changes()).toEqual([{ kind: 'confirm', seen: 'd1' }]); // what was read, never what the file says by then
});

test('mac_apps_start_over: the owner may drop what the file says', async ({ app, core }) => {
  const wire = await open(app, core, unconfirmed());
  await list(app).getByRole('button', { name: 'Start over at Careful' }).click();
  await expect(list(app).locator('[data-seal]')).toHaveCount(0);
  expect(wire.changes()).toEqual([{ kind: 'confirm' }]);
});

test('mac_apps_no_key: a copy that keeps no key says so and offers nothing to press', async ({ app, core }) => {
  const page = { ...unconfirmed(), standing: 'unavailable' as const, claim: null };
  await open(app, core, page);
  await expect(list(app).locator('[data-seal="unavailable"]')).toContainText('Every app stays at Careful and every bot asks first.');
  await expect(list(app).locator('[data-seal] button')).toHaveCount(0);
});

test('mac_apps_refused: a change the core refuses leaves the page as it was and shows why', async ({ app, core }) => {
  await open(app, core, macApps(), { refuse: 'hands_mac_app_change' });
  await row(app, NOTES).getByRole('radio', { name: 'Trusted' }).click({ force: true });
  await expect(list(app).locator('.err')).toBeVisible();
  await expect(row(app, NOTES).getByRole('radio', { name: 'Smooth' })).toBeChecked();
});

test('mac_apps_on_a_bots_page: one line with the same chips, and Edit opens the settings', async ({ app, core }) => {
  const wire = await open(app, core);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  const bots = app.getByRole('dialog', { name: 'Bots' });
  await bots.locator('.bot-row[data-bot="bot-nova"]').click();
  const line = bots.locator('[data-bot-mac-apps]');
  await expect(line.locator('.ma-chip')).toHaveText(['Notes· Auto', 'Keynote· Auto (Smooth)', 'Slack· Ask']);
  await line.getByRole('button', { name: 'Nova in Slack: Ask' }).click();
  await app.getByRole('menu').getByRole('menuitemradio', { name: /^Auto/ }).click();
  await expect(line.getByRole('button', { name: 'Nova in Slack: Auto' })).toBeVisible();
  expect(wire.changes()).toEqual([{ kind: 'bot', bundle_id: SLACK, bot: 'bot-nova', start: 'auto' }]);
  await line.getByRole('button', { name: 'Edit Mac apps in Settings' }).click();
  await expect(chip(app, 'Nova in Slack: Auto')).toBeVisible(); // the same settings, on the Settings page
});

test('pause_everything_stops_mac_apps_first: and says on its own when that failed', async ({ app, core }) => {
  const wire = await open(app, core, macApps(), { reply: (r) => (r.op === 'hands_kill_switch' ? { Err: 'hands_unavailable: no answer for the test' } : undefined) });
  wire.ops.length = 0;
  await app.locator('.settings [data-setting="pauseEverything"]').focus();
  await app.keyboard.press('Enter');
  const result = app.locator('.settings [data-pause-result]');
  await expect(result).toHaveAttribute('role', 'alert');
  await expect(result).toContainText('Mac apps were NOT stopped');
  await expect(result).toContainText('Stopped agents: 0 · Schedules off: 0 · Triggers off: 0'); // the rest still ran
  expect(wire.sent.filter((r) => r.op === 'hands_kill_switch')).toEqual([{ op: 'hands_kill_switch', reason: 'pause_everything' }]);
  const first = wire.ops.indexOf('hands_kill_switch');
  expect(first).toBeGreaterThanOrEqual(0);
  for (const op of ['schedule_list', 'trigger']) expect(wire.ops.lastIndexOf(op), op).toBeGreaterThan(first);
});

test('digest_hands_run: a run in Mac apps is one line with no Undo', async ({ app, core }) => {
  const receipt = { id: 'h1', at: Date.now() - 60_000, group: 'hands', kind: 'hands_run', text: 'Nova worked in Notes', detail: 'Stopped at a step that needs you · 12 steps · 3 minutes' };
  tokenClaude(core);
  mates(core, ROSTER);
  await macAppsCore(app, macApps(), { daily: (d) => (d.receipts = [receipt]) });
  await openWindow(app, {}, core);
  await app.locator('.tree').getByRole('button', { name: /^Digest/ }).click();
  const line = app.locator('[data-receipt="h1"]');
  await expect(line).toContainText('Nova worked in Notes · Stopped at a step that needs you · 12 steps · 3 minutes');
  await expect(line.locator('svg[data-icon="apps"]')).toHaveCount(1);
  await expect(line.getByRole('button')).toHaveCount(0);
});

test('pause_everything_unsaved: a failed disk write still stops Hands in memory', async ({ app, core }) => {
  const refusal = 'hands_app_denied: hands_stopped: not saved: the stop holds only until this core ends (disk full)';
  await open(app, core, macApps(), { reply: (r) => (r.op === 'hands_kill_switch' ? { Err: refusal } : undefined) });
  await app.locator('.settings [data-setting="pauseEverything"]').press('Enter');
  const result = app.locator('.settings [data-pause-result]');
  await expect(result).toHaveAttribute('role', 'alert');
  await expect(result).toContainText('Nunchiro Hands stopped on this Mac, but the stop could not be saved to disk.');
  await expect(result).not.toContainText('NOT stopped');
});
