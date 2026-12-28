// The questions before something is removed or stopped, and the full text of a question, take the shared resize. Only their
// size changes: long text scrolls, the answers stay in view, and a drag is never an answer.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { board, card, cards, flag } from './board-queue-seed';
import { type Core, expect, openWindow, stripOnTop, test } from './fixtures';
import { goPage } from './settings-nav';
import { openSettings } from './settings-modal';
import { openQuiet, seed } from './tree-seed';
import { git, repo } from './worktree-seed';

const handle = (app: Page, edge: string) => app.locator(`.rzf:visible > .ovl-rz[data-edge="${edge}"]`);
const rect = async (dlg: Locator) => {
  const b = (await dlg.boundingBox())!;
  return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) };
};
async function drag(app: Page, edge: string, dx: number, dy: number) {
  const b = (await handle(app, edge).boundingBox({ timeout: 3000 }))!;
  const [x, y] = [b.x + b.width / 2, b.y + b.height / 2];
  await app.mouse.move(x, y);
  await app.mouse.down();
  await app.mouse.move(x + dx, y + dy, { steps: 4 });
  await app.mouse.up();
}
const inView = (el: Locator) =>
  el.evaluate((e) => {
    const r = e.getBoundingClientRect();
    return e.contains(document.elementFromPoint(r.left + 4, r.top + 4)) && e.contains(document.elementFromPoint(r.left + 4, r.bottom - 4));
  });
const kept = (app: Page, name: string) => app.evaluate((n) => JSON.parse(localStorage.getItem(`nunchiro.window.size.${n}`) ?? 'null'), name);

/** A window with more text than 560 px hold. `text`: what scrolls. `width`: its own width, in the middle of the app window. */
async function long(app: Page, name: string, dlg: Locator, open: () => Promise<void>, o: { width: number; min: { w: number; h: number }; text: Locator; last: Locator; answers: Locator[] }) {
  const readable = async (when: string) => {
    for (const a of o.answers) expect(await inView(a), `an answer is out of view, ${when}`).toBe(true);
    await o.text.evaluate((d) => (d.scrollTop = d.scrollHeight));
    expect(await o.last.evaluate((e) => e.contains(document.elementFromPoint(e.getBoundingClientRect().left + 4, e.getBoundingClientRect().bottom - 4))), `the end of the text, ${when}`).toBe(true);
    for (const a of o.answers) expect(await inView(a), `an answer is out of view at the end, ${when}`).toBe(true);
    await o.text.evaluate((d) => (d.scrollTop = 0));
  };
  await app.setViewportSize({ width: 900, height: 560 });
  await open();
  if (o.answers[0]) await expect(o.answers[0]).toBeFocused();
  const first = await rect(dlg);
  expect(first).toMatchObject({ x: (900 - o.width) / 2, w: o.width });
  expect(await o.text.evaluate((d) => d.scrollTop), 'it opens at its top').toBe(0);
  await readable('as opened');
  await drag(app, 'e', 40, 0);
  await expect.poll(() => rect(dlg)).toMatchObject({ x: first.x - 40, w: first.w + 80 });
  await drag(app, 'se', -500, -500);
  await expect.poll(() => rect(dlg)).toMatchObject(o.min);
  if (o.answers[0]) await expect(o.answers[0]).toBeFocused();
  await readable('smallest');
  await app.keyboard.press('Escape');
  await expect(dlg).toBeHidden();
  await open();
  await expect.poll(() => rect(dlg)).toMatchObject(o.min);
  await handle(app, 'e').dblclick();
  await expect.poll(() => rect(dlg)).toEqual(first);
  expect(await kept(app, name)).toBeNull();
}
/** The same frame around a short text: a handle, the kept size, and the window still asks. */
async function short(app: Page, name: string, dlg: Locator) {
  await expect(handle(app, 'e')).toBeVisible();
  const first = await rect(dlg);
  await drag(app, 's', 0, -300);
  expect((await rect(dlg)).h, 'a drag up made it higher').toBeLessThanOrEqual(first.h);
  await drag(app, 'e', 200, 0);
  await expect.poll(async () => (await rect(dlg)).w).toBeGreaterThan(first.w + 200);
  await expect(dlg.locator('.rmacts button').first()).toBeFocused();
  expect((await kept(app, name))?.w).toBe((await rect(dlg)).w);
  await app.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
}
const button = (dlg: Locator, name: string) => dlg.getByRole('button', { name, exact: true });
const worktree = (core: Core, project: string, branch: string) => (core.cli('worktree', 'create', '--project', project, '--branch', branch, '--no-focus').worktrees as { path: string; branch: string }[]).find((w) => w.branch === branch)!.path;
async function remove(app: Page, row: string, sheet: Locator) {
  await expect(async () => {
    // It opens when git has answered. A second click would wait behind it for ever.
    if (!(await sheet.isVisible())) {
      await app.locator('.row.wt2').filter({ hasText: row }).first().click({ button: 'right', timeout: 1000 });
      await app.getByRole('menu', { name: 'Actions' }).locator('[data-command="worktree.remove"]').click({ timeout: 1000 });
    }
    await expect(sheet).toBeVisible();
  }).toPass();
}

async function removeProject(app: Page, project: string) {
  await app.locator(`.grp[data-project="${project}"] .head .n`).click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).locator('[data-command="project.remove"]').click();
}

test('window_resize_unsaved_work', async ({ app, core }) => {
  const p = repo(core);
  const dir = worktree(core, p, 'dirty');
  for (let i = 0; i < 40; i++) git(dir, 'commit', '-q', '--allow-empty', '-m', `unpushed work ${i}`);
  for (let i = 0; i < 40; i++) fs.writeFileSync(path.join(dir, `file-${i}.txt`), 'x');
  core.shell(p, 'main-shell');
  openQuiet(core);
  await openWindow(app, {}, core);
  const dlg = app.getByRole('alertdialog', { name: 'dirty has unsaved work' });
  await long(app, 'remove-worktree', dlg, () => remove(app, 'dirty', dlg), { width: 400, min: { w: 380, h: 340 }, text: dlg, last: dlg.locator('li').last(), answers: [button(dlg, 'Cancel'), button(dlg, 'Discard and remove')] });
});

test('window_resize_remove_questions', async ({ app, core }) => {
  const p = repo(core);
  core.shell(worktree(core, p, 'busy'), 'busy-shell');
  core.shell(p, 'main-shell');
  core.shell(core.project('alpha'), 'alpha-shell');
  openQuiet(core);
  await openWindow(app, {}, core);
  const live = app.getByRole('alertdialog', { name: 'busy has running sessions' });
  await remove(app, 'busy', live);
  await short(app, 'stop-worktree', live);
  for (const [project, name] of [['repo', 'remove-blocked'], ['alpha', 'remove-project']]) {
    await app.locator(`.grp[data-project="${project}"] .head .n`).click({ button: 'right' });
    await app.getByRole('menu', { name: 'Actions' }).locator('[data-command="project.remove"]').click();
    const dlg = app.getByRole('alertdialog');
    await expect(dlg).toBeVisible();
    await short(app, name, dlg);
  }
});

test('window_resize_removal_facts: a low window keeps every line of what a removal does', async ({ app, core }) => {
  const alpha = core.project('alpha');
  for (let i = 0; i < 9; i++) core.shell(alpha, `shell ${i}`);
  openQuiet(core);
  await openWindow(app, {}, core);
  await removeProject(app, 'alpha');
  const dlg = app.getByRole('alertdialog');
  await expect(dlg.locator('.rmit')).toHaveCount(9);
  await drag(app, 's', 0, -500);
  await expect.poll(async () => (await rect(dlg)).h).toBe(340);
  const line = dlg.getByText('This cannot be undone.');
  await dlg.evaluate((d) => (d.scrollTop = d.scrollHeight));
  expect(await inView(line)).toBe(true);
  expect(await dlg.locator('.rmfacts').evaluate((l) => l.scrollHeight <= l.clientHeight), 'the list is cut').toBe(true);
});

test('window_resize_tab_to_a_covered_button: a button that Tab reaches is above the answers', async ({ app, core }) => {
  const p = repo(core);
  for (let i = 0; i < 12; i++) worktree(core, p, `branch-${i}`);
  core.shell(p, 'main-shell');
  openQuiet(core);
  await openWindow(app, {}, core);
  await removeProject(app, 'repo');
  const dlg = app.getByRole('alertdialog');
  await expect(dlg.locator('.rmit .btn')).toHaveCount(12);
  await drag(app, 's', 0, -900);
  await expect.poll(async () => (await rect(dlg)).h).toBe(340);
  expect(await dlg.evaluate((d) => d.scrollTop), 'the focus on an answer moved the text').toBe(0);
  const covered: number[] = [];
  for (const back of [false, true])
    for (let i = 0; i < 12; i++) {
      const b = dlg.locator('.rmit .btn').nth(back ? 11 - i : i);
      for (let k = 0; k < 4 && !(await b.evaluate((e) => e === document.activeElement)); k++) await app.keyboard.press(back ? 'Shift+Tab' : 'Tab');
      await expect(b).toBeFocused();
      if (!(await inView(b))) covered.push(i);
    }
  expect(covered).toEqual([]);
});

test('question_takes_no_earlier_click: the second click of a double click on Stop discards nothing', async ({ app, core }) => {
  const p = repo(core);
  const dir = worktree(core, p, 'busy');
  fs.writeFileSync(path.join(dir, 'unsaved.txt'), 'x');
  core.shell(dir, 'busy-shell');
  core.shell(p, 'main-shell');
  openQuiet(core);
  await openWindow(app, {}, core);
  const [live, unsaved] = [app.getByRole('alertdialog', { name: 'busy has running sessions' }), app.getByRole('alertdialog', { name: 'busy has unsaved work' })];
  await remove(app, 'busy', live);
  const at = async (b: Locator) => {
    const r = (await b.boundingBox())!;
    return [r.x + r.width / 2, r.y + r.height / 2] as const;
  };
  await app.mouse.click(...(await at(live.locator('.rmacts button').last())));
  await expect(unsaved).toBeVisible();
  const discard = button(unsaved, 'Discard and remove');
  await app.mouse.move(...(await at(discard)));
  await app.mouse.down({ clickCount: 2 });
  await app.mouse.up({ clickCount: 2 });
  await app.waitForTimeout(500);
  await expect(discard).toBeEnabled();
  expect(fs.existsSync(path.join(dir, 'unsaved.txt'))).toBe(true);
  // A click of its own is an answer.
  await discard.click();
  await expect(unsaved).toHaveCount(0);
  await expect.poll(() => fs.existsSync(dir)).toBe(false);
});

test('quit_takes_no_earlier_click: the second click of a double click in the command palette stops nothing', async ({ app, core }) => {
  core.shell(core.project('demo'), 'plain');
  await openWindow(app, {}, core);
  await app.keyboard.press('Meta+KeyK');
  await app.getByRole('dialog').getByRole('combobox').fill('stop all');
  await app.getByRole('option', { name: /stop all/i }).first().click();
  const dlg = app.getByRole('dialog', { name: 'Quit and stop all agents' });
  await expect(dlg).toBeVisible();
  const quit = button(dlg, 'Quit and stop all agents');
  const r = (await quit.boundingBox())!;
  await app.mouse.move(r.x + r.width / 2, r.y + r.height / 2);
  await app.mouse.down({ clickCount: 2 });
  await app.mouse.up({ clickCount: 2 });
  await app.waitForTimeout(500);
  await expect(quit).toBeEnabled();
  await expect(dlg.getByRole('alert')).toHaveCount(0);
  // A click of its own is an answer; outside the app the window says that it cannot quit.
  await quit.click();
  await expect(dlg.getByRole('alert')).toContainText('nunchiro serve stop');
});

test('window_resize_quit_details: the Details of a quit that failed are above the answers', async ({ app, core }) => {
  const p = core.project('demo');
  for (let i = 0; i < 24; i++) core.shell(p, `shell ${i}`, '/bin/cat');
  await openWindow(app, {}, core);
  await app.setViewportSize({ width: 900, height: 560 });
  await app.evaluate(() => window.dispatchEvent(new Event('nunchiro:quit-request')));
  const dlg = app.getByRole('dialog', { name: 'Quit and stop all agents' });
  await expect(dlg).toBeVisible();
  await app.evaluate(() => ((window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = { invoke: async () => Promise.reject(new Error('the core did not answer')) }));
  await button(dlg, 'Quit and stop all agents').click();
  const details = dlg.locator('summary');
  await expect(details).toBeVisible();
  // In the window, but behind the answers: the browser alone sees no reason to scroll.
  await dlg.locator('> .modal').evaluate((d) => (d.scrollTop = d.scrollHeight - d.clientHeight - 40));
  expect(await inView(details)).toBe(false);
  await details.focus();
  await expect.poll(() => inView(details)).toBe(true);
});

test('window_resize_two_questions: the question about sessions and the one about unsaved work keep their own sizes', async ({ app, core }) => {
  const p = repo(core);
  const dir = worktree(core, p, 'busy');
  fs.writeFileSync(path.join(dir, 'unsaved.txt'), 'x');
  core.shell(dir, 'busy-shell');
  core.shell(p, 'main-shell');
  openQuiet(core);
  await openWindow(app, {}, core);
  const [live, unsaved] = [app.getByRole('alertdialog', { name: 'busy has running sessions' }), app.getByRole('alertdialog', { name: 'busy has unsaved work' })];
  await remove(app, 'busy', live);
  await drag(app, 'e', 100, 0);
  await expect.poll(async () => (await rect(live)).w).toBe(600);
  await live.locator('.rmacts button').last().click();
  await expect(unsaved).toBeVisible();
  expect((await rect(unsaved)).w).toBe(400);
});

test('window_resize_locate_a_project', async ({ app, core }) => {
  const old = core.project('old-blog');
  seed(core, { op: 'add', project: old, added: true });
  const now = core.project('blog-now');
  fs.rmSync(old, { recursive: true });
  // The macOS folder panel's stand-in.
  await app.addInitScript((picked) => {
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = { invoke: async (cmd: string) => (cmd === 'plugin:dialog|open' ? picked : null) };
  }, now);
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'projects');
  await app.locator('.settings .pj-row').filter({ hasText: 'old-blog' }).getByRole('button', { name: 'Locate…' }).click();
  const dlg = app.getByRole('alertdialog', { name: 'Use this folder for ‘old-blog’?' });
  await expect(dlg).toBeVisible();
  await short(app, 'locate-project', dlg);
});

test('window_resize_quit', async ({ app, core }) => {
  test.setTimeout(90_000);
  const p = core.project('demo');
  for (let i = 0; i < 36; i++) core.shell(p, `shell ${i}`, '/bin/cat');
  await openWindow(app, {}, core);
  const dlg = app.getByRole('dialog', { name: 'Quit and stop all agents' });
  const open = async () => {
    await app.evaluate(() => window.dispatchEvent(new Event('nunchiro:quit-request')));
    await expect(dlg).toBeVisible();
  };
  await long(app, 'quit', dlg, open, { width: 460, min: { w: 340, h: 200 }, text: dlg.locator('> .modal'), last: dlg.locator('li').last(), answers: [button(dlg, 'Cancel'), button(dlg, 'Quit and stop all agents')] });
});

test('window_resize_question_text', async ({ app, core }) => {
  stripOnTop(core, { below: true });
  board(core);
  await openWindow(app, {}, core);
  const text = Array.from({ length: 60 }, (_, i) => `Line ${i} of the question`).join('\n');
  cards(core, [flag('a', text), flag('b', text)]);
  const show = async (id: string) => {
    const c = card(app, `integration:roadmap:${id}@1`);
    await expect(async () => {
      if (!(await c.isVisible())) await app.locator('.qstrip .qmore').click({ timeout: 1000 });
      await c.focus({ timeout: 1000 });
      await c.getByRole('button', { name: 'Full text' }).click({ timeout: 1000 });
      await expect(c.locator('.qfull')).toBeVisible({ timeout: 1000 });
    }).toPass();
  };
  const a = card(app, 'integration:roadmap:a@1').locator('.qfull');
  await long(app, 'question', a, () => show('a'), { width: 640, min: { w: 320, h: 160 }, text: a, last: a.locator('p'), answers: [] });
  // One size for every question.
  await drag(app, 'w', 60, 0);
  await expect.poll(async () => (await rect(a)).w).toBe(520);
  await app.keyboard.press('Escape');
  await expect(a).toBeHidden();
  await show('b');
  await expect.poll(async () => (await rect(card(app, 'integration:roadmap:b@1').locator('.qfull'))).w).toBe(520);
});
