// The windows that ask for a permission (a widget or plugin, a repo's setup script, an extension that runs commands) take
// the shared resize. Only their size changes: the answers stay in view, a drag is never an answer, and text that does not
// fit shows a scroll bar.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test } from './fixtures';
import { openSettings } from './settings-modal';
import { extTab, goPage } from './settings-nav';
import { BASE, buildSheetHarness, widget } from './sheet-harness-build';
import { openQuiet } from './tree-seed';
import { repo } from './visual/compare';

test.beforeAll(buildSheetHarness);

const handle = (app: Page, edge: string) => app.locator(`.rzf > .ovl-rz[data-edge="${edge}"]`);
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
/** On screen and under nothing, scrolled into view by nobody. */
const inView = (el: Locator) =>
  el.evaluate((e) => {
    const r = e.getBoundingClientRect();
    const at = (x: number, y: number) => e.contains(document.elementFromPoint(x, y));
    return at(r.left + 4, r.top + 4) && at(r.right - 4, r.bottom - 4);
  });

/** `answers`: Cancel, then the button that allows. `last`: the last thing to read. `line`: what stands above the answers. The text must be too long for 560 px. */
async function asks(app: Page, name: string, dlg: Locator, open: () => Promise<void>, min: { w: number; h: number }, answers: Locator[], last: Locator, line?: Locator, scroller = dlg) {
  const fixed = line ? [line, ...answers] : answers;
  // A size kept by an earlier version is not used.
  const earlier = (n: string) => localStorage.setItem(`nunchiro.window.size.${n}`, '{"w":400,"h":350}');
  await app.addInitScript(earlier, name);
  if (app.url().startsWith('http')) await app.evaluate(earlier, name);
  const readable = async (when: string) => {
    await scroller.evaluate((d) => (d.scrollTop = 0));
    for (const a of fixed) expect(await inView(a), `an answer or the line above it is out of view, ${when}`).toBe(true);
    expect(await scroller.evaluate((d) => d.scrollHeight > d.clientHeight && d.scrollWidth <= d.clientWidth), `only down, ${when}`).toBe(true);
    expect(await scroller.evaluate((d) => getComputedStyle(d, '::-webkit-scrollbar').width), `the sign that there is more, ${when}`).toBe('8px');
    await scroller.evaluate((d) => (d.scrollTop = d.scrollHeight));
    for (const a of fixed) expect(await inView(a), `an answer or the line above it is out of view at the end, ${when}`).toBe(true);
    const [text, button] = [(await last.boundingBox())!, (await fixed[0].boundingBox())!];
    expect(text.y + text.height, `the end of the text, ${when}`).toBeLessThanOrEqual(button.y);
    await scroller.evaluate((d) => (d.scrollTop = 0));
  };
  await app.setViewportSize({ width: 900, height: 560 });
  await open();
  await expect(answers[1]).toBeEnabled();
  await expect(answers[0]).toBeFocused();
  expect(await dlg.evaluate((d) => d.scrollTop), 'it opens at its top').toBe(0);
  await readable('as opened');
  // Tab goes between the answers and moves no text.
  await app.keyboard.press('Tab');
  await app.keyboard.press('Shift+Tab');
  await expect(answers[0]).toBeFocused();
  expect(await dlg.evaluate((d) => d.scrollTop), 'Tab moved the text').toBe(0);

  // A drag, and a press alone, on a handle: no answer, no close, and the focus stays on Cancel.
  const first = await rect(dlg);
  await drag(app, 'e', 40, 0);
  await expect.poll(() => rect(dlg)).toMatchObject({ x: first.x - 40, y: first.y, w: first.w + 80 });
  await drag(app, 'w', 0, 0);
  await expect(answers[0]).toBeFocused();

  // The smallest size.
  await drag(app, 'se', -500, -540);
  await expect.poll(() => rect(dlg)).toMatchObject(min);
  await expect(answers[0]).toBeFocused();
  expect(await dlg.evaluate((d) => d.scrollTop), 'a drag moved the text').toBe(0);
  const [no, yes] = [await rect(answers[0]), await rect(answers[1])];
  expect(yes.y, 'the answers stay side by side').toBe(no.y);
  await readable('smallest');
  await app.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
  await open();
  await expect(answers[1]).toBeEnabled();
  // The next question opens at its own size: a small one would hide what it asks about.
  await expect.poll(() => rect(dlg)).toEqual(first);
  await drag(app, 'e', 40, 0);
  await expect.poll(async () => (await rect(dlg)).w).toBe(first.w + 80);
  await handle(app, 'e').dblclick();
  await expect.poll(() => rect(dlg)).toEqual(first);
  await expect(answers[0]).toBeFocused();
}
const button = (dlg: Locator, name: string) => dlg.getByRole('button', { name, exact: true });

test('window_resize_permission_sheet', async ({ app, core }) => {
  const reads = Array.from({ length: 24 }, (_, i) => `"/opt/example/${'a-long-folder-name-'.repeat(5)}${i}"`);
  widget(core, 'open-prs', (m) => `${m}read = [${reads.join(', ')}]\n`);
  await app.addInitScript((boot) => (window.__NUNCHIRO__ = boot), core.boot());
  const dlg = app.getByRole('dialog', { name: 'Allow “open-prs”?' });
  await asks(app, 'permission', dlg, async () => void (await app.goto(`${BASE}tests/sheet-harness.html?name=open-prs`)), { w: 440, h: 380 }, [button(dlg, 'Cancel'), button(dlg, 'Allow read only')], dlg.locator('.ps-perm'));
});

function setupScript(project: string, lines: string[]) {
  fs.writeFileSync(path.join(project, 'orca.yaml'), `scripts:\n  setup: |\n${lines.map((l) => `    ${l}\n`).join('')}`);
  const git = (...a: string[]) => execFileSync('git', ['-C', project, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', ...a]);
  git('add', 'orca.yaml');
  git('commit', '-qm', 'setup script');
}
const LONG = Array.from({ length: 40 }, (_, i) => `echo step ${i} ${'x'.repeat(i === 3 ? 160 : 4)}`);

/** A window with a repo that has a setup script; `ask` makes a worktree there, and the core asks. */
async function setupRepo(app: Page, core: Core, lines = LONG) {
  const project = repo(core, 'nunchiro');
  setupScript(project, lines);
  core.shell(project, 'main');
  openQuiet(core);
  await openWindow(app, {}, core);
  let n = 0;
  const ask = async () => {
    await app.locator('.grp[data-project="nunchiro"] .row.head').hover();
    await app.getByRole('button', { name: 'New worktree in nunchiro', exact: true }).click();
    const name = app.getByRole('dialog', { name: 'New worktree', exact: true }).getByRole('textbox').first();
    await name.fill(`with setup ${n++}`);
    await name.press('Enter');
  };
  return { project, ask };
}
const setupSheet = (app: Page) => app.getByRole('dialog').filter({ hasText: "Setup script from the repo's orca.yaml" });

test('window_resize_setup_script', async ({ app, core }) => {
  const { ask } = await setupRepo(app, core);
  const dlg = setupSheet(app);
  await asks(app, 'setup-script', dlg, ask, { w: 380, h: 340 }, [button(dlg, 'Cancel'), button(dlg, 'Approve and run')], dlg.locator('pre'), dlg.locator('[data-field="note"]'));
});

test('window_resize_turn_on_an_extension', async ({ app, core }) => {
  const file = path.join(core.home, 'extensions/guard/hooks/hooks.json');
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const hooks = Array.from({ length: 30 }, (_, i) => ({ type: 'command', command: `./guard.sh --strict --rule ${i} ${i === 3 ? 'x'.repeat(120) : ''}` }));
  fs.writeFileSync(file, JSON.stringify({ hooks: { PreToolUse: [{ matcher: 'Bash', hooks }] } }));
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'Extensions');
  await extTab(app, 'Hooks');
  const dlg = app.getByRole('alertdialog', { name: 'Turn on the hook “guard”?' });
  await asks(app, 'turn-on', dlg, async () => void (await app.locator('[data-row="ext:custom:guard"]').getByRole('switch').click()), { w: 380, h: 340 }, [button(dlg, 'Cancel'), button(dlg, 'Turn on')], dlg.locator('.tn-list li').last(), dlg.locator('.tn-note'), dlg.locator('.tn-list'));
});

test('window_resize_next_question: one that follows at once has its own size', async ({ app, core }) => {
  const dlg = app.locator('.ps');
  const taken = async (first: { w: number }) => {
    await drag(app, 'e', 40, 0);
    await expect.poll(async () => (await rect(dlg)).w).toBe(first.w + 80);
  };
  // A plugin, then a widget, in the place of the sheet that stands there.
  fs.cpSync(path.join(REPO, 'docs/api/examples/plugins/quiet-hours'), path.join(core.home, 'plugins/quiet-hours'), { recursive: true });
  widget(core, 'open-prs');
  await app.addInitScript((boot) => (window.__NUNCHIRO__ = boot), core.boot());
  await app.goto(`${BASE}tests/sheet-harness.html?name=plugin:quiet-hours`);
  await expect(button(dlg, 'Cancel')).toBeFocused();
  const one = await rect(dlg);
  await taken(one);
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('next-sheet', { detail: { name: 'open-prs' } })));
  await expect(dlg).toHaveAccessibleName('Allow “open-prs”?');
  expect((await rect(dlg)).w).toBe(one.w);
  await expect(button(dlg, 'Cancel')).toBeFocused();
  // A source of the Board with the name of the widget.
  await taken(one);
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('next-sheet', { detail: { name: 'open-prs', subject: 'source' } })));
  // Between the two windows there is none for a moment.
  await expect.poll(async () => Math.round((await dlg.boundingBox())?.width ?? 0)).toBe(one.w);
});

test('window_resize_next_setup_script: one that follows at once has its own size', async ({ app, core }) => {
  const { ask } = await setupRepo(app, core);
  const dlg = setupSheet(app);
  await ask();
  await expect(button(dlg, 'Approve and run')).toBeEnabled();
  const first = await rect(dlg);
  await drag(app, 'e', 40, 0);
  await expect.poll(async () => (await rect(dlg)).w).toBe(first.w + 80);
  // The next worktree is made while the question stands.
  await app.locator('button[aria-label="New worktree in nunchiro"]').dispatchEvent('click');
  const name = app.getByRole('dialog', { name: 'New worktree', exact: true }).getByRole('textbox').first();
  await name.fill('the next one');
  await name.press('Enter');
  // Between the two windows there is none for a moment.
  await expect.poll(async () => Math.round((await dlg.boundingBox())?.width ?? 0)).toBe(first.w);
  await expect(button(dlg, 'Cancel')).toBeFocused();
});

/** The space between the end of the `n`th command and the answers. A setup script is one text: its first line counts. */
const below = (dlg: Locator, command: string, n = 0) =>
  dlg.evaluate(
    (d, [command, n]) => {
      const text = document.createTreeWalker(d.querySelectorAll(command)[n], NodeFilter.SHOW_TEXT).nextNode() as Text;
      const line = document.createRange();
      line.setStart(text, 0);
      line.setEnd(text, `${text.data}\n`.indexOf('\n'));
      return d.querySelector('.ps-foot, .ps-acts, .tn-note')!.getBoundingClientRect().top - line.getBoundingClientRect().bottom;
    },
    [command, n] as const,
  );

test('window_resize_smallest_size_shows_the_first_command', async ({ app, core }) => {
  const smallest = async (dlg: Locator) => {
    await expect(dlg.getByRole('button').last()).toBeEnabled();
    await drag(app, 'se', -700, -860);
    expect(await dlg.evaluate((d) => d.scrollTop)).toBe(0);
  };
  await app.setViewportSize({ width: 1440, height: 900 });
  // A plugin and a setup script that changed since they were allowed: one more line stands above the command.
  const plugin = path.join(core.home, 'plugins/quiet-hours');
  fs.cpSync(path.join(REPO, 'docs/api/examples/plugins/quiet-hours'), plugin, { recursive: true });
  core.run(['plugin', 'allow', 'quiet-hours']);
  fs.appendFileSync(path.join(plugin, 'status.sh'), '# a comment\n');
  const hooks = ['check-command', 'format-changed-files'].map((n) => ({ type: 'command', command: `./hooks/${n}.sh --quiet --log .cache/garden-guard/${n}.log` }));
  const file = path.join(core.home, 'extensions/guard/hooks/hooks.json');
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, JSON.stringify({ hooks: { PostToolUse: [{ matcher: 'Edit', hooks: [...hooks, ...hooks] }] } }));
  const { project, ask } = await setupRepo(app, core, ['true']);
  await ask();
  const setup = setupSheet(app);
  await button(setup, 'Approve and run').click();
  await expect(setup).toHaveCount(0);
  setupScript(project, ['node scripts/make-test-data.mjs --plants 200 --out .cache/garden.json', 'true']);
  await ask();
  await expect(setup.locator('.ps-changed')).toBeVisible();
  await smallest(setup);
  expect(await below(setup, 'pre'), 'the first line of the script').toBeGreaterThanOrEqual(6);
  await app.keyboard.press('Escape');

  await openSettings(app);
  await goPage(app, 'plugins');
  await app.getByRole('button', { name: 'Review Quiet hours' }).click();
  const permission = app.getByRole('dialog', { name: 'Allow “quiet-hours”?' });
  await expect(permission.locator('.ps-changed')).toBeVisible();
  await smallest(permission);
  expect(await below(permission, 'pre'), 'the first command').toBeGreaterThanOrEqual(6);
  await app.keyboard.press('Escape');

  await goPage(app, 'Extensions');
  await extTab(app, 'Hooks');
  await app.locator('[data-row="ext:custom:guard"]').getByRole('switch').click();
  const turnOn = app.getByRole('alertdialog', { name: 'Turn on the hook “guard”?' });
  await smallest(turnOn);
  expect(await below(turnOn, '.tn-list li', 1), 'the second command').toBeGreaterThanOrEqual(6);
});

test('a_question_that_arrives_leaves_a_running_drag_alone', async ({ app, core }) => {
  let hold = false;
  const late: (() => void)[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => void (hold ? late.push(() => ws.send(m)) : ws.send(m)));
  });
  const { ask } = await setupRepo(app, core);
  await openSettings(app);
  await app.keyboard.press('Escape');
  hold = true;
  await ask();
  await app.keyboard.press('Meta+Comma');
  const panel = app.locator('.ovl-panel');
  const edge = (await app.locator('.ovl .ovl-rz[data-edge="e"]').first().boundingBox())!;
  await expect.poll(() => late.length).toBeGreaterThan(0);
  const full = (await rect(panel)).w;
  await app.mouse.move(edge.x + 3, 300);
  await app.mouse.down();
  await app.mouse.move(edge.x - 57, 300, { steps: 3 });
  await expect.poll(async () => (await rect(panel)).w).toBe(full - 120);
  const dlg = setupSheet(app);
  await expect
    .poll(async () => {
      late.splice(0).forEach((send) => send());
      return dlg.count();
    })
    .toBe(1);
  hold = false;
  late.splice(0).forEach((send) => send());
  const allow = button(dlg, 'Approve and run');
  await expect(allow).toBeEnabled();
  const at = (await allow.boundingBox())!;
  await app.mouse.move(at.x + at.width / 2, at.y + at.height / 2, { steps: 3 });
  await expect.poll(async () => (await rect(panel)).w).toBeLessThan(full - 400); // it still follows the pointer
  await app.mouse.up();
  // The release over the button was the end of the drag, not an answer.
  await expect(allow).toBeEnabled();
  await expect(button(dlg, 'Cancel')).toBeFocused();
});
