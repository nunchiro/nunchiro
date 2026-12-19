// Ticket 1099 (feature cohesion; owner-approved mockup docs/design/cohesion-1099, 2026-11-24): one test per mockup panel.
import type { Page } from '@playwright/test';
import { expect, nunchiro, openWindow, test } from './fixtures';
import { mates, openSeat, openTeam, owner, repo, tokenClaude, tokenOf } from './leader-990';
import type { Core } from './fixtures';
import { goPage } from './settings-nav';

async function leadScene(app: Page, core: Core) {
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  mates(core, [{ id: 'lead-main', name: 'Main', project, lead: true }]);
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Main');
  return { project, team: await openTeam(app) };
}
const place = (core: Core, project: string) => owner(core, { op: 'task', operation: 'list', project }).Ok.place;
async function palette(app: Page, q: string) {
  await app.keyboard.press('Meta+KeyK');
  const box = app.locator('.palette input').first();
  await box.fill(q);
  return app.locator('.palette [data-command]');
}

test('panel_1_2_place_section: the Team view head has a gear, no pill; it opens Settings > Team on this project, whose first section sets the way, the seats and auto-advance, and says one writer per task', async ({ app, core }) => {
  const { project, team } = await leadScene(app, core);
  await expect(team.locator('.teamv-head .way-pill, .teamv-head [data-way-head]')).toHaveCount(0);
  const gear = team.locator('.teamv-head [data-place-gear]');
  await expect(gear).toHaveAccessibleName('How this place works');
  await gear.click();
  const sec = app.locator('.settings .place-sec');
  await expect(app.locator('.settings .sbody section.ssec').first()).toHaveClass(/place-sec/); // first on the page
  await expect(app.locator('.settings .sbar [data-scope-trigger]')).toContainText('nunchiro');
  await expect(sec.getByRole('radiogroup', { name: 'Way of working' }).getByRole('radio', { name: 'Always' })).toBeChecked();
  await expect(sec).toContainText('A fresh reviewer checks every change before the merge.');
  await expect(sec).toContainText('One per task. A second writing seat on the same task is refused. Scouts and reviewers are not limited; they are told to only read (Claude loses its edit tools; the rest is their instruction).');
  await expect(sec).toContainText('A stalled seat gets one nudge; if it stays stalled, you get asked.');
  await expect(sec).toContainText('Seats run in Auto mode, never Full access. Outward actions still ask you.');
  await expect(app.locator('.settings')).toContainText('Bots 1 · nunchiro Always'); // the page summary
  await sec.getByRole('radiogroup', { name: 'Way of working' }).getByRole('radio', { name: 'Auto', exact: true }).click();
  await expect.poll(() => place(core, project).way).toBe('auto');
  await sec.getByRole('radiogroup', { name: 'What seats may do' }).getByRole('radio', { name: 'Accept edits' }).click();
  await expect.poll(() => place(core, project).seats).toBe('edits');
  // Lead structure m5 F4: no seat number to set; the safety limit is a read-only line under Advanced.
  await expect(sec.getByRole('radiogroup', { name: 'Live seats' })).toHaveCount(0);
  await expect(sec.locator('[data-seats-gone]')).toContainText('“Live seats” is gone. There is no number of seats to set.');
  await expect(sec.locator('.place-adv > p')).toBeHidden();
  await sec.locator('.place-adv > summary').click();
  await expect(sec.locator('.place-adv > p')).toHaveText('Safety limit: 16 live task seats in this project at once (seats on its tasks, and its leads). A stop against runaway loops, not a speed setting.');
  await sec.getByRole('switch', { name: 'Auto-advance' }).click();
  await expect.poll(() => place(core, project).auto).toBe(false);
  await expect(sec).toContainText('Only you change these.');
});

test('panel_3_day_one_line: the day-one card says the way in one sentence; Change opens the section, and the sentence follows the stored way', async ({ app, core }) => {
  const { project, team } = await leadScene(app, core);
  const line = team.locator('[data-way-card] [data-way-line]');
  await expect(line).toHaveText('Reviewers check each task automatically · Change');
  await line.getByRole('button', { name: 'Change' }).click();
  await app.locator('.settings .place-sec').getByRole('radiogroup', { name: 'Way of working' }).getByRole('radio', { name: 'Manual' }).click();
  await expect.poll(() => place(core, project).way).toBe('solo');
  await app.keyboard.press('Escape');
  await expect(line).toHaveText('You decide on each merge card · Change');
});

test('panel_4_no_cap_card: the live-seat ask is gone (lead structure m5 F4): a lead\'s `task ask-cap` is refused and Decisions shows no card', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  mates(core, [{ id: 'lead-main', name: 'Main', project, lead: true }]);
  await openWindow(app, {}, core);
  const lead = await openSeat(app, core, 'Main');
  const token = await tokenOf(core, lead);
  const asLead = (...args: string[]) => nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, args);
  expect(() => asLead('task', 'ask-cap', '6', '--why', 'more seats')).toThrow();
  await app.locator('#icon-decisions').click();
  await expect(app.locator('.dw .rcard')).toHaveCount(0);
  expect(place(core, project).cap).toBeUndefined();
});

test('panel_5_keys_sheet: ⌘/ lists every binding grouped by area with its ⌘ chord, else its ◆ key; ◆ ? and the armed wait stay the prefix keys', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  const help = app.locator('.prefix-help');
  await app.keyboard.press('Meta+Slash');
  await expect(help).toHaveAttribute('data-all', 'true');
  const key = (id: string) => help.locator(`[data-command="${id}"] .kbd`);
  await expect(key('palette.open')).toHaveText('⌘K');
  await expect(key('session.new')).toHaveText('⌘T');
  await expect(key('worktree.create')).toHaveText('⌘N');
  await expect(key('session.jump.1')).toHaveText('⌘1-9');
  await expect(help.locator('[data-command="session.jump.2"]')).toHaveCount(0);
  await expect(key('board.toggle')).toHaveText('◆ k');
  await expect(key('tab.rename')).toHaveText('F2'); // its direct key, not ◆ , (mockup panel 5)
  // A command that cannot run now stays on the sheet, dimmed (no tab was closed, so Reopen is off).
  await expect(key('tab.reopen')).toHaveText('⇧⌘T');
  await expect(help.locator('[data-command="tab.reopen"]')).toHaveAttribute('data-off', 'true');
  await expect(help.locator('[data-command="settings.search"]')).toHaveCount(0); // ⌘F there is Settings' own
  await expect(help.locator('.ph-area b')).toContainText(['Palette and window', 'Sessions and tabs']);
  await expect(help.locator('.ph-foot')).toContainText('◆ = the prefix (⌃. ⌃␣), then the key');
  await expect(help.locator('.ph-foot')).toContainText('Change keys in Settings > Keyboard');
  await app.keyboard.press('Escape');
  await expect(help).toHaveCount(0);
  await app.keyboard.press('Control+Space');
  await expect(help).toBeVisible();
  await expect(help).not.toHaveAttribute('data-all', /.*/);
  await expect(help.locator('[data-command="palette.open"]')).toHaveCount(0);
  await app.keyboard.press('Shift+Slash');
  await expect(help).not.toHaveAttribute('data-all', /.*/);
  await expect(help.locator('[data-command="board.toggle"] .kbd')).toHaveText('k');
  await app.keyboard.press('Escape');
});

test('panel_6_small_gaps: Agent settings has no ⌘, chip and says where it goes; Schedules is in the palette; "history" opens History first', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await app.keyboard.press('Meta+KeyT');
  const row = app.getByRole('dialog', { name: 'New tab' }).locator('.nt-row', { hasText: 'Agent settings…' });
  await expect(row.locator('.kbd')).toHaveCount(0);
  await expect(row.locator('.nt-detail')).toHaveText('Settings > Providers');
  await app.keyboard.press('Escape');
  let rows = await palette(app, 'schedule');
  await expect(rows.first()).toHaveAttribute('data-command', 'schedules.open');
  await expect(app.locator('.palette [data-command="schedules.new"]')).toHaveCount(1);
  await app.keyboard.press('Escape');
  rows = await palette(app, 'history');
  await expect(rows.first()).toHaveAttribute('data-command', 'history.open');
  await app.keyboard.press('Escape');
  rows = await palette(app, 'usage');
  await expect(rows.first()).toHaveAttribute('data-command', 'usage.page');
  await app.keyboard.press('Escape');
});

test('cohesion_gaps: every place has a palette row, the bar icons name their command, the session alert level is a command, help lines read the live key', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await app.keyboard.press('Meta+KeyK');
  await app.locator('.palette [data-command]').first().waitFor();
  const ids = await app.locator('.palette [data-command]').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.command));
  for (const id of ['usage.page', 'team.page', 'assistants.page', 'keys.sheet', 'decisions.open', 'schedules.open', 'schedules.new', 'inspector.open', 'history.open', 'notify.session.all', 'notify.session.waiting', 'notify.session.off']) expect(ids, id).toContain(id);
  await app.keyboard.press('Escape');
  // The Inspector widget opens from the palette (the Context widget it replaced was only in the Layout library).
  await (await palette(app, 'inspector')).filter({ hasText: 'Open Inspector' }).first().click();
  await expect(app.locator('.sbar[data-widget="inspector"]')).toBeVisible();
  // New schedule… opens the widget with its form.
  await (await palette(app, 'new schedule')).first().click();
  await expect(app.locator('.schedv form, .schedv .sched-form').first()).toBeVisible();
  // Bar icons carry their command, so the tooltip shows its key once bound.
  await expect(app.locator('#icon-history')).toHaveAttribute('data-tip-cmd', 'history.open');
  await expect(app.locator('#icon-decisions')).toHaveAttribute('data-tip-cmd', 'decisions.open');
  // The session's alert level from the palette: the header chip follows.
  await (await palette(app, 'alerts for this session: off')).first().click();
  await expect(app.locator('.qlevel-btn').first()).toHaveAttribute('data-level', 'muted');
  // A help line says the bound key, not a fixed one: Settings > General names Close tab's key (#411 replaced Providers' DefaultAgentRow with DefaultPicker).
  await app.keyboard.press('Meta+Comma');
  await goPage(app, 'general');
  await expect(app.locator('.settings')).toContainText('Closing the tab of a running session with ⌘W or its close button asks once.');
});
