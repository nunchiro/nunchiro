// Lead structure stage 1 (mockup docs/design/lead-structure-m1 F1, F2): any session can coordinate its project from its
// ⋯ menu (the tree row menu and ⌘K carry the same command), with the flag on its row, the header badge, the quiet line and
// a 10 s Undo; Settings > Team > How this place works is the user's rules switchboard, grouped as F2 draws it.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test, imeKeydown } from './fixtures';
import { owner, repo } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const place = (core: Core, project: string) => owner(core, { op: 'task', operation: 'list', project }).Ok.place;

async function scene(app: Page, core: Core) {
  const project = repo(core, 'nunchiro');
  fs.writeFileSync(path.join(project, 'package.json'), JSON.stringify({ scripts: { test: 'vitest' } }));
  fs.writeFileSync(path.join(project, 'pnpm-lock.yaml'), '');
  fs.writeFileSync(path.join(project, 'Cargo.toml'), '[workspace]\n');
  // The core reads the default judge from committed manifests alone: a file a session only wrote names no judge.
  const git = (...a: string[]) => execFileSync('git', ['-C', project, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', ...a]);
  git('add', 'package.json', 'pnpm-lock.yaml', 'Cargo.toml');
  git('commit', '-q', '-m', 'manifests');
  const a = core.agent(project, 'Settings search', 'never');
  const b = core.agent(project, 'Search index', 'never');
  core.hook(a.id, 'UserPromptSubmit');
  core.hook(b.id, 'UserPromptSubmit');
  await openWindow(app, {}, core);
  return { project, a, b };
}
const openSession = async (app: Page, id: string) => app.locator(`.tab[data-tab="${id}"]`).click();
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
  await expect(item.locator('.mt')).toHaveText('Lead from this session');
  await expect(item.locator('.mnote')).toHaveText("It plans, starts sessions, staffs tasks and merges for nunchiro, under this project's rules.");
  await item.click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  expect(fs.existsSync(path.join(project, '.nunchiro')), 'naming a coordinator writes nothing in the project').toBe(false);
  await expect(app.locator('.shead [data-coordinator]')).toHaveText('Lead');
  await expect(app.locator('.shead b').first()).toHaveText('Settings search'); // the name stays the user's
  await expect(app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"] .coord-flag`)).toBeVisible();
  await expect(app.locator('.coord-line')).toContainText('This session now leads nunchiro. Rules: How this place works.');
  await expect(app.locator('.coord-offer')).toContainText('Give it a bot?');
  // The other session's menu says ahead of time who stops coordinating; the click moves the role, Undo brings it back.
  await openSession(app, b.id);
  menu = await headMenu(app);
  await expect(menu.locator('[data-command="session.coordinate"] .mnote')).toHaveText('Settings search stops leading. Its tasks stay.');
  await menu.locator('[data-command="session.coordinate"]').click();
  await expect.poll(() => place(core, project).coordinator).toBe(b.id);
  await expect(app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"] .coord-flag`)).toHaveCount(0);
  await app.locator('.coord-line').getByRole('button', { name: 'Undo' }).click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  // The lead has a row in the tree (the other session is a tab only); the row's own menu has the command too.
  await expect(app.locator(`.tree button.row.wt2[data-menu-session="${b.id}"]`)).toHaveCount(0);
  await app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"]`).click({ button: 'right' });
  await expect(app.getByRole('menu').locator('[data-command="session.coordinate"]')).toBeVisible();
});

test('coordinator_nudge_and_time: with no coordinator the tree offers one; with one the nudge goes and the row keeps its time whole', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  await openSession(app, a.id);
  const nudge = app.locator('[data-lead-suggest]');
  await expect(nudge.getByRole('button')).toHaveText(['Lead from a session', 'Add a Lead', '']);
  await nudge.getByRole('button', { name: 'Lead from a session' }).click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  await expect(nudge).toHaveCount(0);
  // A narrow tree: the flagged row's time stays whole; its name gives way.
  await app.locator('.tree').evaluate((el) => ((el as HTMLElement).style.width = '190px'));
  const row = app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"]`);
  await expect(row.locator('.coord-flag')).toBeVisible();
  const tm = row.locator('.rslot').first(); // the row's `[time] [mark]` slot
  expect(await tm.evaluate((e) => e.scrollWidth <= e.clientWidth + 1)).toBe(true);
});

test('coordinator_closed: the place says no session coordinates it now and offers one', async ({ app, core }) => {
  const { project, a, b } = await scene(app, core);
  owner(core, { op: 'task', operation: 'coordinator', project, text: a.id });
  core.cli('session', 'close', a.id);
  const line = app.locator('[data-coordinator-gone]');
  await expect(line).toContainText('No session leads nunchiro now.');
  await expect(app.locator('[data-lead-suggest]:not([data-coordinator-gone])')).toHaveCount(0);
  await line.getByRole('button', { name: 'Lead from…' }).click();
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
  await expect(full).toContainText('seats: "auto" → "edits"');
  await card.locator('[data-act="apply-rules"]').click();
  await expect.poll(() => place(core, project).judge).toBe(judge);
  expect(place(core, project).seats).toBe('edits');
});

test('rules_switchboard: Settings > Team > How this place works has the four groups, the new rules and the Always-on box', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  await openSession(app, a.id);
  await openSettings(app);
  await goPage(app, 'team');
  const sec = app.locator('.settings .place-sec');
  await sec.locator('.place-pick button').first().click();
  await expect(sec.locator('.place-grp')).toHaveText(['Merging', 'Checks', 'Running', 'Session health', 'Running at once'], { ignoreCase: true });
  await expect(sec.locator('.srow .snm > span:first-child')).toHaveText(['Into main: ask me', 'Task work: ask me', 'Way of working', 'Judge', 'Required review paths', 'Before an unattended run', 'Small fixes', 'Reviewer from another model family', 'Auto-advance', 'What seats may do', 'Lead turn budget', 'Hand over at context', 'Writers', 'Heavy work on this Mac']);
  await expect(sec).not.toContainText('Outward card');
  await expect(sec.locator('.place-always')).toContainText('Always on. An agent cannot change these rules, its permissions or the judge, and cannot approve for you.');
  await expect(sec).toContainText('Mail, posts and payments always wait on an Outbox card (Settings > Permissions & Approvals).');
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
  await sec.getByRole('radio', { name: 'One at a time' }).click();
  await expect.poll(() => place(core, project).one_heavy).toBe(true);
  const family = sec.getByRole('switch', { name: 'Reviewer from another model family' });
  await expect(family).toBeChecked();
  await family.click();
  await expect.poll(() => place(core, project).reviewer_family).toBe(false);
  await sec.locator('[data-row="turn-budget"] [data-off-toggle]').click();
  await expect.poll(() => place(core, project).turn_budget).toBe(0);
  // Saved in the project's playbook file, which Open as file opens.
  await sec.getByRole('button', { name: 'Open as file' }).click();
  const file = path.join(project, '.nunchiro/playbook.toml');
  await expect.poll(() => fs.existsSync(file) && fs.readFileSync(file, 'utf8')).toContain('into_main_ask = false');
  await expect.poll(() => core.opened()).toContain('playbook.toml');
});

test('team budget and context handover accept custom numeric values, off, reset, and reject invalid input', async ({ app, core }) => {
  const { project } = await scene(app, core);
  await openSettings(app);
  await goPage(app, 'team');
  const sec = app.locator('.settings .place-sec');
  const pick = sec.locator('.place-pick button').first();
  if (await pick.isVisible()) await pick.click();

  const turnsRow = sec.locator('[data-row="turn-budget"]');
  const ctxRow = sec.locator('[data-row="context-handover"]');
  const turnsIn = turnsRow.locator('input[name="place-turns"][type="number"]');
  const ctxIn = ctxRow.locator('input[name="place-context"][type="number"]');

  // Default values displayed in compact numeric controls (150 turns, 80%)
  await expect(turnsIn).toHaveValue('150');
  await expect(ctxIn).toHaveValue('80');
  await expect(ctxRow.locator('.unit')).toHaveText('%');

  // Custom values save cleanly to core & playbook.toml
  await turnsIn.fill('200');
  await turnsIn.press('Enter');
  await expect.poll(() => place(core, project).turn_budget).toBe(200);

  await ctxIn.fill('85');
  await ctxIn.press('Enter');
  await expect.poll(() => place(core, project).context_handover).toBe(85);

  const file = path.join(project, '.nunchiro/playbook.toml');
  await expect.poll(() => fs.existsSync(file) && fs.readFileSync(file, 'utf8')).toContain('coordinator_turn_budget = 200');
  await expect.poll(() => fs.readFileSync(file, 'utf8')).toContain('coordinator_context_handover = 85');

  // Invalid values are rejected (aria-invalid while typing, never persisted, reverted on blur)
  await turnsIn.fill('5000');
  await expect(turnsIn).toHaveAttribute('aria-invalid', 'true');
  await turnsIn.press('Enter');
  await turnsIn.blur();
  await expect(turnsIn).toHaveValue('200');
  expect(place(core, project).turn_budget).toBe(200);

  await ctxIn.fill('30');
  await expect(ctxIn).toHaveAttribute('aria-invalid', 'true');
  await ctxIn.press('Enter');
  await ctxIn.blur();
  await expect(ctxIn).toHaveValue('85');
  expect(place(core, project).context_handover).toBe(85);

  // Typing '-' (badInput) sets aria-invalid and blurring restores saved value without saving none (0)
  await turnsIn.click();
  await turnsIn.selectText();
  await turnsIn.press('Backspace');
  await turnsIn.press('-');
  await expect(turnsIn).toHaveAttribute('aria-invalid', 'true');
  await turnsIn.blur();
  await expect(turnsIn).toHaveValue('200');
  expect(place(core, project).turn_budget).toBe(200);

  // Clearing to blank and blurring restores saved value without saving none (0)
  await ctxIn.fill('');
  await ctxIn.blur();
  await expect(ctxIn).toHaveValue('85');
  expect(place(core, project).context_handover).toBe(85);

  // S6: Clicking stepper + steps from the current valid typed draft rather than stale saved value
  await turnsIn.fill('250');
  await turnsRow.getByRole('button', { name: /More|Increase|Up|\+/i }).or(turnsRow.locator('.sstep > button').last()).click();
  await expect.poll(() => place(core, project).turn_budget).toBe(260);
  await expect(turnsIn).toHaveValue('260');

  // S7: Each None button has a distinct accessible aria-label naming its row
  await expect(turnsRow.locator('[data-off-toggle]')).toHaveAttribute('aria-label', 'Lead turn budget: None');
  await expect(ctxRow.locator('[data-off-toggle]')).toHaveAttribute('aria-label', 'Hand over at context: None');

  // Turning Off via None button or clearing to blank sets 0 (disabled)
  await turnsRow.locator('[data-off-toggle]').click();
  await expect.poll(() => place(core, project).turn_budget).toBe(0);
  await expect(turnsIn).toHaveValue('');

  await ctxIn.fill('');
  await ctxIn.press('Enter');
  await expect.poll(() => place(core, project).context_handover).toBe(0);
  await expect(ctxIn).toHaveValue('');

  // Reset buttons restore defaults (150 and 80; core omits default values on wire)
  await turnsRow.locator('button.sreset').click();
  await expect.poll(() => place(core, project).turn_budget ?? 150).toBe(150);
  await expect(turnsIn).toHaveValue('150');

  await ctxRow.locator('button.sreset').click();
  await expect.poll(() => place(core, project).context_handover ?? 80).toBe(80);
  await expect(ctxIn).toHaveValue('80');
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
    await goPage(app, 'team');
    const pick = app.locator('.settings .place-sec .place-pick button').first();
    if (await pick.isVisible()) await pick.click();
    await expect(app.locator('.settings .place-sec .place-always')).toBeVisible();
    await app.screenshot({ path: path.join(shots, `ls1-f2-top-${scheme}.png`) });
    await app.locator('.settings .place-sec .place-always').scrollIntoViewIfNeeded();
    await app.screenshot({ path: path.join(shots, `ls1-f2-bottom-${scheme}.png`) });
    await app.keyboard.press('Escape');
  }
});

test('ime_place_rules: a composing Enter or Escape keeps the path and judge fields open and stores nothing', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  await openSession(app, a.id);
  await openSettings(app);
  await goPage(app, 'team');
  const sec = app.locator('.settings .place-sec');
  await sec.locator('.place-pick button').first().click();

  await sec.getByRole('button', { name: 'Add path' }).click();
  const dir = sec.getByRole('textbox', { name: 'Path inside the project' });
  await dir.fill('문서/검토');
  await imeKeydown(dir, 'Enter');
  await imeKeydown(dir, 'Escape');
  await expect(dir).toHaveValue('문서/검토');
  expect(place(core, project).review_paths ?? []).toEqual([]);
  await dir.press('Enter');
  await expect.poll(() => place(core, project).review_paths).toEqual(['문서/검토']);

  await sec.getByRole('combobox', { name: 'Judge' }).selectOption('type');
  const judge = sec.getByRole('textbox', { name: 'Judge' });
  await judge.fill('make 검사');
  await imeKeydown(judge, 'Enter');
  await imeKeydown(judge, 'Escape');
  await expect(judge).toHaveValue('make 검사');
  expect(place(core, project).judge).not.toBe('make 검사');
  await judge.press('Enter');
  await expect.poll(() => place(core, project).judge).toBe('make 검사');
});

test('stop_leading: after the Undo toast is gone the menu still takes the role back', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  await openSession(app, a.id);
  await (await headMenu(app)).locator('[data-command="session.coordinate"]').click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  const item = (await headMenu(app)).locator('[data-command="session.stop-coordinate"]');
  await expect(item.locator('.mt')).toHaveText('Stop leading');
  await item.click();
  await expect.poll(() => place(core, project).coordinator ?? '').toBe('');
  await expect(app.locator('.shead [data-coordinator]')).toHaveCount(0);
});
