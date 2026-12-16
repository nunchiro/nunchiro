// Ticket 990 (leader and room, slices c and d; mockup docs/design/leader-room/index.html H2): a teammate leads its place.
// Settings > Team saves the lead and opens a seat through the core's `team_open`; the tree's project menu and the palette add
// a leader. A real core with the fake Claude that logs what it reads (crates/nunchiro-core/tests/fixtures/claude-mode).
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test, imeKeydown } from './fixtures';
import { mates, roster } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const fake = (core: Core) => fs.writeFileSync(path.join(core.home, 'bin', 'claude'), fs.readFileSync(path.join(REPO, 'crates/nunchiro-core/tests/fixtures/claude-mode')), { mode: 0o700 });
const stored = (core: Core) => roster<{ id: string; name: string; job: string; kind: string; project?: string; lead?: boolean; model?: string }>(core); // ticket 1168: the roster as the core keeps it
const sessions = (core: Core) => core.cli('snapshot', '--json').sessions as { id: string; label: string; project: string; kind: string; teammate?: string }[];
async function openBots(app: Page) {
  await openSettings(app);
  await goPage(app, 'team');
  await expect(app.locator('.settings .phd h1')).toHaveText('Team');
  await app.locator('.settings [data-open-bots]').click();
  const bots = app.getByRole('dialog', { name: 'Bots' });
  await expect(bots.locator('[data-bots]')).toBeVisible();
  return bots;
}

test('lead_in_team_page (990 c1): "Leads this place" saves a lead on its Bot page, wears a Lead seat badge, Open chat goes through team_open and finds the same seat again', async ({ app, core }) => {
  fake(core);
  const project = core.project('demo');
  core.shell(project, 'alpha');
  mates(core, [{ id: 'mate-main', name: 'Main', job: 'Runs this project.', project }]);
  await openWindow(app);
  const bots = await openBots(app);
  await bots.locator('[data-bot="mate-main"]').click();
  const page = bots.locator('[data-bot-page="mate-main"]');
  await expect(page.getByRole('button', { name: 'About Leads this place', exact: true })).toHaveAccessibleDescription(/Each place has one lead/);
  await page.getByRole('checkbox', { name: 'Leads this place', exact: true }).check();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => stored(core)[0]).toMatchObject({ name: 'Main', project, lead: true });
  await expect(page.locator('[data-seat="lead"]')).toContainText('Lead');

  // Unchecking saves a bot that leads nothing, and the seat badge goes.
  await page.getByRole('checkbox', { name: 'Leads this place', exact: true }).uncheck();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => stored(core)[0].lead).toBeUndefined();
  await expect(page.locator('[data-seat="lead"]')).toHaveCount(0);

  await page.getByRole('checkbox', { name: 'Leads this place', exact: true }).check();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.locator('[data-seat="lead"]')).toContainText('Lead');
  const [mate] = stored(core);

  // Open chat: the core starts the seat, marked with the bot; Bots closes on its tab. A second Open chat shows the same seat.
  await page.locator('[data-bot-chat]').click();
  await expect(bots).toHaveCount(0);
  await expect.poll(() => sessions(core).filter((s) => s.teammate === mate.id).length).toBe(1);
  const seat = sessions(core).find((s) => s.teammate === mate.id)!;
  expect(seat).toMatchObject({ label: 'Main', kind: 'claude', project });
  await expect(app.locator(`.tab[data-tab="${seat.id}"]`)).toHaveAttribute('aria-selected', 'true');
  const again = await openBots(app);
  await again.locator('[data-bot="mate-main"]').click();
  await again.locator('[data-bot-chat]').click();
  await expect(again).toHaveCount(0);
  await expect(app.locator(`.tab[data-tab="${seat.id}"]`)).toHaveAttribute('aria-selected', 'true');
  expect(sessions(core).filter((s) => s.teammate === mate.id)).toHaveLength(1);
});

test('add_leader_menu_and_palette (990 c3): the project head menu adds a leader (name, agent), opens its seat and shows its tab; then neither the menu nor the palette offers it', async ({ app, core }) => {
  fake(core);
  const project = core.project('demo');
  core.shell(project, 'alpha');
  await openWindow(app);
  // The palette offers it for the shown project.
  await app.keyboard.press('Meta+KeyK');
  await app.locator('.palette input').fill('Add a leader');
  await expect(app.locator('#palette-list [data-command="lead.add"]')).toHaveText(/Add a leader to this project…/);
  await app.keyboard.press('Escape');

  await app.locator('.tree .grp[data-project] .row.head .n').first().click({ button: 'right' });
  await app.getByRole('menuitem', { name: 'Add a leader to this project…' }).click();
  const dialog = app.getByRole('dialog', { name: 'Add a leader to demo' });
  await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue('Lead');
  await expect(dialog.getByRole('combobox', { name: 'Agent', exact: true })).toHaveValue('claude');
  await expect(dialog.getByRole('combobox', { name: 'Model', exact: true })).toHaveValue('');
  await expect(dialog.getByRole('combobox', { name: 'Effort', exact: true })).toBeVisible();
  await dialog.getByLabel('Name', { exact: true }).fill('Main');
  await dialog.getByRole('button', { name: 'Add and open', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  const [mate] = stored(core);
  expect(mate).toMatchObject({ name: 'Main', project, lead: true, kind: 'claude' });
  await expect.poll(() => sessions(core).find((s) => s.teammate === mate.id)?.id ?? '').not.toBe('');
  const seat = sessions(core).find((s) => s.teammate === mate.id)!;
  await expect(app.locator(`.tab[data-tab="${seat.id}"]`)).toHaveAttribute('aria-selected', 'true');
  // Owner 11-17: the lead's row is the project's first row, above the shell that was there before it.
  await app.locator(`.tab[data-tab="${seat.id}"]`).click(); // the tree holds its rows while the pointer or the focus is in it
  await expect(app.locator('.tree .grp[data-project] .row.wt2')).toHaveCount(2);
  await expect(app.locator('.tree .grp[data-project] .row.wt2').first()).toHaveAttribute('data-menu-session', seat.id);

  // The project has its lead: the menu and the palette no longer offer one.
  await app.locator('.tree .grp[data-project] .row.head .n').first().click({ button: 'right' });
  await expect(app.getByRole('menu')).toBeVisible();
  await expect(app.getByRole('menuitem', { name: 'Add a leader to this project…' })).toHaveCount(0);
  await app.keyboard.press('Escape');
  await app.keyboard.press('Meta+KeyK');
  await app.locator('.palette input').fill('Add a leader');
  await expect(app.locator('#palette-list [data-command="lead.add"]')).toHaveCount(0);
  // Look 1117 v11-A-S3-1: with a lead the place's Room lives in its Team view; "room" in the palette brings it back as a tab.
  await expect(app.locator('[data-room-tab]')).toHaveCount(0);
  await app.locator('.palette input').fill('room');
  await app.locator('#palette-list [data-command="room.open"]').click();
  await expect(app.locator('[data-room-tab][data-team-tab]')).toHaveAttribute('aria-selected', 'true');
});

// Look 1117 v5 (es): the Leader row's sentence was cut ("reparte el trabajo y lo lle…"); it wraps, a path row still cuts.
test('leader_row_sentence_wraps_whole_in_spanish', async ({ app, core }) => {
  fake(core);
  core.agent(core.project('demo'), 'one', 'never-1');
  await app.addInitScript(() => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ language: 'es' })));
  await app.goto('/');
  await expect(app.locator('.tab[data-tab]')).toHaveCount(1);
  await app.keyboard.press('Meta+KeyT');
  // 96ef9d6aa (look v12 C V13): the greyed Reopen row's reason wraps too; the Leader row is the one that is never greyed.
  const detail = app.locator('.newtab .nt-row[data-wrap]:not([aria-disabled]) .nt-detail');
  await expect(detail).toHaveText('Dile el objetivo una sola vez; reparte el trabajo y lo lleva a cabo'); // fc7323993: the es native read (Q5)
  expect(await detail.evaluate((el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight)).toBe(true);
});

// Owner 11-17: the palette and the project menu were the only ways to a leader. Two places say it now: a Leader row in the
// New session list, and one line in the tree when two or more agents run in a project with no leader.
test('leader_is_findable (owner 11-17): the New session list has a Leader row, the tree suggests one with two agents at work; both open Add a leader; closed once, the line stays away', async ({ app, core }) => {
  fake(core);
  const project = core.project('demo');
  core.agent(project, 'one', 'never-1');
  await openWindow(app);
  // One agent: no line in the tree. The New session list offers the leader.
  await expect(app.locator('[data-lead-suggest]')).toHaveCount(0);
  await app.keyboard.press('Meta+KeyT');
  const row = app.locator('.newtab [data-row="lead"], .newtab [data-entry="lead"], .newtab li:has-text("Leader"), .newtab [role="option"]:has-text("Leader")').first();
  await expect(row).toBeVisible();
  await expect(row).toContainText('say the goal once');
  await row.click();
  const dialog = app.getByRole('dialog', { name: 'Add a leader to demo' });
  await expect(dialog).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(dialog).toHaveCount(0);
  // A second agent at work: the line shows, with the count.
  core.agent(project, 'two', 'never-2');
  await app.mouse.move(900, 500);
  const line = app.locator('[data-lead-suggest]');
  await expect(line).toContainText('2 sessions here. A leader can run them for you.');
  // Look v34 S3-3 (rule A): a tint field with no dashed outline, and a quiet button with no outline.
  const box = await line.evaluate((el) => { const s = getComputedStyle(el); return [s.borderTopStyle, s.backgroundColor]; });
  expect(box[0]).toBe('none');
  expect(box[1]).not.toBe('rgba(0, 0, 0, 0)');
  for (const b of await line.locator('.btn').all()) expect(await b.evaluate((el) => getComputedStyle(el).borderTopColor)).toBe('rgba(0, 0, 0, 0)');
  // Lead structure F1: with no coordinator, the line offers one from a session too.
  await expect(line.getByRole('button', { name: 'Lead from a session' })).toBeVisible();
  await line.getByRole('button', { name: 'Add a leader', exact: true }).click();
  await expect(dialog).toBeVisible();
  await app.keyboard.press('Escape');
  // Closed once: gone, also after a reload.
  await line.getByRole('button', { name: "Don't suggest a leader" }).click();
  await expect(line).toHaveCount(0);
  await app.reload();
  await expect(app.locator('.tree .grp[data-project] .row.wt2').first()).toBeVisible();
  await expect(app.locator('[data-lead-suggest]')).toHaveCount(0);
});

// Home N-A (look 1117 v4f): a name the core refuses read "A value you gave is not allowed here"; the dialog says the
// reason in plain words, next to the name field.
test('add_leader_name_taken_says_so_by_the_name', async ({ app, core }) => {
  fake(core);
  const project = core.project('demo');
  core.shell(project, 'alpha');
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'team_save') return ws.send(JSON.stringify({ id: f.id, response: { Err: 'a teammate named Lead already exists' } }));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await openWindow(app);
  await app.locator('.tree .grp[data-project] .row.head .n').first().click({ button: 'right' });
  await app.getByRole('menuitem', { name: 'Add a leader to this project…' }).click();
  const dialog = app.getByRole('dialog', { name: 'Add a leader to demo' });
  await dialog.getByRole('button', { name: 'Add and open', exact: true }).click();
  const name = dialog.getByLabel('Name', { exact: true });
  await expect(dialog).toContainText('There is already a bot named Lead here. Pick another name.');
  await expect(dialog).not.toContainText('A value you gave is not allowed here');
  await expect(name).toHaveAttribute('aria-invalid', 'true');
});

test('ime_add_leader: the composing Enter in the name field does not submit, a plain Enter does', async ({ app, core }) => {
  fake(core);
  const project = core.project('demo');
  core.shell(project, 'alpha');
  await openWindow(app);
  await app.locator('.tree .grp[data-project] .row.head .n').first().click({ button: 'right' });
  await app.getByRole('menuitem', { name: 'Add a leader to this project…' }).click();
  const dialog = app.getByRole('dialog', { name: 'Add a leader to demo' });
  const name = dialog.getByLabel('Name', { exact: true });
  await name.fill('팀장');
  expect(await imeKeydown(name, 'Enter'), 'the browser would submit the form').toBe(true);
  await name.press('Enter');
  await expect(dialog).toHaveCount(0);
  await expect.poll(() => stored(core).map((m) => m.name)).toEqual(['팀장']);
});
