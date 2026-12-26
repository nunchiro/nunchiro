// One noun `Bot`, legacy connectors section removed from Permissions & Approvals (keeping ReachOffRow),
// and Settings > Team slimmed to project rules & levels (bots live in the Bots view).
import fs from 'node:fs';
import path from 'node:path';
import { NAV, RAIL_MAX } from '../src/features/builtin';
import { ownerOk } from './acp-fakes';
import { expect, openWindow, test } from './fixtures';
import { mates, openSeat, openTeam, roster } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test('approvals_legacy_connectors_removed_reach_off_kept: 4-row connectors card is gone, ReachOffRow stays at top, Edit job opens chief Bot page', async ({ app, core }) => {
  const uniquePages = new Set(Object.values(NAV).flat()).size;
  expect(uniquePages).toBe(21);
  expect(uniquePages).toBeLessThanOrEqual(RAIL_MAX);
  core.shell(core.project('alpha'), 'a1');
  mates(core, [{ id: 'bot-chief', name: 'Chief', job: 'Tracks what needs me.', lead: true }]);
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'approvals');
  await expect(app.locator('.settings .phd h1')).toHaveText('Permissions & Approvals');

  // ReachOffRow stays first when life.reach is off.
  const firstSec = app.locator('.settings section.ssec').first();
  await expect(firstSec).toHaveClass(/reach-off-sec/);
  await expect(firstSec.locator('[data-row="reachOff"]')).toBeVisible();

  // Legacy 4-row connectors section is gone.
  await expect(app.locator('.settings #assistants-connectors')).toHaveCount(0);
  await expect(app.locator('.settings [data-setting="homeConnectors"]')).toHaveCount(0);
  await expect(app.locator('.settings')).not.toContainText('Account connectors');

  // Core Permissions & Approvals controls remain intact.
  await expect(app.locator('.settings input[data-setting="allowFullAccess"]')).toBeChecked();
  await expect(app.locator('.settings [data-setting="pauseEverything"]')).toBeVisible();
  await expect(app.locator('.settings #h-home-chief')).toHaveText('Chief');
  await expect(app.locator('.settings [data-setting="homeChief"]').first()).toBeVisible();

  // Clicking Edit job opens the chief's Bot page in Bots view with the job editor directly visible.
  await app.locator('.settings section[aria-labelledby="h-home-chief"]').getByRole('button', { name: 'Edit job…', exact: true }).click();
  const chiefPage = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bot-page="bot-chief"]');
  await expect(chiefPage).toBeVisible();
  await expect(chiefPage.getByLabel('Job', { exact: true })).toHaveValue('Tracks what needs me.');
});

test('approvals_legacy_home_connectors_off_clear_row: hidden when absent/false, shown when true, clicking clears it', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  const settingsPath = path.join(core.home, 'settings.json');
  const readFeatures = () => (fs.existsSync(settingsPath) ? ((JSON.parse(fs.readFileSync(settingsPath, 'utf8')).features ?? {}) as Record<string, unknown>) : {});

  // Absent: legacy row is hidden.
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'approvals');
  await expect(app.locator('.settings [data-row="legacyHomeConnectors"]')).toHaveCount(0);

  // Set legacy home.connectors_off = true and reload.
  ownerOk(core, { op: 'quit_settings', patch: { features: { 'home.connectors_off': true } } });
  await app.reload();
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'approvals');
  const legacyRow = app.locator('.settings [data-row="legacyHomeConnectors"]');
  await expect(legacyRow).toBeVisible();
  await legacyRow.getByRole('button', { name: 'Clear legacy switch', exact: true }).click();
  await expect.poll(() => readFeatures()['home.connectors_off']).toBe(false);
  await expect(legacyRow).toHaveCount(0);
});

test('bots_view_edits_job_place_leads_and_removes: BotsView edits job, place, leads toggle, and removes bot with confirmation', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  mates(core, [{ id: 'bot-inbox', name: 'Inbox', job: 'Sorts the mail.' }]);
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  const bots = app.getByRole('dialog', { name: 'Bots' });
  await bots.locator('[data-bot="bot-inbox"]').click();
  const page = bots.locator('[data-bot-page="bot-inbox"]');
  await expect(page.getByLabel('Job', { exact: true })).toHaveValue('Sorts the mail.');
  await page.getByLabel('Job', { exact: true }).fill('Triages urgent notes.');
  await page.getByRole('combobox', { name: 'Works in', exact: true }).selectOption({ label: 'alpha' });
  await page.getByRole('checkbox', { name: 'Leads this place', exact: true }).check();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => roster<{ id: string; job: string; project?: string; lead?: boolean }>(core)[0]).toMatchObject({
    id: 'bot-inbox',
    job: 'Triages urgent notes.',
    project: alpha,
    lead: true,
  });

  // Remove asks for confirmation, Cancel keeps, Remove deletes from roster.
  await page.getByRole('button', { name: 'Remove', exact: true }).click();
  const ask = page.getByRole('group', { name: 'Remove Inbox? Its memory file stays on this Mac.', exact: true });
  await expect(ask).toBeVisible();
  await ask.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(ask).toHaveCount(0);
  expect(roster(core)).toHaveLength(1);
  await page.getByRole('button', { name: 'Remove', exact: true }).click();
  await ask.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect.poll(() => roster(core)).toEqual([]);
});

test('settings_team_slimmed_to_rules_and_levels: project rules and levels stay, duplicated bot roster rows are gone', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  mates(core, [
    { id: 'bot-chief', name: 'Chief', job: 'Tracks what needs me.', lead: true },
    { id: 'bot-inbox', name: 'Inbox', job: 'Sorts the mail.' },
  ]);
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'team');
  await expect(app.locator('.settings .phd h1')).toHaveText('Model routing');

  // Project rules and the Levels line remain; the worker model rows are in Bots, under Models and limits.
  const body = app.locator('.spage > .sbody');
  await expect(body.locator('#h-place')).toBeVisible();
  await expect(body.locator('#h-workers')).toBeVisible();
  await expect(body.locator('[data-setting="levels"]')).toBeVisible();
  await expect(body.getByRole('combobox', { name: 'Workers open on' })).toHaveCount(0);
  await expect(body.getByRole('combobox', { name: 'Upper limit' })).toHaveCount(0);

  // Single Open Bots button in PageActions opens the Bots view.
  await expect(app.locator('.settings [data-open-bots]')).toHaveCount(1);
  await expect(app.locator('.settings .stopbar .acts [data-open-bots]')).toHaveCount(1);

  // Redundant bot roster section and rows are gone from Settings > Team.
  await expect(body.locator('#h-team')).toHaveCount(0);
  await expect(body.locator('.team-sec')).toHaveCount(0);
  await expect(body.locator('.team-row')).toHaveCount(0);
  await expect(body.locator('[data-row^="team:"]')).toHaveCount(0);
  await expect(body.locator('[data-setting="team"]')).toHaveCount(0);
  await expect(body).not.toContainText('Sorts the mail.');

  // Open Bots leads to the Bots view where bots live.
  await app.locator('.settings [data-open-bots]').click();
  const bots = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots]');
  await expect(bots.locator('[data-bot="bot-chief"]')).toBeVisible();
  await expect(bots.locator('[data-bot="bot-inbox"]')).toBeVisible();
});

test('home_view_add_bot_opens_new_bot_dialog: Add a bot in Home view opens New bot dialog directly', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  mates(core, [
    { id: 'bot-chief', name: 'Chief', job: 'Tracks what needs me.', lead: true },
    { id: 'bot-inbox', name: 'Inbox', job: 'Sorts the mail.' },
  ]);
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Chief');
  const view = await openTeam(app);
  await view.getByRole('tab', { name: 'Bots' }).click();
  const addBtn = view.locator('[data-part="assistants"] [data-add-mate] button');
  await expect(addBtn).toHaveText('Add a bot…');
  await addBtn.click();
  await expect(app.getByRole('dialog', { name: 'New bot' })).toBeVisible();
});
