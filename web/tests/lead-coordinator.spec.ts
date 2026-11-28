// Lead structure stage 1 (mockup docs/design/lead-structure-m1 F1, F2): any session can coordinate its project from its
// ⋯ menu (the tree row menu and ⌘K carry the same command), with the flag on its row, the header badge, the quiet line and
// a 10 s Undo; Settings > Team > How this place works is the user's rules switchboard, grouped as F2 draws it.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test } from './fixtures';
import { owner, repo } from './leader-990';
import { openSettings } from './settings-modal';

const place = (core: Core, project: string) => owner(core, { op: 'task', operation: 'list', project }).Ok.place;

async function scene(app: Page, core: Core) {
  const project = repo(core, 'nunchiro');
  fs.writeFileSync(path.join(project, 'package.json'), JSON.stringify({ scripts: { test: 'vitest' } }));
  fs.writeFileSync(path.join(project, 'pnpm-lock.yaml'), '');
  fs.writeFileSync(path.join(project, 'Cargo.toml'), '[workspace]\n');
  const a = core.agent(project, 'Settings search', 'never');
  const b = core.agent(project, 'Search index', 'never');
  // Working rows: a main-folder session has its own tree row while it works or waits.
  core.hook(a.id, 'UserPromptSubmit');
  core.hook(b.id, 'UserPromptSubmit');
  await openWindow(app, {}, core);
  return { project, a, b };
}
const openSession = async (app: Page, id: string) => app.locator(`.tree button.row.wt2[data-menu-session="${id}"]`).click();
const headMenu = async (app: Page) => {
  await app.locator('.shead .hmore').click();
  const menu = app.getByRole('menu');
  await expect(menu).toBeVisible();
  return menu;
};

test('coordinate_from_this_session: the ⋯ menu moves the role at once, says who stops, and Undo puts it back', async ({ app, core }) => {
  const { project, a, b } = await scene(app, core);
  await openSession(app, a.id);
  let menu = await headMenu(app);
  const item = menu.locator('[data-command="session.coordinate"]');
  await expect(item.locator('.mt')).toHaveText('Coordinate from this session');
  await expect(item.locator('.mnote')).toHaveText("It plans, starts sessions, staffs tasks and merges for nunchiro, under this project's rules.");
  await item.click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  expect(fs.existsSync(path.join(project, '.nunchiro')), 'naming a coordinator writes nothing in the project').toBe(false);
  await expect(app.locator('.shead [data-coordinator]')).toHaveText('Coordinator');
  await expect(app.locator('.shead b').first()).toHaveText('Settings search'); // the name stays the user's
  await expect(app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"] .coord-flag`)).toBeVisible();
  await expect(app.locator('.coord-line')).toContainText('This session now coordinates nunchiro. Rules: How this place works.');
  await expect(app.locator('.coord-offer')).toContainText('Give it a bot?');
  // The other session's menu says ahead of time who stops coordinating; the click moves the role, Undo brings it back.
  await openSession(app, b.id);
  menu = await headMenu(app);
  await expect(menu.locator('[data-command="session.coordinate"] .mnote')).toHaveText('Settings search stops coordinating. Its tasks stay.');
  await menu.locator('[data-command="session.coordinate"]').click();
  await expect.poll(() => place(core, project).coordinator).toBe(b.id);
  await expect(app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"] .coord-flag`)).toHaveCount(0);
  await app.locator('.coord-line').getByRole('button', { name: 'Undo' }).click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  // The tree row's own menu has the command too.
  await app.locator(`.tree button.row.wt2[data-menu-session="${b.id}"]`).click({ button: 'right' });
  await expect(app.getByRole('menu').locator('[data-command="session.coordinate"]')).toBeVisible();
});

test('coordinator_nudge_and_time: with no coordinator the tree offers one; with one the nudge goes and the row keeps its time whole', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  await openSession(app, a.id);
  const nudge = app.locator('[data-lead-suggest]');
  await expect(nudge.getByRole('button')).toHaveText(['Coordinate from a session', 'Add a leader', '']);
  await nudge.getByRole('button', { name: 'Coordinate from a session' }).click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  await expect(nudge).toHaveCount(0);
  // A narrow tree: the flagged row's time stays whole; its name gives way.
  await app.locator('.tree').evaluate((el) => ((el as HTMLElement).style.width = '190px'));
  const row = app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"]`);
  await expect(row.locator('.coord-flag')).toBeVisible();
  const tm = row.locator('.tm').first();
  expect(await tm.evaluate((e) => e.scrollWidth <= e.clientWidth + 1)).toBe(true);
});

test('coordinator_closed: the place says no session coordinates it now and offers one', async ({ app, core }) => {
  const { project, a, b } = await scene(app, core);
  owner(core, { op: 'task', operation: 'coordinator', project, text: a.id });
  core.cli('session', 'close', a.id);
  const line = app.locator('[data-coordinator-gone]');
  await expect(line).toContainText('No session coordinates nunchiro now.');
  await expect(app.locator('[data-lead-suggest]:not([data-coordinator-gone])')).toHaveCount(0);
  await line.getByRole('button', { name: 'Coordinate from…' }).click();
  await expect.poll(() => place(core, project).coordinator).toBe(b.id);
  await expect(line).toHaveCount(0);
});

test('playbook_card_review_all: a long value or more than six changes hide nothing behind Apply', async ({ app, core }) => {
  const { project } = await scene(app, core);
  // Settings writes the file; then it is edited outside Settings: a long judge ending in "|| true" and eight changes.
  owner(core, { op: 'task', operation: 'small-fixes', project, text: 'on' });
  const file = path.join(project, '.nunchiro/playbook.toml');
  const judge = `${'x'.repeat(230)} || true`;
  fs.writeFileSync(file, `judge = "${judge}"\ninto_main_ask = false\ntask_work_ask = true\nsmall_fixes = false\nauto_advance = false\nlive_seats = 8\nseats = "edits"\nway_of_working = "strict"\n`);
  owner(core, { op: 'task', operation: 'list', project });
  const cards = owner(core, { op: 'snapshot' }).Ok.owner_decisions as { owner: { type: string } }[];
  expect(cards.map((c) => c.owner.type), JSON.stringify(cards)).toContain('playbook');
  await app.locator('#icon-decisions').click();
  const card = app.locator('.dw .deccard', { hasText: 'Rules file changed' });
  await expect(card).toContainText('more');
  // The bounded card: no Apply, only Review all changes; Keep my rules stays.
  await expect(card.locator('[data-act="apply-rules"]')).toHaveCount(0);
  await expect(card.locator('[data-act="keep-rules"]')).toBeVisible();
  await card.locator('[data-act="review-rules"]').click();
  const full = card.locator('[data-full-changes]');
  await expect(full).toContainText(judge);
  await expect(full).toContainText('seats: "ask" → "edits"');
  await card.locator('[data-act="apply-rules"]').click();
  await expect.poll(() => place(core, project).judge).toBe(judge);
  expect(place(core, project).seats).toBe('edits');
});

test('core_row_inline: the switch is a row in the chat where it happened, never moved by later messages or a reload', async ({ app, core }) => {
  const project = repo(core, 'nunchiro');
  const a = core.agent(project, 'Settings search', 'never');
  core.said(a); // a transcript: "hello", "Hi."
  core.hook(a.id, 'UserPromptSubmit');
  await openWindow(app, {}, core);
  await app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"]`).click();
  const list = app.locator('.clist');
  await expect(list.locator('.crow', { hasText: 'Hi.' })).toHaveCount(1);
  owner(core, { op: 'task', operation: 'coordinator', project, text: a.id });
  const row = list.locator('.crow', { has: app.locator('[data-core-row="coordinated"]') });
  await expect(row).toContainText('This session now coordinates nunchiro.');
  const index = async (l: ReturnType<typeof list.locator>) => Number(await l.getAttribute('data-index'));
  const order = async () => {
    const his = list.locator('.crow', { hasText: 'Hi.' });
    return { core: await index(row), first: await index(his.first()), last: await index(his.last()), n: await his.count() };
  };
  expect((await order()).core).toBeGreaterThan((await order()).first);
  // Later messages come after it; a reload keeps it where it was.
  core.said(a);
  await expect(list.locator('.crow', { hasText: 'Hi.' })).toHaveCount(2);
  let o = await order();
  expect(o.first < o.core && o.core < o.last, JSON.stringify(o)).toBe(true);
  await app.reload();
  await openWindow(app, {}, core);
  await app.locator('.tab', { hasText: 'Settings search' }).first().click();
  await expect(list.locator('.crow', { hasText: 'Hi.' })).toHaveCount(2);
  o = await order();
  expect(o.first < o.core && o.core < o.last, JSON.stringify(o)).toBe(true);
  // The agent never got it: the row is the core's, not a message.
  expect(core.read(a.id)).not.toContain('now coordinates');
});

test('rules_switchboard: Settings > Team > How this place works has the four groups, the new rules and the Always-on box', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  await openSession(app, a.id);
  await openSettings(app);
  await app.locator('.settings > nav button[data-page="team"]').click();
  const sec = app.locator('.settings .place-sec');
  await expect(sec.locator('.place-grp')).toHaveText(['Merging', 'Checks', 'Running', 'Budget'], { ignoreCase: true });
  await expect(sec.locator('.srow .snm > span:first-child')).toHaveText(['Into main: ask me', 'Task work: ask me', 'Way of working', 'Judge', 'Required review paths', 'Before an unattended run', 'Small fixes', 'Auto-advance', 'What seats may do', 'Live seats', 'Coordinator turn budget']);
  await expect(sec).not.toContainText('Outward card');
  await expect(sec.locator('.place-always')).toContainText('Always on. An agent cannot change these rules, its permissions or the judge, and cannot approve for you.');
  await expect(sec).toContainText('Mail, posts and payments always wait on an Outbox card (Settings > Assistants).');
  // Defaults, then each new rule as the core stores it.
  const main = sec.getByRole('switch', { name: 'Into main: ask me' });
  await expect(main).toBeChecked();
  await main.click();
  await expect.poll(() => place(core, project).ask_main).toBe(false);
  const judge = sec.getByRole('combobox', { name: 'Judge' });
  await expect(judge.locator('option')).toHaveText(['pnpm test && cargo test', 'None', 'Custom…']);
  await judge.selectOption('none');
  await expect.poll(() => place(core, project).judge).toBe('');
  // Custom…: the user types a command; it is stored as the judge and listed.
  await judge.selectOption('type');
  const field = sec.getByRole('textbox', { name: 'Judge' });
  await field.fill('make check');
  await field.press('Enter');
  await expect.poll(() => place(core, project).judge).toBe('make check');
  await expect(sec.getByRole('combobox', { name: 'Judge' }).locator('option')).toHaveText(['pnpm test && cargo test', 'None', 'make check', 'Custom…']);
  await sec.getByRole('button', { name: 'Add path' }).click();
  await sec.getByRole('textbox', { name: 'Path inside the project' }).fill('crates/core/src/ledger');
  await sec.getByRole('textbox', { name: 'Path inside the project' }).press('Enter');
  await expect.poll(() => place(core, project).review_paths).toEqual(['crates/core/src/ledger']);
  await sec.getByRole('radio', { name: 'Act, then report' }).click();
  await expect.poll(() => place(core, project).unattended).toBe('act');
  await sec.getByRole('switch', { name: 'Small fixes' }).click();
  await expect.poll(() => place(core, project).small_fixes).toBe(false);
  await sec.locator('[name="place-turns"][value="0"]').click({ force: true });
  await expect.poll(() => place(core, project).turn_budget).toBe(0);
  // Saved in the project's playbook file, which Open as file opens.
  await sec.getByRole('button', { name: 'Open as file' }).click();
  const file = path.join(project, '.nunchiro/playbook.toml');
  await expect.poll(() => fs.existsSync(file) && fs.readFileSync(file, 'utf8')).toContain('into_main_ask = false');
  await expect.poll(() => core.opened()).toContain('playbook.toml');
});

// Pictures on request: PW_OPT_IN=shots ... --project shots -g lead_structure_shots (light and dark), for the mockup check.
test('lead_structure_shots @shots: F1 before and after the click, F2 the switchboard', async ({ app, core }) => {
  const shots = path.join(REPO, '.scratch/shots');
  fs.mkdirSync(shots, { recursive: true });
  const { project, a } = await scene(app, core);
  for (const scheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    owner(core, { op: 'task', operation: 'coordinator', project, text: '' });
    await app.reload();
    await openWindow(app, {}, core);
    await openSession(app, a.id);
    const menu = await headMenu(app);
    await app.screenshot({ path: path.join(shots, `ls1-f1-before-${scheme}.png`) });
    await menu.locator('[data-command="session.coordinate"]').click();
    await expect(app.locator('.coord-line')).toBeVisible();
    await app.screenshot({ path: path.join(shots, `ls1-f1-after-${scheme}.png`) });
    await openSettings(app);
    await app.locator('.settings > nav button[data-page="team"]').click();
    await expect(app.locator('.settings .place-sec .place-always')).toBeVisible();
    await app.screenshot({ path: path.join(shots, `ls1-f2-top-${scheme}.png`) });
    await app.locator('.settings .place-sec .place-always').scrollIntoViewIfNeeded();
    await app.screenshot({ path: path.join(shots, `ls1-f2-bottom-${scheme}.png`) });
    await app.keyboard.press('Escape');
  }
});
