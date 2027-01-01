// Any session can lead its project from its ⋯ menu, the tree row menu or ⌘K, with a 10 s Undo; the project's page in
// Settings holds the user's rules.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test, imeKeydown } from './fixtures';
import { harness } from './tree-harness';
import { bar } from './d5b';
import { handover, mates, openSeat, owner, repo, tokenClaude, tokenOf, worker } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage, projectTab } from './settings-nav';

const place = (core: Core, project: string) => owner(core, { op: 'task', operation: 'list', project }).Ok.place;

async function openRules(app: Page) {
  await openSettings(app);
  await goPage(app, 'projects');
  await app.locator('.pj-row .pj-open').first().click();
  return projectTab(app, 'Lead and rules');
}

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

test('a resumable bot keeps the Lead row and its teammate after a core restart', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'demo');
  mates(core, [{ id: 'lead-main', name: 'Kestrel', project, lead: true }, { id: 'mate-ori', name: 'Ori', project }]);
  await openWindow(app, {}, core);
  const lead = await openSeat(app, core, 'Kestrel');
  const worker = await openSeat(app, core, 'Ori');
  const seat = (id: string) => app.locator(`.tree .wt2[data-menu-session="${id}"]`);
  await expect(seat(lead).locator('.coord-badge')).toHaveText('Lead');
  await expect(seat(worker)).toHaveCount(0);
  core.run(['serve', 'stop', '--yes']);
  await expect.poll(() => core.proc.exitCode !== null, { timeout: 10_000 }).toBe(true);
  await core.restart();
  await app.addInitScript((boot) => void (window.__NUNCHIRO__ = boot), core.boot());
  await app.goto('/');
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await expect(seat(lead)).toContainText('Kestrel');
  await expect(seat(lead).locator('.coord-badge')).toHaveText('Lead');
  await expect(seat(worker)).toHaveCount(0);
});

test('one Lead collects both counts and former worker asks, and Lineage keeps their original chat', async ({ app, core }) => {
  const { old, kid } = await handover(core, core.project('nunchiro'));
  const patch = await harness(app);
  patch({ 'board-codex': { st: 'need' } });
  await openWindow(app, {}, core);
  const rows = app.locator('.tree .grp[data-project] .wt2[data-menu-session]');
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText('Sonnet');
  await expect(rows.locator('.cpill')).toHaveText('2');
  await expect(rows).toContainText('1 needs you');
  patch({ Lead: { model: 'haiku', account: 'test' }, 'Opus 5.6': { st: 'need', kind: 'codex', as: 'Lead' }, 'board-codex': { st: 'need' } });
  await expect(rows).toContainText('Haiku');
  await expect(rows.locator('.pre')).toHaveCount(0);
  patch({ Lead: { model: 'haiku', account: 'test' }, 'Opus 5.6': { st: 'need' }, 'board-codex': { st: 'need' } });
  await expect(rows).toContainText('2 needs you');
  await app.setViewportSize({ width: 640, height: 800 });
  const showTree = app.getByRole('button', { name: 'Show left sidebar' });
  if (await showTree.isVisible()) await showTree.click();
  await app.locator('.sbar.l').first().evaluate((e) => { (e as HTMLElement).style.width = '220px'; });
  await expect(rows.locator('.ricon .agent-logo.claude')).toBeVisible();
  for (const height of [18, 20, 24, 30, 34, 44]) {
    const layout = await rows.evaluate((e, h) => {
      document.documentElement.dataset.density = 'typed';
      document.documentElement.style.setProperty('--row', h + 'px');
      const row = e.getBoundingClientRect();
      const head = e.closest('.grp')!.querySelector('.head .n b')!.getBoundingClientRect();
      const parts = Array.from(e.querySelectorAll('.ricon, .coord-badge, .nm, .cpill, .lead-needs'), (p) => p.getBoundingClientRect());
      return [row.height, parts[0].width, Math.abs(head.x - parts[0].x) <= 1,
        parts.every((r, i) => r.width > 0 && r.top >= row.top && r.bottom <= row.bottom && r.right <= row.right && (!i || r.left >= parts[i - 1].right)),
        row.right - parts[4].right >= 2];
    }, height);
    expect(layout).toEqual([height, Math.min(28, height - 2), true, true, true]);
  }
  await app.locator('.tree .cpill-hit').click();
  const lineage = app.locator('[data-sec="lineage"]');
  await expect(lineage.locator('.insp-count')).toHaveText('2');
  await expect(lineage).toContainText('From Opus 5.6 · 1');
  const chat = lineage.getByRole('button', { name: 'Open chat' });
  await chat.click();
  await expect(app.locator(`.tab[data-tab="${old}"]`)).toHaveAttribute('aria-selected', 'true');
  if (await showTree.isVisible()) await showTree.click();
  await app.locator('.tree .cpill-hit').click();
  await expect(chat).toBeVisible();
  patch({ 'Opus 5.6': { st: 'need' } });
  core.cli('session', 'close', kid.id);
  await expect(lineage.locator('.insp-count')).toHaveText('1');
  await expect(chat).toHaveCount(0);
  if (await showTree.isVisible()) await showTree.click();
  await expect(rows.locator('.lead-needs')).toHaveText('1 needs you');
  await bar(app, 'right').getByRole('button', { name: 'History', exact: true }).click();
  const entry = app.locator(`[data-history="${old}"] .hr-go`);
  await expect(entry).toBeVisible();
  await entry.click();
  await expect(app.locator(`.tab[data-tab="${old}"]`)).toHaveAttribute('aria-selected', 'true');
});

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
  await expect(app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"] .coord-badge`)).toBeVisible();
  await expect(app.locator('.coord-line')).toContainText('This session now leads nunchiro. Its rules: Settings > Projects.');
  await expect(app.locator('.coord-offer')).toContainText('Give it a bot?');
  // The other session's menu says ahead of time who stops coordinating; the click moves the role, Undo brings it back.
  await openSession(app, b.id);
  menu = await headMenu(app);
  await expect(menu.locator('[data-command="session.coordinate"] .mnote')).toHaveText('Settings search stops leading. Its tasks stay.');
  await menu.locator('[data-command="session.coordinate"]').click();
  await expect.poll(() => place(core, project).coordinator).toBe(b.id);
  await expect(app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"] .coord-badge`)).toHaveCount(0);
  await app.locator('.coord-line').getByRole('button', { name: 'Undo' }).click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  // The lead has a row in the tree (the other session is a tab only); the row's own menu has the command too.
  await expect(app.locator(`.tree button.row.wt2[data-menu-session="${b.id}"]`)).toHaveCount(0);
  await app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"]`).click({ button: 'right' });
  await expect(app.getByRole('menu').locator('[data-command="session.coordinate"]')).toBeVisible();
});

test('workers_that_stay: the line says how many running workers stay with the session that led, and Undo takes it away', async ({ app, core }) => {
  tokenClaude(core);
  const { project, a, b } = await scene(app, core);
  const line = app.locator('.coord-line:not(.coord-stays)');
  const stays = app.locator('.coord-stays');
  const lead = async (id: string) => {
    await openSession(app, id);
    await (await headMenu(app)).locator('[data-command="session.coordinate"]').click();
    await expect.poll(() => place(core, project).coordinator).toBe(id);
    await expect(line).toContainText('This session now leads nunchiro.');
  };
  const count = app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"] .cpill`);
  await lead(a.id);
  await expect(stays).toHaveCount(0); // nobody led before
  const token = await tokenOf(core, a.id);
  const docs = await worker(core, token, project, 'docs');
  await worker(core, token, project, 'login');
  await expect(count).toHaveText('2');
  await lead(b.id);
  await expect(stays).toHaveText('2 workers stay with Settings search until they end.');
  await line.getByRole('button', { name: 'Undo' }).click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  await expect(stays).toHaveCount(0);
  // One that ended is not counted.
  core.cli('session', 'close', docs.id);
  await expect(count).toHaveText('1');
  await lead(b.id);
  await expect(stays).toHaveText('1 worker stays with Settings search until it ends.');
});

test('tree_no_lead_line: two running agents and no Lead: the tree says no line about a Lead, and the menus still offer one', async ({ app, core }) => {
  const { a } = await scene(app, core);
  await expect(app.locator('.tab[data-tab]')).toHaveCount(2);
  await expect(app.locator('[data-lead-suggest]')).toHaveCount(0);
  await expect(app.locator('.tree')).not.toContainText('A Lead can run them for you.');
  await openSession(app, a.id);
  await expect((await headMenu(app)).locator('[data-command="session.coordinate"]')).toBeEnabled();
  await app.keyboard.press('Escape');
  await app.locator('.tree .grp[data-project] .row.head .n').first().click({ button: 'right' });
  await expect(app.getByRole('menuitem', { name: 'Add a Lead to this project…' })).toBeVisible();
});

test('coordinator_no_nudge_and_time: the tree offers no Lead before and after the menu names one, and the row keeps its time whole', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  await openSession(app, a.id);
  const nudge = app.locator('[data-lead-suggest]');
  await expect(nudge).toHaveCount(0);
  await (await headMenu(app)).locator('[data-command="session.coordinate"]').click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  await expect(nudge).toHaveCount(0);
  // A narrow tree: the Lead row's time stays whole; its name gives way.
  await app.locator('.tree').evaluate((el) => ((el as HTMLElement).style.width = '190px'));
  const row = app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"]`);
  await expect(row.locator('.coord-badge')).toBeVisible();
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
  // Look v34 S3-3 (rule A): a tint field with no dashed outline, and a quiet button with no outline.
  const box = await line.evaluate((el) => { const s = getComputedStyle(el); return [s.borderTopStyle, s.backgroundColor]; });
  expect(box[0]).toBe('none');
  expect(box[1]).not.toBe('rgba(0, 0, 0, 0)');
  await expect(line.locator('.btn')).toHaveCount(1);
  expect(await line.locator('.btn').evaluate((el) => getComputedStyle(el).borderTopColor)).toBe('rgba(0, 0, 0, 0)');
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

test('rules_switchboard: the project page has the merge rules, the checks, the rules while it works and the Always-on box', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  await openSession(app, a.id);
  const sec = await openRules(app);
  await expect(sec.locator('section h2')).toHaveText(['Lead', 'Checks', 'While it works']);
  await expect(sec.locator('.srow .snm > span:first-child')).toHaveText(['No Lead yet', 'Reviews', 'Reviewer from another maker', 'Test command', 'Always review these paths', 'What workers may do', 'Before an unattended run', 'Small fixes by the Lead', 'Auto-advance', 'Heavy work on this Mac', 'Writers', 'These rules are also in a file in the project.']);
  await expect(sec).not.toContainText('Live seats');
  await expect(sec.locator('.place-always')).toContainText('Always on. An agent cannot change these rules, its permissions or the test command, and cannot approve for you.');
  await expect(sec).toContainText('Mail, posts and payments always wait on an Outbox card (Settings > Permissions & Approvals).');
  // Defaults, then each new rule as the core stores it.
  const merge = (await projectTab(app, 'Worktrees')).getByRole('radiogroup', { name: 'Ask me before a merge' });
  await expect(merge.getByRole('radio')).toHaveCount(3);
  await expect(merge.getByRole('radio', { name: 'Default branch' })).toBeChecked();
  await merge.getByRole('radio', { name: 'Never' }).click();
  await expect.poll(() => place(core, project).ask_main).toBe(false);
  await projectTab(app, 'Lead and rules');
  const judge = sec.getByRole('combobox', { name: 'Test command' });
  await expect(judge.locator('option')).toHaveText(['Automatic (pnpm test && cargo test)', 'None', 'Custom…']);
  await judge.selectOption('none');
  await expect.poll(() => place(core, project).judge).toBe('');
  // Custom…: the user types a command; it is stored as the judge and listed.
  await judge.selectOption('type');
  const field = sec.getByRole('textbox', { name: 'Test command' });
  await field.fill('make check');
  await field.press('Enter');
  await expect.poll(() => place(core, project).judge).toBe('make check');
  await expect(sec.getByRole('combobox', { name: 'Test command' }).locator('option')).toHaveText(['Automatic (pnpm test && cargo test)', 'None', 'make check', 'Custom…']);
  await sec.getByRole('button', { name: 'Add path' }).click();
  await sec.getByRole('textbox', { name: 'Path inside the project' }).fill('crates/core/src/ledger');
  await sec.getByRole('textbox', { name: 'Path inside the project' }).press('Enter');
  await expect.poll(() => place(core, project).review_paths).toEqual(['crates/core/src/ledger']);
  await sec.getByRole('radiogroup', { name: 'Before an unattended run' }).getByRole('radio', { name: 'Start' }).click();
  await expect.poll(() => place(core, project).unattended).toBe('act');
  await sec.getByRole('switch', { name: 'Small fixes by the Lead' }).click();
  await expect.poll(() => place(core, project).small_fixes).toBe(false);
  await sec.getByRole('radio', { name: 'One at a time' }).click();
  await expect.poll(() => place(core, project).one_heavy).toBe(true);
  const family = sec.getByRole('switch', { name: 'Reviewer from another maker' });
  await expect(family).toBeChecked();
  await family.click();
  await expect.poll(() => place(core, project).reviewer_family).toBe(false);
  // Saved in the project's playbook file, which Open rules file opens.
  await sec.getByRole('button', { name: 'Open rules file' }).click();
  const file = path.join(project, '.nunchiro/playbook.toml');
  await expect.poll(() => fs.existsSync(file) && fs.readFileSync(file, 'utf8')).toContain('into_main_ask = false');
  await expect.poll(() => core.opened()).toContain('playbook.toml');
});

// The error of a rule that did not save, or of the file that did not open, sits on its own row and moves with the next.
test('rules_switchboard_failed: a rule the core refuses says so on its own row', async ({ app, core }) => {
  await scene(app, core);
  await app.routeWebSocket(/\/ws/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const frame = JSON.parse(String(m));
      if (['small-fixes', 'merge-rule', 'heavy', 'playbook-file'].includes(frame?.request?.operation)) ws.send(JSON.stringify({ id: frame.id, response: { Err: 'refused' } }));
      else server.send(m);
    });
  });
  await app.reload();
  const sec = await openRules(app);
  const err = sec.locator('.place-err');
  for (const control of [app.getByRole('switch', { name: 'Small fixes by the Lead' }), app.getByRole('radio', { name: 'One at a time' }), app.getByRole('button', { name: 'Open rules file' })]) {
    const row = sec.locator('.srow').filter({ has: control });
    await row.locator(control).click();
    await expect(err).toHaveCount(1);
    await expect(row.locator('.place-err')).toBeVisible();
  }
  const wt = await projectTab(app, 'Worktrees');
  await wt.getByRole('radio', { name: 'Never' }).click();
  await expect(wt.locator('[data-row="projects.mergeAsk"] .place-err')).toBeVisible();
  await expect(wt.getByRole('radiogroup', { name: 'Ask me before a merge' }).getByRole('radio', { name: 'Default branch' })).toBeChecked();
});

test('review_paths_are_never_cut: a path at the limit of the core is stored whole, and a longer one stays in its field with the error', async ({ app, core }) => {
  const { project } = await scene(app, core);
  const sec = await openRules(app);
  const field = sec.getByRole('textbox', { name: 'Path inside the project' });
  const full = `${'folder/'.repeat(28)}last`; // 200 characters
  await sec.getByRole('button', { name: 'Add path' }).click();
  await field.pressSequentially(full);
  await field.press('Enter');
  await expect.poll(() => place(core, project).review_paths).toEqual([full]);
  await sec.getByRole('button', { name: 'Add path' }).click();
  await field.pressSequentially(`${full}er`);
  await field.press('Enter');
  const row = sec.locator('.srow').filter({ has: app.getByRole('textbox', { name: 'Path inside the project' }) });
  await expect(row.locator('.place-err')).toHaveText('That did not change. Try again.');
  await expect(field).toHaveValue(`${full}er`);
  expect(place(core, project).review_paths).toEqual([full]);
});

test('add_path_enter_closes_the_field: Enter with no text or with a path that is there gives the focus to the button and does not press it', async ({ app, core }) => {
  const { project } = await scene(app, core);
  owner(core, { op: 'task', operation: 'review-paths', project, text: 'src/auth' });
  const sec = await openRules(app);
  const button = sec.getByRole('button', { name: 'Add path' });
  const field = sec.getByRole('textbox', { name: 'Path inside the project' });
  await expect(sec.locator('.place-path')).toHaveCount(1);
  for (const text of ['', 'src/auth']) {
    await button.click();
    await field.fill(text);
    await field.press('Enter');
    await expect(button).toBeFocused();
    await expect(field).toHaveCount(0);
  }
});

test('add_path_late_answer: the end of a save closes only the field that it belongs to, not a newer one', async ({ app, core }) => {
  const { project } = await scene(app, core);
  let held: (() => void) | null = null;
  await app.routeWebSocket(/\/ws/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      if (JSON.parse(String(m))?.request?.operation === 'review-paths' && !held) held = () => server.send(m);
      else server.send(m);
    });
  });
  await app.reload();
  const sec = await openRules(app);
  const field = sec.getByRole('textbox', { name: 'Path inside the project' });
  await sec.getByRole('button', { name: 'Add path' }).click();
  await field.fill('src/first');
  await field.press('Enter');
  await expect.poll(() => !!held).toBe(true);
  await field.press('Escape');
  await sec.getByRole('button', { name: 'Add path' }).click();
  await field.fill('src/second');
  held!();
  await expect(sec.locator('.place-path')).toHaveText(['src/first']);
  await expect(field).toHaveValue('src/second');
  await expect(field).toBeFocused();
  await field.press('Enter');
  await expect.poll(() => place(core, project).review_paths).toEqual(['src/first', 'src/second']);
  await expect(field).toHaveCount(0);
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
    await goPage(app, 'projects');
    const pick = app.locator('.pj-row .pj-open').first();
    await expect(app.locator('.pj-row, .pj-one').first()).toBeVisible();
    if (await pick.isVisible()) await pick.click();
    await projectTab(app, 'Lead and rules');
    await app.screenshot({ path: path.join(shots, `ls1-f2-top-${scheme}.png`) });
    await app.locator('.settings .place-always').scrollIntoViewIfNeeded();
    await app.screenshot({ path: path.join(shots, `ls1-f2-bottom-${scheme}.png`) });
    await app.keyboard.press('Escape');
  }
});

test('ime_place_rules: a composing Enter or Escape keeps the path and judge fields open and stores nothing', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  await openSession(app, a.id);
  const sec = await openRules(app);

  await sec.getByRole('button', { name: 'Add path' }).click();
  const dir = sec.getByRole('textbox', { name: 'Path inside the project' });
  await dir.fill('문서/검토');
  await imeKeydown(dir, 'Enter');
  await imeKeydown(dir, 'Escape');
  await expect(dir).toHaveValue('문서/검토');
  expect(place(core, project).review_paths ?? []).toEqual([]);
  await dir.press('Enter');
  await expect.poll(() => place(core, project).review_paths).toEqual(['문서/검토']);

  await sec.getByRole('combobox', { name: 'Test command' }).selectOption('type');
  const judge = sec.getByRole('textbox', { name: 'Test command' });
  await judge.fill('make 검사');
  await imeKeydown(judge, 'Enter');
  await imeKeydown(judge, 'Escape');
  await expect(judge).toHaveValue('make 검사');
  expect(place(core, project).judge).not.toBe('make 검사');
  await judge.press('Enter');
  await expect.poll(() => place(core, project).judge).toBe('make 검사');
});

test('lead_answer_that_was_overtaken: an older team list that arrives last does not bring the earlier Lead back', async ({ app, core }) => {
  let hold = false;
  let late: (() => void) | undefined;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    let held: number | undefined;
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (hold && frame?.request?.op === 'team_list') [hold, held] = [false, frame.id];
      server.send(m);
    });
    server.onMessage((m) => {
      const frame = typeof m === 'string' && held !== undefined ? JSON.parse(m) : null;
      if (frame?.id === undefined || frame.id !== held) return ws.send(m);
      held = undefined;
      late = () => ws.send(m);
    });
  });
  const { project, a, b } = await scene(app, core);
  const lead = app.locator('.shead [data-coordinator]');
  await openSession(app, a.id);
  await (await headMenu(app)).locator('[data-command="session.coordinate"]').click();
  await expect(lead).toHaveText('Lead');
  // One more running session: the window asks who leads. The core answers with the first Lead, and the answer is late.
  hold = true;
  core.shell(project, 'One more');
  await expect.poll(() => !!late).toBe(true);
  await openSession(app, b.id);
  await expect(lead).toHaveCount(0);
  await (await headMenu(app)).locator('[data-command="session.coordinate"]').click();
  await expect.poll(() => place(core, project).coordinator).toBe(b.id);
  await expect(lead).toHaveText('Lead');
  late!();
  await app.waitForTimeout(500); // the window has read the late answer
  await expect(lead).toHaveText('Lead', { timeout: 1000 });
  await openSession(app, a.id);
  await expect(lead).toHaveCount(0);
});

test('stop_leading: after the Undo toast is gone the menu still takes the role back', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  await openSession(app, a.id);
  await (await headMenu(app)).locator('[data-command="session.coordinate"]').click();
  await expect.poll(() => place(core, project).coordinator).toBe(a.id);
  await expect(app.locator('.shead [data-coordinator]')).toHaveText('Lead'); // the window knows it too: an open menu keeps its items
  const item = (await headMenu(app)).locator('[data-command="session.stop-coordinate"]');
  await expect(item.locator('.mt')).toHaveText('Stop leading');
  await item.click();
  await expect.poll(() => place(core, project).coordinator ?? '').toBe('');
  await expect(app.locator('.shead [data-coordinator]')).toHaveCount(0);
});
