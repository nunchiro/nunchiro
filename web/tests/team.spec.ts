// Bots live in the Bots view (name, job, place, leads toggle, models, remove); Settings > Team holds project rules,
// levels, and worker models. A real core and the fake agent that logs what it reads
// (crates/nunchiro-core/tests/fixtures/claude-mode).
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test } from './fixtures';
import { mates, roster } from './leader-990';
import { fakeCodex } from './levels-seed';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const fake = (core: Core) => fs.writeFileSync(path.join(core.home, 'bin', 'claude'), fs.readFileSync(path.join(REPO, 'crates/nunchiro-core/tests/fixtures/claude-mode')), { mode: 0o700 });
const stored = (core: Core) => roster<{ id: string; name: string; job: string; kind: string; project?: string }>(core);
const sessions = (core: Core) => core.cli('snapshot', '--json').sessions as { id: string; label: string; project: string; kind: string }[];
const reads = (core: Core, id: string) => (fs.existsSync(path.join(core.home, `stdin-${id}.log`)) ? fs.readFileSync(path.join(core.home, `stdin-${id}.log`), 'utf8').split('\n').filter((l) => l.startsWith('READ ')).map((l) => l.slice(5)).join('') : '');
const landed = (core: Core, id: string, text: string) => reads(core, id).includes(Buffer.from(text).toString('hex'));

async function openTeam(app: Page) {
  await openSettings(app);
  await goPage(app, 'team');
  await expect(app.locator('.settings .phd h1')).toHaveText('Model routing');
  return app.locator('.spage > .sbody');
}

async function openBots(app: Page) {
  await openTeam(app);
  await app.locator('.settings [data-open-bots]').click();
  const bots = app.getByRole('dialog', { name: 'Bots' });
  await expect(bots.locator('[data-bots]')).toBeVisible();
  return bots;
}

test('team_add_open_and_reopen: a project bot is saved with its memory file; Open chat starts its session, sends the brief once, and a second Open chat shows the same session', async ({ app, core }) => {
  fake(core);
  const project = core.project('demo');
  core.shell(project, 'alpha');
  mates(core, [{ id: 'mate-rev', name: 'Reviewer', job: 'Reviews diffs before a merge.', project }]);
  const [mate] = stored(core);
  expect(mate).toMatchObject({ name: 'Reviewer', job: 'Reviews diffs before a merge.', kind: 'claude', project });
  const memory = path.join(core.home, 'team', mate.id, 'MEMORY.md');
  fs.mkdirSync(path.dirname(memory), { recursive: true });
  fs.writeFileSync(memory, '# Memory\nThe user wants short answers.\n');
  await openWindow(app);
  const bots = await openBots(app);
  const row = bots.locator(`[data-bot="${mate.id}"]`);
  await expect(row).toContainText('Reviewer');
  await row.click();
  const page = bots.locator(`[data-bot-page="${mate.id}"]`);
  await expect(page.getByLabel('Job', { exact: true })).toHaveValue('Reviews diffs before a merge.');

  // Open chat: an ordinary Claude session named after the bot, in its project; Bots closes on its tab.
  await page.locator('[data-bot-chat]').click();
  await expect(bots).toHaveCount(0);
  await expect.poll(() => sessions(core).filter((s) => s.label === 'Reviewer').length).toBe(1);
  const seat = sessions(core).find((s) => s.label === 'Reviewer')!;
  expect(seat).toMatchObject({ kind: 'claude', project });
  await expect(app.locator(`.tab[data-tab="${seat.id}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect.poll(() => landed(core, seat.id, 'You are Reviewer, a teammate of this user in Nunchiro.'), { timeout: 20_000 }).toBe(true);
  expect(landed(core, seat.id, 'Reviews diffs before a merge.')).toBe(true);
  expect(landed(core, seat.id, 'The user wants short answers.')).toBe(true);

  // A second Open chat shows the same seat: no second session, no second brief.
  const again = await openBots(app);
  await again.locator(`[data-bot="${mate.id}"]`).click();
  await again.locator('[data-bot-chat]').click();
  await expect(again).toHaveCount(0);
  await expect(app.locator(`.tab[data-tab="${seat.id}"]`)).toHaveAttribute('aria-selected', 'true');
  expect(sessions(core).filter((s) => s.label === 'Reviewer')).toHaveLength(1);
});

test('team_home_edit_refusals_and_remove: a Home bot works in the team folder; a taken name is refused in plain sight; Remove asks and keeps the memory', async ({ app, core }) => {
  fake(core);
  core.shell(core.project('demo'), 'alpha');
  mates(core, [
    { id: 'mate-inbox', name: 'Inbox', job: 'Sorts the morning mail.' },
    { id: 'mate-other', name: 'Other', job: 'Handles notes.' },
  ]);
  const [mate] = stored(core);
  const memory = path.join(core.home, 'team', mate.id, 'MEMORY.md');
  fs.mkdirSync(path.dirname(memory), { recursive: true });
  fs.writeFileSync(memory, '# Memory\n');
  await openWindow(app);
  const bots = await openBots(app);
  await bots.locator(`[data-bot="${mate.id}"]`).click();
  const page = bots.locator(`[data-bot-page="${mate.id}"]`);

  // Renaming to a taken name (any case) is refused by the core and stays visible.
  const details = page.locator('[data-bot-details]');
  await details.getByLabel('Name', { exact: true }).fill('other');
  await details.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(details.locator('[role="alert"]').first()).toContainText('already exists');

  // Edit keeps the id (and so the memory); renaming to Mail and switching to Codex + effort high saves cleanly.
  await details.getByLabel('Name', { exact: true }).fill('Mail');
  await details.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(details.getByRole('button', { name: 'Save', exact: true })).not.toHaveAttribute('aria-busy', 'true');
  await expect(details.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await expect.poll(() => stored(core).find((m) => m.id === mate.id)?.name).toBe('Mail');

  const fold = page.locator('[data-bot-models]');
  await fold.locator('> summary').click();
  await fold.getByRole('combobox', { name: 'Agent', exact: true }).selectOption('codex');
  await expect(fold.getByRole('combobox', { name: 'Model', exact: true })).toHaveValue('');
  await fold.getByRole('combobox', { name: 'Effort', exact: true }).selectOption('high');
  await fold.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.locator('.bot-head')).toContainText('Codex');
  await expect(fold.getByRole('button', { name: 'Save', exact: true })).not.toHaveAttribute('aria-busy', 'true');
  await expect(fold.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await expect.poll(() => stored(core).find((m) => m.id === mate.id)).toMatchObject({ id: mate.id, name: 'Mail', kind: 'codex', effort: 'high' });

  // Switch back to Claude so opening starts in the Home team folder.
  fakeCodex(core);
  await fold.getByRole('combobox', { name: 'Agent', exact: true }).selectOption('claude');
  await fold.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.locator('.bot-head')).toContainText('Claude Code');
  await expect(fold.getByRole('button', { name: 'Save', exact: true })).not.toHaveAttribute('aria-busy', 'true');
  await expect.poll(() => stored(core).find((m) => m.id === mate.id)?.kind).toBe('claude');
  await page.locator('[data-bot-chat]').click();
  await expect.poll(() => sessions(core).find((s) => s.label === 'Mail' && s.kind === 'claude')?.project).toBe(fs.realpathSync(path.join(core.home, 'team', 'home')));
  await expect(bots).toHaveCount(0);

  // Remove asks first with focus on Cancel; Cancel keeps it; confirming Remove deletes the bot and keeps MEMORY.md.
  const back = await openBots(app);
  await back.locator(`[data-bot="${mate.id}"]`).click();
  const pageBack = back.locator(`[data-bot-page="${mate.id}"]`);
  await pageBack.locator('[data-bot-remove-btn]').click();
  const ask = pageBack.getByRole('group', { name: 'Remove Mail? Its memory file stays on this Mac.', exact: true });
  await expect(ask.getByRole('button', { name: 'Cancel', exact: true })).toBeFocused();
  await ask.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(ask).toHaveCount(0);
  expect(stored(core)).toHaveLength(2);
  await pageBack.locator('[data-bot-remove-btn]').click();
  await ask.getByRole('button', { name: 'Remove', exact: true }).click();
  await expect.poll(() => stored(core).map((m) => m.id)).toEqual(['mate-other']);
  expect(fs.existsSync(memory)).toBe(true);
});

// The page was called Team, then Staffing. Its id, its stored keys and the links to it stay.
test('model_routing_page: the menu, the title and the palette say Model routing; an old link and a search for the old name find the page', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await app.keyboard.press('Meta+KeyK');
  await app.locator('.palette input').fill('Model routing');
  await app.locator('#palette-list [data-command="team.page"]').click();
  const title = app.locator('.settings .phd h1');
  await expect(title).toHaveText('Model routing');
  await expect(app.locator('#snav-team .lab')).toHaveText('Model routing');
  await goPage(app, 'general');
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:settings.field', { detail: { page: 'team', key: 'levels' } })));
  await expect(title).toHaveText('Model routing');
  await expect(app.locator('.settings [data-setting="levels"]').last()).toBeFocused();
  await goPage(app, 'general');
  await app.getByRole('searchbox', { name: 'Search settings' }).fill('Staffing');
  await expect(app.locator('.settings nav button[data-page] .lab')).toHaveText(['Model routing']);
  await expect(title).toHaveText('Model routing');
  await expect(app.locator('.settings')).not.toContainText('Staffing');
});

// Ticket 991 C16, C20: Team has its own nav icon (not General's gear); New bot puts the cursor in Name.
test('team_icon_and_name_focus_C16_C20', async ({ app }) => {
  await openWindow(app);
  await openTeam(app);
  const icon = (id: string) => app.locator(`${id} .nico svg`).evaluate((e) => e.innerHTML);
  expect(await icon('#snav-team')).not.toBe(await icon('#snav-general'));
  await app.locator('.settings [data-open-bots]').click();
  const bots = app.getByRole('dialog', { name: 'Bots' });
  await bots.locator('[data-bots-new]').click();
  await expect(app.getByRole('dialog', { name: 'New bot' }).getByLabel('Name', { exact: true })).toBeFocused();
});

// Look 1117 (S3): Save stays off until Name and Job are filled, so both say they are required, in words and to a reader.
test('team_form_marks_required_fields', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  mates(core, [{ id: 'mate-inbox', name: 'Inbox', job: 'Sorts mail.' }]);
  await openWindow(app);
  const bots = await openBots(app);
  await bots.locator('[data-bot="mate-inbox"]').click();
  const details = bots.locator('[data-bot-page="mate-inbox"] [data-bot-details]');
  for (const name of ['Name', 'Job']) {
    const field = details.getByLabel(name, { exact: true });
    await expect(field).toHaveAttribute('required', '');
    await expect(field.locator('xpath=..')).toContainText(`${name} required`);
  }
});

const JOB = 'Sorts the morning mail and drafts short replies. Anything about money is left for me.\nKeeps a list of what it left.';
const LONG = `Reads every paper on the reading list, ${'checks each one against the notes we keep, '.repeat(4)}and writes a summary.`;

test('team_row_one_line_and_menu (993 rule 7)', async ({ app, core }) => {
  const demo = core.project('demo');
  core.shell(demo, 'alpha');
  mates(core, [
    { id: 'mate-inbox', name: 'Inbox', job: JOB, lead: true },
    { id: 'mate-res', name: 'Researcher', job: LONG, project: demo, kind: 'codex', level: 'deep' } as never,
  ]);
  await openWindow(app);
  const bots = await openBots(app);
  // Seated group vs unseated group, with model line and seat badge.
  await expect(bots.locator('[data-bots-group="seat"] [data-bot="mate-inbox"]')).toBeVisible();
  await expect(bots.locator('[data-bot="mate-inbox"] [data-seat="chief"]')).toBeVisible();
  await expect(bots.locator('[data-bots-group="none"] [data-bot="mate-res"]')).toBeVisible();
  await expect(bots.locator('[data-bot="mate-res"] [data-bot-model]')).toHaveText('pinned: Default · high');

  // Opening a bot shows its full job in BotDetails and a Remove confirmation flow.
  await bots.locator('[data-bot="mate-res"]').click();
  const resPage = bots.locator('[data-bot-page="mate-res"]');
  await expect(resPage.getByLabel('Job', { exact: true })).toHaveValue(LONG);
  await resPage.locator('[data-bot-remove-btn]').click();
  await expect(resPage.getByRole('group', { name: 'Remove Researcher? Its memory file stays on this Mac.', exact: true })).toBeVisible();
  await resPage.locator('[data-bot-remove]').getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(resPage.locator('[data-bot-remove-btn]')).toBeVisible();
});

test('team_form_five_fields_and_info (993 rule 7)', async ({ app, core, browserName }) => {
  core.shell(core.project('demo'), 'alpha');
  mates(core, [{ id: 'mate-inbox', name: 'Inbox', job: 'Sorts mail.' }]);
  await openWindow(app);
  const bots = await openBots(app);
  await bots.locator('[data-bot="mate-inbox"]').click();
  const page = bots.locator('[data-bot-page="mate-inbox"]');
  const details = page.locator('[data-bot-details]');
  const info = (label: string) => details.getByRole('button', { name: `About ${label}`, exact: true });
  await expect(info('Works in')).toHaveAccessibleDescription('A project bot works in that project and joins its room. Home bots share one folder and one room.');
  await expect(info('Leads this place')).toHaveAccessibleDescription(/Each project has one Lead/);
  // The keyboard reaches an "i" and its text shows as the app's tooltip.
  const tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab';
  await details.getByLabel('Job', { exact: true }).focus();
  await app.keyboard.press(tab);
  await expect(info('Works in')).toBeFocused();
  await expect(app.locator('#app-tip')).toHaveText(/^A project bot works in that project/);
  await app.keyboard.press(tab);
  await expect(details.getByRole('combobox', { name: 'Works in', exact: true })).toBeFocused();
  await expect(app.locator('#app-tip')).toBeHidden();
  // Models fold holds Agent, Level (4 radios), Up to, and Custom model.
  const fold = page.locator('[data-bot-models]');
  await expect(fold).not.toHaveAttribute('open', '');
  await fold.locator('> summary').click();
  await expect(fold.getByRole('radiogroup', { name: 'Level', exact: true }).getByRole('radio')).toHaveCount(4);
  await expect(fold.getByRole('combobox', { name: 'Up to' })).toBeVisible();
  await expect(fold.getByRole('button', { name: 'About Level', exact: true })).toHaveAccessibleDescription(/^Auto: the lead or the schedule picks a level for each task/);
});

test('team_form_in_the_rows_place (993): BotsView opens each bot page and Back returns focus to its row', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  mates(core, [
    { id: 'm1', name: 'Chief', job: JOB },
    { id: 'm2', name: 'Inbox', job: JOB },
    { id: 'm3', name: 'Reviewer', job: JOB },
  ]);
  await openWindow(app);
  const bots = await openBots(app);
  await expect(bots.locator('.bot-row')).toHaveCount(3);
  await bots.locator('[data-bot="m2"]').click();
  const page = bots.locator('[data-bot-page="m2"]');
  const details = page.locator('[data-bot-details]');
  await expect(details.getByLabel('Name', { exact: true })).toHaveValue('Inbox');
  await details.getByLabel('Name', { exact: true }).fill('Mail');
  await details.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => stored(core).find((m) => m.id === 'm2')?.name).toBe('Mail');
  await page.locator('.bot-back').click();
  await expect(bots.locator('[data-bot="m2"]')).toBeFocused();
  await expect(bots.locator('[data-bot="m2"]')).toContainText('Mail');
});

test('team_words_at_rest (993 rule 8): slimmed Settings > Team stays concise with no duplicated bot roster rows', async ({ app, core }) => {
  const demo = core.project('demo');
  core.shell(demo, 'alpha');
  mates(core, [
    { id: 'm1', name: 'Chief', job: JOB, lead: true },
    { id: 'm2', name: 'Inbox', job: JOB, level: 'light' },
  ] as never);
  await openWindow(app);
  const body = await openTeam(app);
  await expect(body.locator('[data-row^="team:"]')).toHaveCount(0);
  await expect(body.locator('#h-place')).toBeVisible();
  await expect(body.locator('#h-workers')).toBeVisible();
  await expect(app.locator('.settings [data-open-bots]')).toHaveCount(1);
});

test('team_empty_state (993 rule 7)', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openTeam(app);
  await expect(app.locator('.spage .phd .sdesc')).toHaveText('The accounts that Auto may use, and the style that Auto follows.');
  await app.locator('.settings [data-open-bots]').click();
  const bots = app.getByRole('dialog', { name: 'Bots' });
  await expect(bots.locator('.bots-none')).toBeVisible();
  await expect(bots.locator('[data-bots-new]')).toBeVisible();
});
