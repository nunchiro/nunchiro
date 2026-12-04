// Lead structure stage 2 (mockup docs/design/lead-structure-m1 F3): the goal-run chip over the coordinator's composer
// (fixed signals, no model), "Just do it" sends as it is and hides the chip for that session, "Set a judge" sends the
// core's direction step; the Direction card waits for the user's Start (Edit inline, ⌘↩), and "Act, then report" posts it.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test } from './fixtures';
import { asSeat, owner, repo, tokenClaude, tokenOf } from './leader-990';

const place = (core: Core, project: string) => owner(core, { op: 'task', operation: 'list', project }).Ok.place;
const user = (core: Core, project: string, request: object) => owner(core, { op: 'task', project, ...request });

async function scene(app: Page, core: Core) {
  const sent = await watch(app);
  tokenClaude(core); // a fake Claude that stays at its prompt and reads what it is sent
  const project = repo(core, 'nunchiro');
  fs.writeFileSync(path.join(project, 'package.json'), JSON.stringify({ scripts: { test: 'vitest' } }));
  fs.writeFileSync(path.join(project, 'pnpm-lock.yaml'), '');
  fs.writeFileSync(path.join(project, 'Cargo.toml'), '[workspace]\n');
  // The judge comes from the manifests committed on the default branch, never from the working tree.
  execFileSync('git', ['-C', project, 'add', '.']);
  execFileSync('git', ['-C', project, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-q', '-m', 'manifests']);
  const a = core.agent(project, 'Settings search', 'never');
  const b = core.agent(project, 'Search index', 'never');
  const c = core.agent(project, 'Keyboard map', 'never');
  for (const s of [a, b, c]) core.hook(s.id, 'UserPromptSubmit');
  user(core, project, { operation: 'coordinator', text: a.id });
  await openWindow(app, {}, core);
  await app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"]`).click();
  // Its turn ends: the composer sends at once instead of holding the words for the turn's end.
  core.hook(a.id, 'Stop');
  return { project, a, b, c, sent };
}
const box = (app: Page) => app.locator('.composer .cbox textarea').first();
/** Every request the window sends to the core, as text (the chip's words travel in one of them). */
async function watch(app: Page) {
  const sent: string[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      if (typeof m === 'string') sent.push(m);
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return sent;
}

test('goal_chip: fixed signals show it on the coordinator only; Just do it sends as it is and hides it there; Set a judge adds the direction step', async ({ app, core }) => {
  const { b, sent } = await scene(app, core);
  const said = () => sent.join('\n');
  const chip = app.locator('[data-goal-chip]');
  await box(app).fill('Rename the button');
  await expect(chip).toHaveCount(0);
  // Away words.
  await box(app).fill("Finish all of settings search tonight while I'm away");
  await expect(chip).toContainText('This looks like a goal run: set a judge?');
  await box(app).fill('Tidy the readme');
  await expect(chip).toHaveCount(0);
  // Two other open sessions named.
  await box(app).fill('Pull Search index and Keyboard map together');
  await expect(chip).toBeVisible();
  await chip.getByRole('button', { name: 'Set a judge' }).click();
  await expect.poll(said).toContain('nunchiro task direction');
  await box(app).fill('Keep going overnight');
  await chip.getByRole('button', { name: 'Just do it' }).click();
  await expect.poll(said).toContain('Keep going overnight');
  expect(said().split('Keep going overnight')[1] ?? '').not.toContain('nunchiro task direction');
  // Dismissed for this session: the same signals show nothing now.
  await box(app).fill('Finish it tonight');
  await expect(chip).toHaveCount(0);
  // Not the coordinator: never.
  await app.locator(`.tree button.row.wt2[data-menu-session="${b.id}"]`).click();
  await box(app).fill('Finish it tonight while I am away');
  await expect(chip).toHaveCount(0);
});

test('goal_signal_names: two open tasks named are a signal, as two sessions are; one is not', async () => {
  const { goalSignal } = await import('../src/lead/goal');
  const tasks = ['Row index rebuild', 'Focus ring polish', 'Docs'];
  expect(goalSignal('Do the row index rebuild and the focus ring polish', [], tasks)).toBe(true);
  expect(goalSignal('Do the row index rebuild', [], tasks)).toBe(false);
  expect(goalSignal('Fix the docs and the docs', [], tasks)).toBe(false); // short names and repeats do not count
});

test('goal_chip_enter: Enter sends exactly what was typed, chip or not; only Set a judge adds the direction step', async ({ app, core }) => {
  const { sent } = await scene(app, core);
  await box(app).fill("Keep the build green while I'm away");
  await expect(app.locator('[data-goal-chip]')).toBeVisible();
  await box(app).press('Enter');
  await expect.poll(() => sent.join('\n')).toContain("Keep the build green while I'm away");
  expect(sent.join('\n')).not.toContain('nunchiro task direction');
});

test('goal_signal_words: names match as whole words; "tonight" alone is no signal', async () => {
  const { goalSignal } = await import('../src/lead/goal');
  const tasks = ['Search index', 'Keyboard map'];
  expect(goalSignal('Fix the search index and the keyboard map', [], tasks)).toBe(true);
  expect(goalSignal('Fix the searching indexes and the keyboard maps', [], tasks)).toBe(false);
  expect(goalSignal('Ship it tonight', [], [])).toBe(false);
  expect(goalSignal('Keep going overnight', [], [])).toBe(true);
});

test('direction_card: the draft waits; Edit opens the fields inline; Start (⌘↩) is the user\'s; act-then-report posts it', async ({ app, core }) => {
  const { project } = await scene(app, core);
  user(core, project, { operation: 'direction', text: 'Settings search ships', accept: ['every row findable', '8 languages'], due: '07:00' });
  const card = app.locator('[data-direction="waits"] .dir-card');
  await expect(card).toBeVisible();
  await expect(card.locator('dd').first()).toHaveText('Settings search ships');
  await expect(card.locator('dd li')).toHaveText(['every row findable', '8 languages']);
  await expect(card).toContainText('pnpm test && cargo test');
  await expect(card).toContainText(/150 coordinator turns · stop at 07:00( tomorrow)?/);
  await expect(card).toContainText('Merging into main, anything outward');
  await card.getByRole('button', { name: 'Edit' }).click();
  await card.getByRole('textbox', { name: 'Goal' }).fill('Settings search ships, keyboard first');
  await card.getByRole('textbox', { name: 'Judge' }).fill('pnpm test');
  await card.getByRole('textbox', { name: 'Stop at' }).fill('7pm');
  await expect(card.getByRole('button', { name: /^Start/ })).toBeDisabled();
  await card.getByRole('textbox', { name: 'Stop at' }).fill('06:30');
  await card.getByRole('button', { name: /^Start/ }).click();
  await expect.poll(() => place(core, project).direction?.started).toBeGreaterThan(0);
  const d = place(core, project).direction;
  expect([d.goal, d.judge, d.stop]).toEqual(['Settings search ships, keyboard first', 'pnpm test', '06:30']);
  await expect(card).toHaveCount(0);
  // ⌘↩ starts a waiting card when the focus is nowhere in particular.
  user(core, project, { operation: 'direction-drop' });
  user(core, project, { operation: 'direction', text: 'Docs pass' });
  await expect(card).toBeVisible();
  // ⌘↩ in the composer, or in a terminal, is theirs: the card does not start.
  await box(app).focus();
  await app.keyboard.press('Meta+Enter');
  await app.evaluate(() => {
    const term = document.createElement('textarea');
    term.className = 'xterm-helper-textarea';
    document.body.appendChild(term);
    term.focus();
  });
  await app.keyboard.press('Meta+Enter');
  await app.waitForTimeout(300);
  expect(place(core, project).direction?.started).toBeUndefined();
  await app.evaluate(() => document.querySelector('.xterm-helper-textarea')?.remove());
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await app.keyboard.press('Meta+Enter');
  await expect.poll(() => place(core, project).direction?.started).toBeGreaterThan(0);
  // Act, then report: no Start; the card is the run's report.
  user(core, project, { operation: 'direction-drop' });
  user(core, project, { operation: 'unattended', text: 'act' });
  user(core, project, { operation: 'direction', text: 'Docs pass' });
  const report = app.locator('[data-direction="report"] .dir-card');
  await expect(report).toContainText('the run started: act, then report');
  await expect(report.getByRole('button', { name: /^Start/ })).toHaveCount(0);
  // Its stop time came (the core marks the run stopped; the clock is the core's own): the card is the stopped report.
  const file = path.join(core.home, 'ledger.json');
  const stored = JSON.parse(fs.readFileSync(file, 'utf8'));
  const key = Object.keys(stored.places).find((k) => k === project) ?? project;
  Object.assign(stored.places[key].direction, { stop: '07:00', stop_at: 1, stopped: Date.now() });
  fs.writeFileSync(file, JSON.stringify(stored));
  await app.evaluate(() => window.dispatchEvent(new Event('focus')));
  const stopped = app.locator('[data-direction="stopped"] .dir-card');
  await expect(stopped).toContainText(/Stopped at \d\d:\d\d/);
});

test('direction_card_unreviewed: the card lists the commits since the coordinator was named that were not reviewed; Start accepts them', async ({ app, core }) => {
  const { project } = await scene(app, core);
  fs.writeFileSync(path.join(project, 'notes.txt'), 'by hand\n');
  const git = (...args: string[]) => execFileSync('git', ['-C', project, '-c', 'user.name=t', '-c', 'user.email=t@t', ...args]);
  git('add', 'notes.txt');
  git('commit', '-qm', 'a fix by hand');
  user(core, project, { operation: 'direction', text: 'Docs pass' });
  const card = app.locator('[data-direction="waits"] .dir-card');
  const listed = card.locator('[data-unreviewed="1"]');
  await expect(listed).toContainText('not reviewed: 1');
  await expect(listed.locator('li code')).toHaveText(/^[0-9a-f]{12} a fix by hand$/);
  await card.getByRole('button', { name: /^Start/ }).click();
  await expect.poll(() => place(core, project).direction?.started).toBeGreaterThan(0);
  expect(place(core, project).trusted).toBe(place(core, project).direction?.base);
  // A place with no trusted point: the card says there is nothing to list from.
  user(core, project, { operation: 'direction-drop' });
  const file = path.join(core.home, 'ledger.json');
  const stored = JSON.parse(fs.readFileSync(file, 'utf8'));
  delete stored.places[Object.keys(stored.places).find((k) => k === project) ?? project].trusted;
  fs.writeFileSync(file, JSON.stringify(stored));
  user(core, project, { operation: 'direction', text: 'First run' });
  await expect(card.locator('[data-untrusted]')).toHaveText('Start accepts the checkout as it is now; there is no earlier point to list from.');
});

test('budget_card: at 80% of the run budget a card shows each account; Add 10% gives this run 10 more points', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  user(core, project, { operation: 'unattended', text: 'act' });
  user(core, project, { operation: 'direction', text: 'Docs pass' });
  // Claude's status line tells the week's share (ticket 1036), as it does after each message.
  const week = (used: number) => core.hook(a.id, 'StatusLine', { rate_limits: { seven_day: { used_percentage: used, resets_at: Math.floor(Date.now() / 1000) + 86_400 } } });
  week(30);
  week(50);
  await app.locator('#icon-decisions').click();
  const card = app.locator('.dw [data-budget-card="run"]');
  await expect(card).toContainText('Run budget nearly used');
  await expect(card).toContainText('20 of 25% of the week used');
  await expect(card.locator('[data-budget-line]')).toHaveText(['Claude · Default: 20 of 25% of its week']);
  await card.locator('[data-act="add-budget"]').click();
  await expect.poll(() => place(core, project).direction?.budget?.extra).toBe(10);
  await expect(card).toHaveCount(0);
});

test('goal_end_card: with no judge the coordinator\'s done is the user\'s card; Not now keeps the run, End the run ends it', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  user(core, project, { operation: 'judge', text: '' });
  user(core, project, { operation: 'unattended', text: 'act' });
  user(core, project, { operation: 'direction', text: 'Docs pass' });
  const token = await tokenOf(core, a.id);
  const done = () => asSeat(core, token, 'task', 'goal-done', '--json');
  expect(JSON.stringify(done())).toContain('the user ends it');
  expect(place(core, project).direction?.ended).toBeUndefined();
  await app.locator('#icon-decisions').click();
  const card = app.locator('.dw [data-goal-end-card]');
  await expect(card).toContainText('End the goal run?');
  await expect(card).toContainText('Docs pass');
  await card.locator('[data-act="not-now"]').click();
  await expect(card).toHaveCount(0);
  expect(place(core, project).direction?.ended).toBeUndefined();
  done();
  await card.locator('[data-act="end-run"]').click();
  await expect.poll(() => place(core, project).direction?.ended).toBeGreaterThan(0);
});

// Pictures on request: PW_OPT_IN=shots ... --project shots -g goal_run_shots (light and dark), for the mockup check.
test('goal_run_shots @shots: F3 the chip, then the Direction card', async ({ app, core }) => {
  const shots = path.join(REPO, '.scratch/shots');
  fs.mkdirSync(shots, { recursive: true });
  const { project } = await scene(app, core);
  for (const scheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    await box(app).fill("Finish all of settings search tonight while I'm away, including the keyboard map and the 7 languages.");
    await expect(app.locator('[data-goal-chip]')).toBeVisible();
    await app.screenshot({ path: path.join(shots, `ls2-f3-chip-${scheme}.png`) });
    user(core, project, { operation: 'direction', text: 'Settings search ships: every row findable, keyboard first, all 8 languages.', accept: ["Typing any row's words finds it in under 100 ms", '↑ ↓ ↩ and Esc work without the mouse', 'The 7 translations are in, no English left'], due: '07:00' });
    await expect(app.locator('[data-direction="waits"] .dir-card')).toBeVisible();
    await app.screenshot({ path: path.join(shots, `ls2-f3-card-${scheme}.png`) });
    user(core, project, { operation: 'direction-drop' });
    await box(app).fill('');
  }
});
