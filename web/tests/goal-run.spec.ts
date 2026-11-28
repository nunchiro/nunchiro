// Lead structure stage 2 (mockup docs/design/lead-structure-m1 F3): the goal-run chip over the coordinator's composer
// (fixed signals, no model), "Just do it" sends as it is and hides the chip for that session, "Set a judge" sends the
// core's direction step; the Direction card waits for the user's Start (Edit inline, ⌘↩), and "Act, then report" posts it.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test } from './fixtures';
import { owner, repo, tokenClaude } from './leader-990';

const place = (core: Core, project: string) => owner(core, { op: 'task', operation: 'list', project }).Ok.place;
const user = (core: Core, project: string, request: object) => owner(core, { op: 'task', project, ...request });

async function scene(app: Page, core: Core) {
  const sent = await watch(app);
  tokenClaude(core); // a fake Claude that stays at its prompt and reads what it is sent
  const project = repo(core, 'nunchiro');
  fs.writeFileSync(path.join(project, 'package.json'), JSON.stringify({ scripts: { test: 'vitest' } }));
  fs.writeFileSync(path.join(project, 'pnpm-lock.yaml'), '');
  fs.writeFileSync(path.join(project, 'Cargo.toml'), '[workspace]\n');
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

test('direction_card: the draft waits; Edit opens the fields inline; Start (⌘↩) is the user\'s; act-then-report posts it', async ({ app, core }) => {
  const { project } = await scene(app, core);
  user(core, project, { operation: 'direction', text: 'Settings search ships', accept: ['every row findable', '8 languages'], due: '07:00' });
  const card = app.locator('.clist [data-direction="waits"]:not([data-pinned]) .dir-card');
  await expect(card).toBeVisible();
  await expect(card.locator('dd').first()).toHaveText('Settings search ships');
  await expect(card.locator('dd li')).toHaveText(['every row findable', '8 languages']);
  await expect(card).toContainText('pnpm test && cargo test');
  await expect(card).toContainText('4 seats · 150 coordinator turns · stop at 07:00');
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
  await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await app.keyboard.press('Meta+Enter');
  await expect.poll(() => place(core, project).direction?.started).toBeGreaterThan(0);
  // Act, then report: no Start; the card is the run's report.
  user(core, project, { operation: 'direction-drop' });
  user(core, project, { operation: 'unattended', text: 'act' });
  user(core, project, { operation: 'direction', text: 'Docs pass' });
  const report = app.locator('.clist [data-direction="report"] .dir-card');
  await expect(report).toContainText('the run started: act, then report');
  await expect(report.getByRole('button', { name: /^Start/ })).toHaveCount(0);
  // Its stop time came: the core's own tick marks the run stopped and writes the stopped report's row.
  const file = path.join(core.home, 'ledger.json');
  const stored = JSON.parse(fs.readFileSync(file, 'utf8'));
  Object.assign(stored.places[project].direction, { stop: '07:00', stop_at: 1 });
  fs.writeFileSync(file, JSON.stringify(stored));
  const stopped = app.locator('.clist [data-direction="stopped"] .dir-card');
  await expect(stopped).toContainText('Stopped at 07:00');
});

test('direction_card_inline_and_pinned: the card is a row where it was drafted; scrolled out of view, a copy waits by the composer', async ({ app, core }) => {
  const { project, a } = await scene(app, core);
  core.said(a);
  const list = app.locator('.clist');
  await expect(list.locator('.crow', { hasText: 'Hi.' })).toHaveCount(1);
  user(core, project, { operation: 'direction', text: 'Settings search ships' });
  const inline = list.locator('[data-direction="waits"]:not([data-pinned])');
  await expect(inline).toBeVisible();
  // Drawn after the message that was last when it came.
  const index = (l: ReturnType<typeof list.locator>) => l.locator('xpath=ancestor::div[contains(@class,"crow")]').getAttribute('data-index');
  expect(Number(await index(inline))).toBeGreaterThan(Number(await list.locator('.crow', { hasText: 'Hi.' }).getAttribute('data-index')));
  const pinned = app.locator('[data-direction="waits"][data-pinned]');
  await expect(pinned).toHaveCount(0);
  // Many messages later the row is far above: the copy near the composer keeps Start in reach.
  for (let i = 0; i < 12; i++) core.said(a);
  await expect(list.locator('.crow', { hasText: 'Hi.' }).last()).toBeVisible();
  await expect(pinned).toBeVisible();
  await pinned.getByRole('button', { name: /^Start/ }).click();
  await expect.poll(() => place(core, project).direction?.started).toBeGreaterThan(0);
  await expect(pinned).toHaveCount(0);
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
    await expect(app.locator('.clist [data-direction="waits"] .dir-card')).toBeVisible();
    await app.screenshot({ path: path.join(shots, `ls2-f3-card-${scheme}.png`) });
    user(core, project, { operation: 'direction-drop' });
    await box(app).fill('');
  }
});
