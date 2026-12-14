// One noun `Bot`, legacy connectors section removed from Permissions & Approvals (keeping ReachOffRow),
// and Settings > Team slimmed to project rules & levels (bots live in the Bots view).
import { NAV, RAIL_MAX } from '../src/features/builtin';
import { expect, openWindow, test } from './fixtures';
import { mates, openSeat, openTeam } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test('approvals_legacy_connectors_removed_reach_off_kept: 4-row connectors card is gone, ReachOffRow stays at top, Edit job opens chief Bot page', async ({ app, core }) => {
  expect(new Set(Object.values(NAV).flat()).size).toBe(RAIL_MAX);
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
  await expect(app.locator('.settings #h-home-chief')).toHaveText('Home chief of staff');
  await expect(app.locator('.settings [data-setting="homeChief"]').first()).toBeVisible();

  // Clicking Edit job opens the chief's Bot page in Bots view (not a missing form on Settings > Team).
  await app.locator('.settings section[aria-labelledby="h-home-chief"]').getByRole('button', { name: 'Edit job…', exact: true }).click();
  await expect(app.getByRole('dialog', { name: 'Bots' }).locator('[data-bot-page="bot-chief"]')).toBeVisible();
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
  await expect(app.locator('.settings .phd h1')).toHaveText('Team');

  // Project rules and levels & worker models remain.
  const body = app.locator('.spage > .sbody');
  await expect(body.locator('#h-place')).toBeVisible();
  await expect(body.locator('#h-workers')).toBeVisible();
  await expect(body.locator('[data-setting="levels"]')).toBeVisible();
  await expect(body.getByRole('combobox', { name: 'Workers open on' })).toBeVisible();
  await expect(body.getByRole('combobox', { name: 'Upper limit' })).toBeVisible();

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
