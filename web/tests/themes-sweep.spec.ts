// Ticket 477 (scorecard D7/D8): every Settings page and the main surfaces, shot in dark and light at 1440x900, for the
// contact sheet scripts/sweep-sheet.sh writes. Evidence only, never part of the gate: SWEEP=1. Ticket 499 adds hover,
// keyboard focus and open menus, the dialogs, the side panes, Search, onboarding, two catalogue themes and WebKit.
// Shots go to .scratch/sweep/<scheme>/<name>.png (WebKit: .scratch/sweep-webkit); SWEEP_OUT=<folder under .scratch>
// keeps a second set (before/after).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { REPO, expect, openWindow, test, type Core } from './fixtures';
import { installHost } from './fixtures/artifacts/cards/host';
import { cardOf, openBoard, seed as boardSeed } from './fixtures/board/coord';
import { fakes, gitRepo as decisionRepo, PERMISSION, show } from './decision-rows-seed';
import { append, openChat, rec, test as chatTest } from './fixtures/chat/harness';
import { openFile, setup as filesSetup, view as fileView } from './fixtures/files/harness';
import { hits, search as findText, setup as searchSetup, status as searchStatus } from './fixtures/search/harness';
import { icon, sidebar } from './d5b';
import { card as themeCard, openTheme, search as themeSearch } from './theme-harness';
import { artifactServer } from './sandbox-server';
import { openQuiet, seed as treeSeed } from './tree-seed';
import { patchSnapshots } from './visual/compare';
import { lowContrast } from './contrast-scan';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { card, localProject, mockMachines, openPage, row } from './machines-mock';
import { openAdd, openRow } from './accounts-rows';
import { leaderScene, mates, openSeat, openTeam, repo as leadRepo, tokenClaude } from './leader-990';
import { shim as ghShim, URL as PR_URL } from './pr-shim';
import { closeSettings, openSettings } from './settings-modal';
import { harness, page as pluginsPage } from './plugins-browse-seed';
import { openWidget } from './schedules-seed';
import { bom, memoryTab } from './bot-memory-seed';
import { digestLine } from './digest-seed';
import { fake as notesFake } from './project-notes-seed';
import { seedCard as tidyCard } from './night-tidy-seed';
import { addWidget as addContext, fake as contextFake } from './context-widget-seed';
import { as as roomAs, room } from './room-seed';
import { EMPTY as EMPTY_NOTES } from './project-notes-seed';
import { noIssues } from './pr-shim';
import { transcripts } from './history-seed';
import { fakeApp } from './browser-seed';
import { repo as wtRepo } from './worktree-seed';
import { record as usageRecord } from './usage-seed';
import { ended as doneEnded } from './tree-done-seed';
import { PNG as ONE_PNG } from './artifacts-seed';
import { setup as quickSetup } from './quick-open-seed';
import { apply as knockApply, row as knockRow, setup as knockSetup } from './knock-seed';
import { HANGUL, stripOnTop } from './fixtures';
import { repo as setupRepo } from './setup-scripts-seed';
import { board as decisionBoard, card as stripCard, cards as boardCards, flag as boardFlag } from './board-queue-seed';
import { setup as pushScene } from './git-push-seed';
import { added as addedBeta, palette as runCommand } from './tree-seed';
import { groupOf } from '../src/features/registry';
import { goPage } from './settings-nav';

const outDir = (browser: string) => path.join(REPO, '.scratch', `${process.env.SWEEP_OUT ?? 'sweep'}${browser === 'webkit' ? '-webkit' : ''}`);
const SCHEMES = ['dark', 'light'] as const;
test.use({ viewport: { width: 1440, height: 900 } });
test.beforeAll(({ browserName }) => {
  for (const s of [...SCHEMES, 'catalogue']) fs.rmSync(path.join(outDir(browserName), `contrast-${s}.txt`), { force: true });
});

/** One shot (page or element) and its scan, filed under `scheme` (dark, light, or catalogue for an imported theme). */
async function shoot(app: Page, scheme: string, name: string, target?: Locator) {
  const out = outDir(test.info().project.name);
  const file = path.join(out, scheme, `${name}.png`);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  // The kept sweep is public (docs/design/sweep): the machine's own paths (the test homes live under the checkout) read "~".
  await app.evaluate((roots) => {
    const mask = (s: string) => roots.reduce((t, r) => t.split(r).join('~'), s);
    const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) if (roots.some((r) => n!.nodeValue?.includes(r))) n.nodeValue = mask(n.nodeValue!);
    for (const i of document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input, textarea')) if (roots.some((r) => i.value.includes(r))) i.value = mask(i.value);
  }, [fs.realpathSync(path.join(REPO, '.scratch')), fs.realpathSync(REPO), REPO, fs.realpathSync(os.homedir()), os.homedir()].sort((a, b) => b.length - a.length));
  if (target) await target.first().screenshot({ path: file, animations: 'disabled' });
  else await app.screenshot({ path: file, animations: 'disabled' });
  const low = await app.evaluate(lowContrast);
  fs.appendFileSync(path.join(out, `contrast-${scheme}.txt`), low.map((l) => `${name}\t${l}\n`).join(''));
  return low;
}

/** Layout defects inside `root`, as text (runs in the page, so it stays self-contained): a box that cuts its own content
 *  without an ellipsis, a control that runs past the root's side, and two controls whose boxes cross. A control inside a
 *  scrolling box is judged only where that box shows it. Phase 4: the dark/light sweep of the Phase 3 surfaces holds all
 *  three at zero. */
function layoutProblems(rootSelector: string) {
  const root = document.querySelector<HTMLElement>(rootSelector);
  if (!root) return [`no ${rootSelector}`];
  const out: string[] = [];
  const box = root.getBoundingClientRect();
  const name = (e: Element) => `${e.tagName.toLowerCase()}${e.className && typeof e.className === 'string' ? '.' + e.className.trim().split(/\s+/).join('.') : ''}${(e.getAttribute('aria-label') ?? e.textContent ?? '').trim().slice(0, 24) ? ` \"${(e.getAttribute('aria-label') ?? e.textContent ?? '').trim().slice(0, 24)}\"` : ''}`;
  // The part of `e` a reader can see: its box cut by every scrolling or clipping ancestor up to the root.
  const seen = (e: Element) => {
    let r = e.getBoundingClientRect();
    let [l, t, rt, b] = [r.left, r.top, r.right, r.bottom];
    for (let a = e.parentElement; a && a !== root.parentElement; a = a.parentElement) {
      const s = getComputedStyle(a);
      if (/auto|scroll|hidden|clip/.test(s.overflowX + s.overflowY)) {
        const p = a.getBoundingClientRect();
        [l, t, rt, b] = [Math.max(l, p.left), Math.max(t, p.top), Math.min(rt, p.right), Math.min(b, p.bottom)];
      }
    }
    return rt - l > 0 && b - t > 0 ? { l, t, r: rt, b } : null;
  };
  const shown = (e: Element) => {
    const s = getComputedStyle(e);
    return s.visibility !== 'hidden' && s.display !== 'none' && !e.closest('[aria-hidden="true"], [hidden]');
  };
  for (const e of root.querySelectorAll<HTMLElement>('*')) {
    if (!shown(e)) continue;
    const s = getComputedStyle(e);
    if (/hidden|clip/.test(s.overflowX) && e.scrollWidth > e.clientWidth + 1 && s.textOverflow !== 'ellipsis' && e.clientWidth > 4 && !e.closest('svg, .sr')) out.push(`cut: ${name(e)} (${e.scrollWidth}px of ${e.clientWidth}px)`);
  }
  const controls = [...root.querySelectorAll<HTMLElement>('button, a[href], input, select, textarea, [role="radio"], [role="switch"], [role="tab"]')]
    .filter((e) => shown(e) && !(e instanceof HTMLInputElement && (e.type === 'radio' || e.type === 'checkbox')) && !e.closest('nav > .sgrp'))
    .map((e) => ({ e, v: seen(e) }))
    .filter((x): x is { e: HTMLElement; v: { l: number; t: number; r: number; b: number } } => !!x.v && x.v.r - x.v.l >= 4 && x.v.b - x.v.t >= 4);
  for (const { e, v } of controls) if (v.r > box.right + 1 || v.l < box.left - 1) out.push(`outside: ${name(e)}`);
  for (let i = 0; i < controls.length; i++)
    for (let j = i + 1; j < controls.length; j++) {
      const [a, b] = [controls[i], controls[j]];
      if (a.e.contains(b.e) || b.e.contains(a.e)) continue;
      const w = Math.min(a.v.r, b.v.r) - Math.max(a.v.l, b.v.l);
      const h = Math.min(a.v.b, b.v.b) - Math.max(a.v.t, b.v.t);
      if (w > 2 && h > 2) out.push(`overlap: ${name(a.e)} and ${name(b.e)}`);
    }
  return out;
}

/** Shoots the page (or one element) once per scheme; the theme follows prefers-color-scheme live. `hover` puts the
 *  pointer back on its target after each switch; without it the pointer parks in a corner, away from every control. */
async function both(app: Page, name: string, target?: Locator, hover?: Locator, themed = true, strict?: string) {
  const found: string[] = [];
  for (const scheme of SCHEMES) {
    await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    // `themed` false: a screen drawn before the theme is applied (crash, pairing) follows prefers-color-scheme in CSS only.
    if (themed) await expect(app.locator('html')).toHaveAttribute('data-theme', scheme);
    if (hover) await hover.hover();
    else await app.mouse.move(1435, 895);
    await app.waitForTimeout(250);
    const low = await shoot(app, scheme, name, target);
    // `strict` (a selector): the shot also fails on any text under 4.5:1 and any layout defect inside that element.
    if (strict) found.push(...low.map((l) => `${scheme} contrast ${l}`), ...(await app.evaluate(layoutProblems, strict)).map((l) => `${scheme} ${l}`));
  }
  if (strict) expect(found, `${name}: contrast and layout`).toEqual([]);
}
/** A Phase 3 scene's shot: dark and light, with zero contrast failures and zero layout defects inside `root`. */
const clean = (app: Page, name: string, root = '.settings') => both(app, name, undefined, undefined, true, root);

const git = (dir: string, ...args: string[]) => execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', ...args]);

/** Shoots the open Settings page part by part: the body scrolls inside the dialog, so `fullPage` would not reach it,
 *  and the contrast scan reads only what is on screen. Parts after the first are `<name>-2`, `<name>-3`, ... */
async function settingsParts(app: Page, name: string) {
  const MAX = 14; // shortcut: a page longer than 14 screens is cut there (Keyboard, the longest, needs 12); raise it if one grows past that.
  for (let part = 1; part <= MAX; part++) {
    await both(app, part === 1 ? name : `${name}-${part}`);
    const moved = await app.evaluate(() => {
      const box = [...document.querySelectorAll<HTMLElement>('.settings *')].find((e) => e.scrollHeight > e.clientHeight + 4 && /auto|scroll/.test(getComputedStyle(e).overflowY));
      if (!box || box.scrollTop + box.clientHeight >= box.scrollHeight - 2) return false;
      box.scrollTop += box.clientHeight - 80; // 80px overlap, so no line falls between two shots
      return true;
    });
    if (!moved) break;
    await app.waitForTimeout(200);
  }
}
const slug = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');

/** Usage records over the last days and hours (as usage-tab.spec.ts), so the heat map, token mix and table have data. */
function usageRecords(home: string) {
  const at = (h: number) => new Date(Date.now() - h * 3_600_000).toISOString();
  const lines = [1, 3, 5, 26, 30, 50, 75, 100, 150, 200, 300, 400].map((h, i) => ({
    type: 'assistant',
    timestamp: at(h),
    message: { id: `m${i}`, model: i % 3 ? 'claude-sonnet-4-20250514' : 'claude-opus-4-5-20251101', usage: { input_tokens: 20_000 * (i + 1), output_tokens: 4_000 * (i + 1), cache_creation_input_tokens: 10_000, cache_read_input_tokens: 50_000 * (i + 1) } },
  }));
  for (const [dir, slice] of [['nunchiro', lines.slice(0, 7)], ['lumen', lines.slice(7)]] as const) {
    const file = path.join(home, 'claude-home/projects', `-p-${dir}`, `${dir}.jsonl`);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, slice.map((l) => JSON.stringify(l) + '\n').join(''));
  }
}

// Phase 3 (#400): Settings is five sections in a short rail, and each old page is a fold inside one. One landing shot per
// section (its home fold open), then every fold opened in turn and shot part by part, as the old 22 pages were. The shots
// are named `settings-<section>-<page>`; the old `settings-NN-<page>` names showed the 22-button list that is gone.
test('settings: five sections and every fold', { tag: '@shots' }, async ({ app, core }) => {
  test.setTimeout(600_000);
  const p = core.project('nunchiro');
  core.shell(p, 'core-serve');
  core.agent(p, 'ux-fix-2', 'never');
  usageRecords(core.home);
  await openWindow(app);
  await app.getByRole('button', { name: 'Settings', exact: true }).click();
  const nav = app.getByRole('navigation', { name: 'Settings pages' });
  await expect(nav).toBeVisible();
  // The rail lists every page directly under its group heading (no folds).
  const rail = nav.locator('button[data-page]');
  await expect(nav.locator('button[data-section]')).toHaveCount(0);
  const pages = await rail.evaluateAll((els) => els.map((e) => e.getAttribute('data-page')!));
  expect(pages.length, 'every page is one click in the rail').toBeGreaterThan(18);
  for (const page of pages) {
    await goPage(app, page);
    await app.waitForTimeout(300);
    await settingsParts(app, `settings-${groupOf(page)}-${page}`);
  }
});

// The Permissions page exists only inside the app (web/src/features/macos-perms.tsx registers it when
// __TAURI_INTERNALS__ is there): a fake shell answers `permission_status`, as macos-perms.spec.ts does.
test('settings: permissions (app only)', { tag: '@shots' }, async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.addInitScript(() => {
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
      invoke: (cmd: string) => Promise.resolve(cmd === 'permission_status' ? { full_disk: false, volumes: 'granted' } : null),
      transformCallback: () => 0,
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
    };
  });
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'permissions');
  await expect(app.locator('.settings .phd h1')).toHaveText('Permissions');
  await settingsParts(app, 'settings-system-permissions');
});

// Ticket 993: Schedules is a widget, no Settings page: its form, then its list with one schedule (as schedules-993.spec.ts).
test('schedules: the widget, its form and one schedule', { tag: '@shots' }, async ({ app, core }) => {
  core.shell(core.project('nunchiro'), 'core-serve');
  await openWindow(app);
  await app.locator('#icon-schedules').click();
  const widget = app.locator('.sbar[data-widget="schedules"] .schedv');
  await widget.getByRole('button', { name: 'Add schedule', exact: true }).click();
  await widget.getByRole('textbox', { name: 'Name' }).fill('nightly-run');
  await widget.getByLabel('Time').fill('03:30');
  await both(app, 'schedules-form');
  await widget.getByRole('button', { name: 'Add', exact: true }).click();
  await expect(widget.locator('.sched-item')).toHaveCount(1);
  await both(app, 'schedules-widget');
});

test('landing: a project and no session', { tag: '@shots' }, async ({ app, core }) => {
  treeSeed(core, { op: 'add', project: core.project('beta'), added: true });
  await openWindow(app);
  await expect(app.locator('.pane .empty .landing')).toBeVisible();
  await both(app, 'landing');
});

test('files: tree and a highlighted file', { tag: '@shots' }, async ({ app, core }) => {
  // Ticket 482: a markup file in the code viewer, so tag punctuation, names and attributes are scanned too (an .html file
  // opens rendered in the sandbox, not as code).
  const markup = '<?xml version="1.0"?>\n<!-- sample markup -->\n<page lang="en">\n  <title id="t">Hello &amp; welcome</title>\n  <item n="1"/>\n</page>\n';
  await filesSetup(app, core, { extra: (dir) => fs.writeFileSync(path.join(dir, 'page.xml'), markup) });
  await both(app, 'files-tree');
  await openFile(app, 'hello.ts');
  await both(app, 'files-text');
  await openFile(app, 'page.xml');
  await expect(app.locator('.fview[data-file="page.xml"] .fv-code .sh').first()).toBeVisible();
  await both(app, 'files-markup');
  await openFile(app, 'README.md');
  await both(app, 'files-markdown');
  await fileView(app, 'README.md').getByRole('button', { name: 'Source', exact: true }).click();
  await both(app, 'files-markdown-source');
  // Ticket 499: an HTML file. Files has no source view for it (only Markdown has one): the page runs in a sandboxed
  // frame, so the scan sees the viewer's chrome and the page itself is the user's own colours.
  await openFile(app, 'page.html');
  await expect(app.frameLocator('.fview[data-file="page.html"] iframe').locator('#h')).toBeVisible();
  await both(app, 'files-html');
});

test('board: cards in every column', { tag: '@shots' }, async ({ app, core }) => {
  const p = core.project('nunchiro');
  core.shell(p, 'core-serve');
  boardSeed(core, [
    { id: 'c1', title: 'Write the release notes', column: 'todo' },
    { id: 'c2', title: '리뷰 메모 읽기', column: 'working' },
    { id: 'c3', title: 'Pick the default theme', column: 'needs-decision' },
    { id: 'c4', title: 'Settings search polish', column: 'review' },
    { id: 'c5', title: 'Tree rows 30px', column: 'done' },
  ]);
  await openBoard(app, core);
  await both(app, 'board');
});

chatTest('main: tree, tabs, long chat, composer, artifacts, diff, palette', { tag: '@shots' }, async ({ page: app, chatCore: core }) => {
  test.setTimeout(180_000);
  const art = await artifactServer({});
  try {
    await installHost(app, art, []);
    const s = core.chat('nunchiro');
    git(s.cwd, 'init', '-q', '-b', 'main');
    fs.writeFileSync(path.join(s.cwd, 'tree.css'), '.row { height: 22px; }\n');
    fs.writeFileSync(path.join(s.cwd, 'settings.ts'), 'export const row = 22;\n');
    git(s.cwd, 'add', '.');
    git(s.cwd, 'commit', '-qm', 'base');
    fs.writeFileSync(path.join(s.cwd, 'tree.css'), '.row { height: 30px; border-radius: 5px; }\n');
    fs.writeFileSync(path.join(s.cwd, 'settings.ts'), 'export const row = 30;\nexport const compact = 22;\n');
    fs.mkdirSync(path.join(s.cwd, 'site'));
    const html = '<!doctype html><html><head><title>Sales chart</title></head><body><h1>Sales</h1><p>Q3 is up 12%.</p></body></html>';
    fs.writeFileSync(path.join(s.cwd, 'site/index.html'), html);
    const turns = Array.from({ length: 12 }, (_, i) => [
      rec.user(`Step ${i + 1}: check the tree rows and keep the decision line as in r6.`),
      rec.use(`r${i}`, 'Read', { file_path: path.join(s.cwd, 'tree.css') }),
      rec.result(`r${i}`, '.row { height: 22px; }'),
      rec.assistant(`Step ${i + 1} done. The row height comes from **settings.ts**; \`compact\` stays an option.\n\n- tree.css: 22px to 30px\n- settings.ts: a new default`),
    ]).flat();
    append(s.file,
      ...turns,
      rec.thinking('The density table fixes 22px; move the default.'),
      rec.assistant('```ts\nexport const DENSITY = {\n  comfortable: { row: 30, name: 13 },\n  compact: { row: 22, name: 12 },\n};\n```'),
      ...rec.edit('e1', path.join(s.cwd, 'settings.ts'), ['-export const row = 22;', '+export const row = 30;', '+export const compact = 22;']),
      rec.use('w1', 'Write', { file_path: path.join(s.cwd, 'site/index.html'), content: html }),
      rec.result('w1', `File created successfully at: ${path.join(s.cwd, 'site/index.html')}`, { toolUseResult: { type: 'create', filePath: path.join(s.cwd, 'site/index.html'), content: html, structuredPatch: [] } }),
      rec.use('b1', 'Bash', { command: 'cargo test --workspace' }),
      rec.result('b1', 'error: test failed, 2 of 410', {}, true),
      rec.assistant('Two tests fail; the chart is in site/index.html.'));
    const other = core.project('lumen');
    core.shell(other, 'backtest-v3');
    core.shell(other, 'needs-you');
    core.shell(core.project('tide'), 'broken');
    await patchSnapshots(app, { 'backtest-v3': { working: true }, 'needs-you': { waiting: 'permission', text: 'npm test 실행 허용?' }, broken: { failed: true } });
    await openChat(app, s.id);
    await expect(app.locator('.acard[data-path="site/index.html"]')).toHaveAttribute('data-state', 'ready');
    await both(app, 'window');
    await both(app, 'tree', app.locator('aside.sbar[data-side="left"]'));
    await both(app, 'tabs', app.locator('.centre .zh'));
    await both(app, 'state-tab-hover', app.locator('.centre .zh'), app.locator('.centre .zh .tab[data-tab]').last());
    const chatBox = app.locator(`.chat[data-session="${s.id}"]`);
    await both(app, 'chat', chatBox);
    // The end alone hides the user messages, tool rows, Edit card, failed Bash and thinking block: shoot the top and middle.
    // chat-late: one screen above the end, where the thinking block, code block, Edit and failed Bash rows sit.
    for (const [name, at] of [['chat-top', 0], ['chat-mid', 0.5], ['chat-late', -1]] as const) {
      await chatBox.locator('.cscroll').first().evaluate((e, f) => (e.scrollTop = f < 0 ? e.scrollHeight - 2 * e.clientHeight + 80 : (e.scrollHeight - e.clientHeight) * f), at);
      await app.waitForTimeout(400);
      await both(app, name, chatBox);
    }
    // The last turn's Read, Edit, Write and failed Bash fold into one row: open it, so their rows are shot and scanned.
    const group = chatBox.getByText(/ran 1 command/).last();
    await group.click();
    await app.waitForTimeout(400);
    await group.evaluate((e) => e.scrollIntoView({ block: 'start' }));
    await app.waitForTimeout(300);
    await both(app, 'chat-tools', chatBox);
    await both(app, 'state-chat-row-hover', chatBox, group);
    // Ticket 499: the thinking block. Only the Thinking view shows it: Ctrl+O cycles Normal, Thinking, Verbose.
    await app.keyboard.press('Control+KeyO');
    const thinking = chatBox.getByText('Thinking', { exact: true }).last();
    await expect(thinking).toBeVisible();
    await thinking.click();
    await thinking.evaluate((e) => e.scrollIntoView({ block: 'start' }));
    await app.waitForTimeout(300);
    await both(app, 'chat-thinking', chatBox);
    await app.keyboard.press('Control+KeyO');
    await app.keyboard.press('Control+KeyO'); // back to Normal, which the steps below expect
    // The Edit row opened: its raw INPUT and OUTPUT (this transcript's Edit renders no inline diff).
    await chatBox.getByText('Edit', { exact: true }).last().click();
    await app.waitForTimeout(400);
    await both(app, 'chat-edit', chatBox);
    await chatBox.locator('.cscroll').first().evaluate((e) => (e.scrollTop = e.scrollHeight));
    await app.locator('.composer textarea').fill('Run the two failing tests again and show me the output.');
    await both(app, 'composer', app.locator('.composer'));
    await app.locator('.composer textarea').fill('');
    await app.locator('.acard[data-path="site/index.html"]').getByRole('button', { name: 'Open' }).click();
    await expect(app.locator('.preview .pv-frame')).toBeVisible();
    await both(app, 'artifacts');
    await app.keyboard.press('Escape');
    await app.keyboard.press('Meta+KeyD');
    const chooser = app.getByRole('listbox', { name: 'Open in this split' });
    await expect(chooser).toBeVisible();
    await chooser.getByRole('option', { name: /^Diff/ }).click();
    await expect(app.locator('[data-split-id]')).toContainText('settings.ts');
    await both(app, 'diff');
    // Side by side: its table must look like the unified one, not like a split pane (ticket 477 round 4).
    await app.locator('[data-split-id]').getByRole('button', { name: 'Split', exact: true }).click();
    await expect(app.locator('[data-split-id] table.dl').first()).toBeVisible();
    await both(app, 'diff-split');
    await app.locator('[data-split-id]').getByRole('button', { name: 'Unified', exact: true }).click();
    await app.getByRole('button', { name: 'Close split' }).click();
    await expect(async () => {
      await app.keyboard.press('Meta+KeyK');
      await expect(app.locator('.palette input')).toBeFocused({ timeout: 3000 });
    }).toPass({ timeout: 15_000 });
    await both(app, 'palette');
    await both(app, 'state-palette-hover', undefined, app.locator('.palette [data-command]').nth(2));
  } finally {
    await art.close();
  }
});

const gitRepo = (p: string) => (git(p, 'init', '-q', '-b', 'main'), git(p, 'commit', '-q', '--allow-empty', '-m', 'init'), p);

// Ticket 499: hover, keyboard focus and an open menu driven for real (pointer, keys, right-click), then the three
// worktree dialogs: New worktree, Tidy and the discard sheet.
test('states and dialogs: hover, focus, menus, new worktree, tidy, discard', { tag: '@shots' }, async ({ app, core }) => {
  test.setTimeout(240_000);
  const p = gitRepo(core.project('nunchiro'));
  const w = (core.cli('worktree', 'create', '--project', p, '--branch', 'dirty', '--no-focus').worktrees as { path: string; branch: string }[]).find((x) => x.branch === 'dirty')!;
  fs.writeFileSync(path.join(w.path, 'lost.txt'), 'x');
  core.shell(p, 'main-shell');
  openQuiet(core);
  await openWindow(app);
  const tree = app.locator('aside.sbar[data-side="left"]');
  const head = app.locator('.grp[data-project="nunchiro"] .row.head');
  const wt = app.locator('.row.wt2').filter({ hasText: 'dirty' }).first();
  await expect(wt).toBeVisible();
  await both(app, 'state-tree-project-hover', tree, head);
  await both(app, 'state-tree-row-hover', tree, wt);
  // Keyboard focus: a key moves it, so the ring is the one a keyboard user sees (:focus-visible).
  await wt.focus();
  await app.keyboard.press('ArrowUp');
  await app.keyboard.press('ArrowDown');
  await both(app, 'state-tree-focus', tree);
  await app.keyboard.press('Tab');
  await both(app, 'state-tab-key-focus');
  // Open menu: the project's right-click menu, an item picked by keyboard, then one under the pointer.
  await app.locator('.grp[data-project="nunchiro"] button.n').click({ button: 'right' });
  const menu = app.getByRole('menu').last();
  await expect(menu).toBeVisible();
  await app.keyboard.press('ArrowDown');
  await both(app, 'state-menu-project');
  await both(app, 'state-menu-item-hover', undefined, menu.getByRole('menuitem').nth(2));
  await app.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);

  await head.hover();
  await app.getByRole('button', { name: 'New worktree in nunchiro', exact: true }).click();
  const nw = app.getByRole('dialog', { name: 'New worktree', exact: true });
  await expect(nw).toBeVisible();
  await nw.getByRole('textbox').first().fill('fix login redirect');
  await both(app, 'dialog-new-worktree');
  await app.keyboard.press('Escape');
  await expect(nw).toHaveCount(0);

  await app.locator('.grp[data-project="nunchiro"] button.n').click({ button: 'right' });
  await app.getByRole('menuitem', { name: /Tidy worktrees…/ }).click();
  const tidy = app.getByRole('dialog', { name: /^Tidy/ });
  await expect(tidy).toBeVisible();
  await both(app, 'dialog-tidy');
  await app.keyboard.press('Escape');
  await expect(tidy).toHaveCount(0);

  await wt.focus();
  await app.keyboard.press('Backspace');
  const sheet = app.getByRole('alertdialog', { name: 'dirty has unsaved work' });
  await expect(sheet).toBeVisible();
  await both(app, 'dialog-discard');
  await both(app, 'state-discard-hover', undefined, sheet.getByRole('button', { name: 'Discard and remove' }));
  await sheet.getByRole('button', { name: 'Cancel' }).click();
});

// Ticket 499: the permission sheet, opened as a user opens it: a script widget's "Needs approval" badge in the library.
test('permission sheet: from the widget library', { tag: '@shots' }, async ({ app, core }) => {
  const file = path.join(core.home, 'settings.json');
  fs.writeFileSync(file, JSON.stringify({ ...JSON.parse(fs.readFileSync(file, 'utf8')), script_widgets: true }));
  core.run(['serve', 'stop'], 10_000);
  await core.restart();
  const dir = path.join(core.home, 'widgets', 'open-prs');
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, 'widget.toml'), 'version = 1\nkind = "script"\nauthor = "test"\ncommand = ["/bin/sh", "run.sh"]\ninterval = 60\n');
  fs.writeFileSync(path.join(dir, 'run.sh'), 'echo prs\n');
  await openWindow(app, core.boot(), core);
  await app.locator('nav[data-bar="right"] .lay').click();
  const lib = app.getByRole('complementary', { name: 'Widget library' });
  const badge = lib.locator('.lcard[data-card="widget:open-prs"]').getByRole('button', { name: 'Needs approval' });
  await expect(badge).toBeVisible();
  await both(app, 'widget-library', lib);
  await both(app, 'state-widget-library-hover', lib, lib.locator('.lcard').first());
  await badge.click();
  await expect(app.getByRole('dialog', { name: 'Allow “open-prs”?' })).toBeVisible();
  await both(app, 'permission-sheet');
});

// Ticket 499: a terminal tab with coloured output, the side pane's Terminal and its Browser. The native browser view
// needs the app, so its bridge answers nothing (as browser-view.spec.ts); the pane's own chrome is what is measured.
// The terminal's text is drawn by xterm and is not scanned (its colours are the theme's ANSI palette); the shot shows it.
test('panes: terminal tab, side terminal, side browser', { tag: '@shots' }, async ({ app, core }) => {
  await app.addInitScript(() => {
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = { transformCallback: () => 0, invoke: () => Promise.resolve(null), metadata: {} };
  });
  const out = "printf 'cargo test\\n\\033[32mok\\033[0m 408 passed; \\033[31mFAILED\\033[0m 2; \\033[33mwarning\\033[0m 1; \\033[34mnote\\033[0m \\033[2mdim\\033[0m\\n'; exec cat";
  const a = core.shell(core.project('demo'), 'alpha', '/bin/sh', '-c', out);
  const agent = core.agent(core.project('demo'), 'agent', 'never-created', false);
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  await expect(app.locator(`.term[data-session="${a.id}"] .xterm-rows`)).toContainText('FAILED');
  await both(app, 'terminal-tab');
  await app.locator(`.tab[data-tab="${agent.id}"]`).click(); // the side pane belongs to an agent's tab
  await icon(app, 'right', 'Terminal').click();
  await expect(app.locator('[data-side-pane]:not([hidden])')).toBeVisible();
  await app.waitForTimeout(500);
  await both(app, 'side-terminal');
  await icon(app, 'right', 'Browser').click();
  await expect(app.locator('[data-side-pane]:not([hidden])').getByLabel('Address')).toBeVisible();
  await both(app, 'side-browser');
});

// Ticket 499: the Search sidebar with hits, a hit under the pointer, and no matches.
test('search panel: hits, hover, no matches', { tag: '@shots' }, async ({ app, core }) => {
  await searchSetup(app, core, { direct: true });
  await findText(app, 'needle');
  await expect(hits(app).first()).toBeVisible();
  await both(app, 'search-hits');
  await both(app, 'state-search-hit-hover', undefined, hits(app).nth(1));
  await findText(app, 'nothing-matches-this');
  await expect(searchStatus(app)).toHaveText('No matches');
  await both(app, 'search-empty');
});

// Ticket 499: onboarding, every step opened (477 shot only the page as it opens).
test('onboarding: every step', { tag: '@shots' }, async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await goPage(app, 'onboarding');
  const steps = app.locator('.ob-step');
  await expect(steps.first()).toBeVisible();
  const ids = await steps.evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.step!));
  for (const id of ids) {
    await app.locator(`.ob-step[data-step="${id}"]`).click();
    await app.waitForTimeout(300);
    await both(app, `onboarding-${id}`);
  }
  await both(app, 'state-onboarding-step-hover', undefined, steps.first());
});

// Ticket 499: two real catalogue themes (iTerm2-Color-Schemes, one dark, one light), imported as a user imports them:
// Appearance, Show all, search, Enter on the card. The real core fetches them, so this needs the network.
test('catalogue themes: Dracula and iTerm2 Solarized Light', { tag: '@shots' }, async ({ app, core }) => {
  test.setTimeout(240_000);
  const p = gitRepo(core.project('nunchiro'));
  core.shell(p, 'main-shell', '/bin/sh', '-c', "printf '\\033[32mok\\033[0m 408 passed; \\033[31mFAILED\\033[0m 2\\n'; exec cat");
  await openWindow(app);
  for (const name of ['Dracula', 'iTerm2 Solarized Light']) {
    const id = slug(name);
    await openTheme(app);
    await app.getByRole('radio', { name: 'One theme' }).check();
    await themeSearch(app, name);
    const pick = themeCard(app, name).locator('.tpick');
    await expect(pick).toBeEnabled({ timeout: 30_000 });
    await pick.press('Enter'); // a click previews, Enter keeps (ticket 162)
    await expect(app.locator(`.tcard[data-theme-id="imported:${name}"] .tpick`)).toHaveAttribute('aria-pressed', 'true', { timeout: 30_000 });
    await app.mouse.move(1435, 895);
    await shoot(app, 'catalogue', `${id}-appearance`);
    await app.getByRole('button', { name: 'Close Settings' }).click();
    await app.mouse.move(1435, 895);
    await app.waitForTimeout(300);
    await shoot(app, 'catalogue', `${id}-window`);
    await app.locator('.grp[data-project="nunchiro"] .row.head').hover();
    await shoot(app, 'catalogue', `${id}-tree-hover`, app.locator('aside.sbar[data-side="left"]'));
    await app.locator('.grp[data-project="nunchiro"] button.n').click({ button: 'right' });
    await expect(app.getByRole('menu').last()).toBeVisible();
    await app.keyboard.press('ArrowDown');
    await shoot(app, 'catalogue', `${id}-menu`);
    await app.keyboard.press('Escape');
    await app.keyboard.press('Meta+KeyK');
    await expect(app.locator('.palette input')).toBeFocused();
    await shoot(app, 'catalogue', `${id}-palette`);
    await app.keyboard.press('Escape');
  }
});


// Ticket 552: the screens 499 never shot. Dialogs and menus are opened as a user opens them (palette, right-click, a
// button); each shot name is listed in docs/tickets/v2/issues/552-theme-sweep-all.md.
test('552 dialogs: add project, new project, clone, new session, decision card, deny, quit, close notice', { tag: '@shots' }, async ({ app, core }) => {
  test.setTimeout(180_000);
  fakes(core);
  const repo = decisionRepo(core, 'repo');
  const agent = core.agent(repo, 'main-a', 'go-a');
  await openWindow(app);
  const palette = async (command: string) => {
    await app.keyboard.press('Meta+KeyK');
    const p = app.getByRole('dialog', { name: 'Command palette' });
    await expect(p).toBeVisible();
    await p.getByRole('combobox').fill(command);
    await app.keyboard.press('Enter');
  };
  await palette('Add project');
  const add = app.getByRole('dialog', { name: 'Add project', exact: true });
  await expect(add).toBeVisible();
  await both(app, 'dialog-add-project');
  await add.getByRole('button', { name: /^Create new/ }).click();
  await expect(app.getByRole('dialog', { name: 'New project' })).toBeVisible();
  await both(app, 'dialog-new-project');
  await app.getByRole('dialog', { name: 'New project' }).getByRole('button', { name: 'Back' }).click();
  await add.getByRole('button', { name: /^Clone/ }).click();
  await expect(app.getByRole('dialog', { name: 'Clone a repository' })).toBeVisible();
  await both(app, 'dialog-clone');
  await app.keyboard.press('Escape');

  await app.keyboard.press('Meta+KeyK');
  await app.getByRole('dialog', { name: 'Command palette' }).locator('[data-command="session.new"]').click();
  await expect(app.getByRole('dialog', { name: 'New tab' })).toBeVisible();
  await both(app, 'dialog-new-session');
  await app.keyboard.press('Escape');

  // A permission asked: the tree's decision line, the decision card from "details", and the deny instruction box.
  show(agent.cwd, 'go-a', PERMISSION('touch out-a'));
  const line = app.locator(`.q[data-line="${agent.id}"]`);
  await expect(line).toBeVisible({ timeout: 8000 });
  await both(app, 'tree-decision-line', app.locator('aside.sbar[data-side="left"]'));
  await line.locator('[data-act="deny"]').click();
  await expect(app.locator('.dn input')).toBeVisible();
  await both(app, 'decision-deny-instruction', app.locator('aside.sbar[data-side="left"]'));
  await line.locator('[data-act="details"]').click();
  await expect(app.locator('.deccard .dc-note')).toBeVisible();
  await both(app, 'decision-card');
  await app.keyboard.press('Escape');
  // History in the right sidebar (as history-1073 opens it); the Decisions widget is the decision-card shot above.
  await icon(app, 'right', 'History').click();
  await expect(app.locator('aside.sbar[data-side="right"][data-widget="history"]')).toBeVisible();
  await both(app, 'history-side');
  await icon(app, 'right', 'History').click();

  // The full quit lists the running agent and the pending item; the first window close shows a one-time notice.
  await app.evaluate(() => window.dispatchEvent(new Event('nunchiro:quit-request')));
  await expect(app.getByRole('dialog', { name: 'Quit and stop all agents' })).toBeVisible();
  await both(app, 'dialog-quit');
  await app.keyboard.press('Escape');
  await app.evaluate(() => window.dispatchEvent(new Event('nunchiro:close-request')));
  await expect(app.getByRole('dialog', { name: 'Closing the window' })).toBeVisible();
  await both(app, 'dialog-close-notice');
});

test('552 board: card editor and widget editor', { tag: '@shots' }, async ({ app, core }) => {
  core.shell(core.project('nunchiro'), 'core-serve');
  boardSeed(core, [{ id: 'c1', title: 'Write the release notes', column: 'todo' }]);
  await openBoard(app, core);
  const board = app.locator('.board');
  await cardOf(app, 'Write the release notes').locator('.bmain').click();
  await app.getByRole('complementary', { name: 'Card detail' }).getByRole('button', { name: 'Edit card' }).click();
  await expect(app.getByRole('dialog', { name: 'Edit card' })).toBeVisible();
  await both(app, 'board-card-editor');
  await app.keyboard.press('Escape');
  await expect(app.getByRole('dialog', { name: 'Edit card' })).toHaveCount(0);
  if (!(await board.isVisible())) await app.locator('.ib.r').getByRole('button', { name: /^Board( · |$)/ }).click(); // Esc may close the widget too
  await app.mouse.move(2, 2);
  await board.getByRole('button', { name: 'Edit board widget' }).click();
  await expect(app.getByRole('dialog', { name: 'Edit board widget' })).toBeVisible();
  await both(app, 'board-widget-editor');
});

test('552 composer menus: model, effort, permission mode, slash, file mention', { tag: '@shots' }, async ({ app, core }) => {
  const p = core.project('demo-claude');
  git(p, 'init', '-q');
  fs.mkdirSync(path.join(p, '.claude/commands'), { recursive: true });
  fs.writeFileSync(path.join(p, '.claude/commands/ship.md'), '# ship\n');
  fs.mkdirSync(path.join(p, 'src/tree'), { recursive: true });
  fs.writeFileSync(path.join(p, 'src/tree/Tree.tsx'), 'export const tree = 1;\n');
  core.cli('session', 'start', '--kind', 'claude', '--project', p, '--label', 'claude', '--model', 'never');
  await openWindow(app);
  const composer = app.locator('.composer').first();
  const box = app.locator('.cbox textarea').first();
  for (const [name, trigger] of [['model', composer.locator('[data-picker="model"]')], ['effort', composer.locator('[data-picker="effort"]')], ['permission', composer.locator('.ch.perm')]] as const) {
    await trigger.click();
    await expect(app.getByRole('menu').last()).toBeVisible();
    await both(app, `composer-menu-${name}`);
    await app.keyboard.press('Escape');
    await expect(app.getByRole('menu')).toHaveCount(0);
  }
  await composer.getByRole('button', { name: 'Commands and skills', exact: true }).click();
  await expect(app.getByRole('listbox', { name: 'Commands and skills' })).toBeVisible();
  await both(app, 'composer-menu-slash');
  await box.fill('');
  await box.fill('@tree');
  await expect(app.getByRole('listbox', { name: 'Files' })).toBeVisible();
  await both(app, 'composer-menu-file');
  await box.fill('');
});

// Ticket 552: the first-run import step with its results (499 shot the step closed), as import-open.spec.ts drives it.
test.describe('552 first run', { tag: '@shots' }, () => {
  test.use({ firstRun: true });
  test('import step: found conversations, imported, search hits', async ({ app, core }) => {
    const rec = (o: object) => JSON.stringify(o) + '\n';
    const dir = path.join(core.home, 'claude-home/projects/-work-app');
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, 'c1.jsonl'), rec({ type: 'user', cwd: '/work/app', message: { role: 'user', content: 'migrate the zebra table' } }) + rec({ type: 'assistant', message: { role: 'assistant', content: [{ type: 'text', text: 'Done, the zebra table is renamed.' }] } }));
    fs.writeFileSync(path.join(dir, 'c2.jsonl'), rec({ type: 'user', cwd: '/work/app', message: { role: 'user', content: 'write the release notes' } }));
    await openWindow(app);
    const step = app.locator('[data-step="import"]');
    await expect(step).toBeVisible();
    await both(app, 'firstrun-import');
    await step.getByRole('button', { name: 'Look for conversations' }).click();
    await step.getByRole('button', { name: 'Select all' }).click();
    await both(app, 'firstrun-import-found', step);
    await step.getByRole('button', { name: /^Import \d+ selected/ }).click();
    await expect(step.getByRole('status')).toContainText('Imported');
    const find = step.getByRole('textbox', { name: 'Search imported conversations' });
    await find.fill('zebra');
    await find.press('Enter');
    await expect(step.locator('[data-hit]')).not.toHaveCount(0);
    await both(app, 'firstrun-import-hits', step);
  });
});

// Ticket 552: the pairing page a browser sees before it is paired (as inputs-one-style.spec.ts opens it), and the crash
// screen (as crash-screen.spec.ts). Both are drawn outside the app's theme code, so they follow prefers-color-scheme.
test('552 pairing page', { tag: '@shots' }, async ({ app, core, browser }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  const ctx = await browser.newContext({ viewport: { width: 1440, height: 900 } });
  const phone = await ctx.newPage();
  await phone.route('**/', async (r) => {
    const res = await r.fetch();
    r.fulfill({ response: res, body: (await res.text()).replace('<head>', '<head><meta name="nunchiro-browser">') });
  });
  await phone.goto(app.url());
  await expect(phone.locator('.pairing input').first()).toBeVisible();
  await both(phone, 'pairing', undefined, undefined, false);
  // The page is served by the test's static server, which has no /pair: the first try shows the unreachable error.
  await phone.getByRole('button', { name: /pair/i }).click();
  await expect(phone.getByRole('alert')).toBeVisible();
  await both(phone, 'pairing-unreachable', undefined, undefined, false);
  // Then the core answers with a code, as it does for a real browser.
  await phone.route('**/pair*', (r) => r.fulfill({ json: r.request().method() === 'POST' ? { id: 'p1', code: '482 193' } : { state: 'waiting' } }));
  await phone.getByRole('button', { name: /pair/i }).click();
  await expect(phone.locator('[data-pair-code]')).toBeVisible();
  await both(phone, 'pairing-code', undefined, undefined, false);
  await ctx.close();
});

test('552 crash screen', { tag: '@shots' }, async ({ app }) => {
  await app.addInitScript(() => ((window as unknown as { __testCrash?: string }).__testCrash = 'render'));
  await app.goto('/');
  await expect(app.getByRole('alert').filter({ hasText: 'This window hit a problem' })).toBeVisible();
  await both(app, 'crash-screen', undefined, undefined, false);
});

// Pages and views added after 11-15 (scorecard DE2): the Bots view, the Team view, the PR view, git actions in the Diff
// dock, an ACP agent's card and the Accounts steps, and an ACP agent kind in New tab. The scenes are the specs' own
// (bots-1168, leader-tasks-990, pr-view, git-actions, accounts-acp-signin).
async function openBots(app: Page) {
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  const view = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots]');
  await expect(view).toBeVisible();
  return view;
}

test('bots: the lead header, the roster, a bot page and its Models fold, New bot', { tag: '@shots' }, async ({ app, core }) => {
  tokenClaude(core);
  const project = leadRepo(core, 'nunchiro');
  mates(core, [
    { id: 'bot-mina', name: 'Mina', job: 'Runs your office: brief, reply drafts, follow-ups.', lead: true },
    { id: 'bot-dalsu', name: 'Dalsu', job: 'Splits goals into tasks, staffs and reviews them.', project, lead: true },
    { id: 'bot-ori', name: 'Ori', job: "Reviews every lead's work before it lands.", project },
    { id: 'bot-bom', name: 'Bom', job: 'Writes release notes from what landed.' },
  ]);
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Dalsu');
  await both(app, 'bots-lead-header');
  const view = await openBots(app);
  await both(app, 'bots-roster');
  await view.locator('[data-bot="bot-mina"]').click();
  await expect(app.locator('[data-bot-page="bot-mina"] .bot-soul')).not.toBeEmpty();
  await both(app, 'bots-page');
  await app.locator('[data-bot-page="bot-mina"] details[data-bot-models] summary').click();
  await both(app, 'bots-page-models');
  await app.getByRole('button', { name: 'Close Bots' }).click();
  await (await openBots(app)).locator('[data-bots-new]').click();
  await expect(app.getByRole('dialog', { name: 'New bot' })).toBeVisible();
  await both(app, 'bots-new');
});

test('team view: the side widget and the wide tab', { tag: '@shots' }, async ({ app, core }) => {
  test.setTimeout(120_000);
  await leaderScene(app, core);
  const side = await openTeam(app);
  await expect(side.getByRole('button', { name: 'Actions for palette' })).toBeVisible({ timeout: 15_000 });
  await both(app, 'team-side');
  await side.getByRole('button', { name: 'Open as a tab' }).click();
  await expect(app.locator('.pane > .teamv')).toHaveAttribute('data-wide');
  await both(app, 'team-wide');
});

chatTest('pr view: off, on, and the PRs tab', { tag: '@shots' }, async ({ page: app, chatCore }) => {
  await app.addInitScript(() => localStorage.setItem('nunchiro.chatView.v2', 'verbose'));
  ghShim(chatCore.home);
  const s = chatCore.chat('alpha');
  append(s.file, rec.user('open a pr'), rec.use('t1', 'Bash', { command: 'gh pr create' }), rec.result('t1', PR_URL));
  await openChat(app, s.id);
  const chip = app.locator('.shead .prchip button').first();
  await expect(chip).toBeVisible({ timeout: 20_000 });
  await both(app, 'pr-chip', app.locator('.shead'));
  await chip.click();
  const dlg = app.getByRole('dialog', { name: 'Pull request' });
  await expect(dlg.getByText('Turn on live PR status')).toBeVisible();
  await both(app, 'pr-view-off');
  await dlg.getByRole('button', { name: 'Turn on' }).click();
  await expect(dlg.locator('.pr-diff [data-line="add"]')).toBeVisible();
  await both(app, 'pr-view');
  await dlg.getByRole('tab', { name: 'PRs' }).click();
  await expect(dlg.locator('.pr-row')).toHaveCount(6);
  await both(app, 'pr-list');
  // The Issues tab: the open issues of the repositories the PRs tab shows, then one issue (as issue-view.spec.ts).
  await dlg.getByRole('tab', { name: 'Issues' }).click();
  await expect(dlg.locator('.pr-row .pr-rtitle')).toHaveText(['Crash when the tree is empty', 'Older issue']);
  await both(app, 'pr-issues');
  await dlg.locator('.pr-row').first().click();
  await expect(dlg.getByRole('heading', { name: /Crash when the tree is empty/ })).toBeVisible();
  await both(app, 'pr-issue');
});

// Pages added after the kept sweep (scorecard DE2): Browse plugins, Triggers, a bot's Memory, the Digest and Project
// notes. The scenes are the specs' own (plugins-browse, triggers-window, bot-memory, home-digest, project-notes-f5).
test('plugins: Browse plugins, then one installed', { tag: '@shots' }, async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await harness(app, core);
  await openWindow(app);
  const browse = await pluginsPage(app);
  await expect(browse).toContainText('Quiet hours');
  await both(app, 'plugins-browse');
  await browse.getByRole('button', { name: 'Install Quiet hours' }).click();
  await expect(app.locator('.plg[data-plugin="quiet-hours"]')).toContainText('Not approved');
  await both(app, 'plugins-installed');
});

test('triggers: none yet, the form, and one trigger', { tag: '@shots' }, async ({ app, core }) => {
  core.shell(core.project('demo'), 'main');
  await openWindow(app);
  await (await openWidget(app)).locator('[data-move="tab"]').click();
  const section = app.locator('.schedv[data-where="tab"] [data-triggers]');
  await expect(section.getByText('No triggers yet.')).toBeVisible();
  await both(app, 'triggers-empty');
  await section.getByRole('button', { name: 'Add trigger' }).click();
  const form = section.getByRole('form', { name: 'New trigger' });
  await form.getByRole('combobox', { name: 'When' }).selectOption({ label: 'GitHub: checks fail on my pull request' });
  await form.getByRole('textbox', { name: 'Repository' }).fill('o/r');
  await form.getByRole('textbox', { name: 'Name' }).fill('fix checks');
  await form.getByRole('textbox', { name: 'What' }).fill('Find why the checks failed and fix it.');
  await both(app, 'triggers-form');
  await form.getByRole('button', { name: 'Add', exact: true }).click();
  await expect(section.locator('[data-trigger="fix-checks"]')).toContainText('GitHub · o/r · demo');
  await both(app, 'triggers');
});

test('bot memory: the Memory tab and the Bots view Memory group', { tag: '@shots' }, async ({ app, core }) => {
  bom(core);
  await openWindow(app, {}, core);
  const mem = await memoryTab(app);
  await expect(mem.getByRole('region', { name: 'Always read' })).toContainText('the index · 7 of 200 lines');
  await both(app, 'bots-memory');
  await app.getByRole('button', { name: 'Close Bots' }).click();
  const group = (await openBots(app)).locator('[data-bots-memory]');
  await group.locator('summary').click();
  await expect(group.getByRole('radiogroup', { name: 'Keep saved copies' })).toBeVisible();
  await both(app, 'bots-memory-keep');
});

test('digest: the page from Home', { tag: '@shots' }, async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  const noMoreLines = await digestLine(app);
  await openWindow(app, {}, core);
  await app.locator('[data-digest-row]').click();
  await expect(app.locator('.dgv .dg-line')).toContainText('Schedule ran: Release notes');
  await both(app, 'digest');
  // Read: nothing new since then (the page's empty state).
  noMoreLines();
  await app.locator('.dgv').getByRole('button', { name: 'Mark read' }).click();
  await expect(app.locator('.dgv .dg-empty')).toBeVisible();
  await expect(app.locator('.dgv .dg-line')).toHaveCount(0);
  await both(app, 'digest-empty');
});

chatTest('project notes: the tree row and the notes tab', { tag: '@shots' }, async ({ page: app, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  append(s.file, rec.user('Hello.'), rec.assistant('Hi.'), rec.end());
  await notesFake(app, s.cwd, {});
  await openChat(app, s.id);
  await app.locator(`[data-notes-row="${s.cwd}"]`).click();
  await expect(app.locator(`[data-notes-view="${s.cwd}"] [data-notes-card="progress"]`)).toBeVisible();
  await both(app, 'project-notes');
});

// Sweep part 2 (views and empty states): the empty Project notes, PR Issues and Digest; History as a wide tab and an
// imported conversation; Browser as a centre tab; the key sheet. The scenes are the specs' own (project-notes-f5,
// issue-view, home-digest, history-1073, browser-centre-tab, keys-basics).
chatTest('project notes: started, nothing in it yet', { tag: '@shots' }, async ({ page: app, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  append(s.file, rec.user('Hello.'), rec.assistant('Hi.'), rec.end());
  await notesFake(app, s.cwd, {}, () => [], false, EMPTY_NOTES);
  await openChat(app, s.id);
  await app.locator(`[data-notes-row="${s.cwd}"]`).click();
  await expect(app.locator(`[data-notes-view="${s.cwd}"] .nv-empty`).first()).toBeVisible();
  await both(app, 'project-notes-empty');
});

chatTest('pr issues: no open issue', { tag: '@shots' }, async ({ page: app, chatCore }) => {
  ghShim(chatCore.home);
  noIssues(chatCore.home);
  const s = chatCore.chat('alpha');
  append(s.file, rec.user('open a pr'), rec.use('t1', 'Bash', { command: 'gh pr create' }), rec.result('t1', PR_URL));
  await openChat(app, s.id);
  await app.locator('.shead .prchip button').first().click();
  const dlg = app.getByRole('dialog', { name: 'Pull request' });
  await dlg.getByRole('button', { name: 'Turn on' }).click();
  await dlg.getByRole('tab', { name: 'Issues' }).click();
  await expect(dlg.getByText(/^No open issues/)).toBeVisible();
  await both(app, 'pr-issues-empty');
});

test('history: as a wide tab, and a conversation started in a terminal', { tag: '@shots' }, async ({ app, core }) => {
  const shop = core.project('shop');
  transcripts(core, shop, 'c1', 'c2');
  core.shell(shop, 'ran', '/usr/bin/true');
  await openWindow(app);
  await icon(app, 'right', 'History').click();
  await app.locator('[data-history-view]').getByRole('button', { name: 'Open as a tab' }).click();
  const tab = app.locator('[data-history-view][data-where="tab"]');
  await expect(tab.locator('[data-history="claude:c2"]')).toBeVisible();
  await both(app, 'history-tab');
  const row = tab.locator('[data-history="claude:c2"]');
  await row.hover();
  await row.locator('.hr-acts').getByRole('button', { name: 'View conversation' }).click();
  await expect(app.locator('.tab[data-tab="imported:claude:c2"]')).toHaveAttribute('aria-selected', 'true');
  await both(app, 'imported-chat');
});

test('browser: My browser as a centre tab', { tag: '@shots' }, async ({ app, core }) => {
  await fakeApp(app);
  core.agent(core.project('alpha'), 'a', 'never-created', false);
  await openWindow(app);
  await app.getByRole('button', { name: 'New session', exact: true }).click();
  await app.getByRole('dialog', { name: 'New tab' }).getByRole('option', { name: 'New browser tab' }).click();
  await expect(app.locator('.tabs [role="tab"][data-browser-tab]')).toHaveAttribute('aria-selected', 'true');
  await both(app, 'browser-tab');
});

test('key sheet: every key', { tag: '@shots' }, async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await app.keyboard.press('Meta+Slash');
  await expect(app.locator('.prefix-help .ph-row[data-command="session.new"]')).toHaveCount(1);
  await both(app, 'key-sheet');
});

test('git actions: the Diff dock button on a worktree branch and its tip', { tag: '@shots' }, async ({ app, core }) => {
  const origin = core.project('origin.git');
  git(origin, 'init', '-q', '--bare', '-b', 'main');
  const project = core.project('demo');
  git(project, 'init', '-q', '-b', 'main');
  fs.writeFileSync(path.join(project, 'login.ts'), 'export const a = 1;\n');
  git(project, 'add', '-A');
  git(project, 'commit', '-q', '-m', 'init');
  git(project, 'remote', 'add', 'origin', origin);
  git(project, 'push', '-q', '-u', 'origin', 'main');
  git(project, 'remote', 'set-head', 'origin', 'main');
  fs.copyFileSync(path.join(REPO, 'crates/nunchiro/tests/fixtures/claude-picker'), path.join(core.home, 'bin/claude'));
  fs.writeFileSync(path.join(core.home, 'bin/gh'), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
  const w = (core.cli('worktree', 'create', '--project', project, '--branch', 'fix-login', '--no-focus').worktrees as { path: string; branch: string }[]).find((x) => x.branch === 'fix-login')!;
  const s = core.cli('session', 'start', '--kind', 'claude', '--project', w.path, '--label', 'calm').session as { cwd: string };
  fs.writeFileSync(path.join(s.cwd, 'login.ts'), 'export const a = 2;\n');
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true }).click();
  const button = app.getByRole('complementary', { name: 'Diff' }).getByRole('button', { name: 'Commit', exact: true }); // #279: the app's own Commit is the dock's button; the agent's "Commit, push & PR" is gone
  await expect(button).toBeVisible();
  await both(app, 'git-actions');
  await both(app, 'state-git-actions-hover', undefined, button);
});

test('agent kinds and Accounts steps: an ACP card signing in, a Claude account, Add account, New tab', { tag: '@shots' }, async ({ app, core }) => {
  test.setTimeout(120_000);
  const cmd = path.join(core.home, 'bin/acme');
  const py = path.join(REPO, 'crates/nunchiro-core/tests/fixtures/acp/signin_agent.py');
  fs.writeFileSync(cmd, `#!/bin/sh\n[ "$1" = --version ] && { echo 'acme 0.9.1'; exit 0; }\nexec /usr/bin/python3 ${py} ${path.join(core.home, 'acme.state')} methods:agent,terminal link:https://acme.example/login hold "$@"\n`, { mode: 0o700 });
  fs.writeFileSync(agentsToml(core), tomlEntry('acme', cmd));
  ownerOk(core, { op: 'acp_agent_grant', name: 'acme', hash: ownerOk(core, { op: 'acp_agent_status', name: 'acme' }).view.hash });
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'Providers');
  await openRow(app, 'acme');
  const acme = app.locator('#s-accounts .acct-agent[data-agent="acme"]');
  await expect(acme.getByRole('radiogroup', { name: 'Sign-in method' })).toBeVisible();
  await acme.scrollIntoViewIfNeeded();
  await both(app, 'accounts-acp-signin');
  await acme.getByRole('button', { name: 'Sign in', exact: true }).click();
  await expect(acme.locator('[data-detail-section="sign-in"] .pchip')).toContainText('Signing in');
  await both(app, 'accounts-acp-signing-in');
  await acme.getByRole('button', { name: 'Cancel' }).click();
  await openRow(app, 'claude');
  const claude = app.locator('#s-accounts .acct-agent[data-agent="claude"]');
  await claude.scrollIntoViewIfNeeded();
  await both(app, 'accounts-claude');
  await openAdd(app, 'claude');
  await both(app, 'accounts-add');
  await app.keyboard.press('Escape');
  await app.keyboard.press('Escape');
  await app.keyboard.press('Meta+KeyK');
  await app.getByRole('dialog', { name: 'Command palette' }).locator('[data-command="session.new"]').click();
  const tab = app.getByRole('dialog', { name: 'New tab' });
  await expect(tab).toContainText('acme');
  await both(app, 'dialog-new-tab-agent-kinds');
});

// Phase 4 (DE2): the Phase 3 surfaces, each in dark and light with its states. `clean` shots also fail on any text under
// 4.5:1 and any clipped, escaping or overlapping control inside Settings. The scenes are the specs' own
// (accounts-default-picker, accounts-provider-rows, machines-access, machines-pair-flow, new-session-run-on).

/** An approved fake ACP agent that has been started once, so it has listed its models and levels (as the picker spec). */
function startedAcp(core: Core, name: string) {
  fs.writeFileSync(agentsToml(core), tomlEntry(name, fakeAcp(core, name === 'antigravity' ? 'agy' : name, `${name} 0.9.1`)));
  ownerOk(core, { op: 'acp_agent_grant', name, hash: ownerOk(core, { op: 'acp_agent_status', name }).view.hash });
  ownerOk(core, { op: 'start', session: { kind: 'acp', project: core.project('demo'), args: [name], model: null, effort: null, resume: null } });
}
const defaultAgentSelect = (app: Page) => app.locator('[data-row="newDefaultAgent"] select');
const defaultModelSelect = (app: Page) => app.locator('[data-row="newDefaultModel"] select');
const defaultEffortRow = (app: Page) => app.locator('[data-row="newDefaultEffort"]');
async function pickDefaultEffort(app: Page, value: string) {
  const row = defaultEffortRow(app);
  const sel = row.locator('select');
  if ((await sel.count()) > 0) await sel.selectOption(value);
  else await row.locator(`input[type="radio"][value="${value}"]`).check();
}

test('accounts & models: the one default picker, Antigravity not yet approved', { tag: '@shots' }, async ({ app, core }) => {
  test.setTimeout(180_000);
  // Antigravity is found on the PATH and not approved: its split row says so and the Default agent select omits it until approved.
  fakeAcp(core, 'agy', 'agy 1.0');
  startedAcp(core, 'acme');
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'Providers');
  const picker = app.locator('[data-row="newDefaultAgent"]');
  await expect(app.locator('#s-accounts [role="option"][data-agent="antigravity"]')).toBeVisible();
  await expect.poll(() => defaultAgentSelect(app).locator('option').allTextContents()).not.toContain('Antigravity');
  await picker.scrollIntoViewIfNeeded();
  await clean(app, 'accounts-picker');
  await defaultAgentSelect(app).selectOption('claude');
  await defaultModelSelect(app).selectOption('opus');
  await pickDefaultEffort(app, 'high');
  await expect(picker.locator('.sds')).toHaveText('A new session starts with Claude · Opus · high.');
  await clean(app, 'accounts-picker-claude');
  await defaultAgentSelect(app).selectOption('acp:acme');
  await expect.poll(() => defaultModelSelect(app).locator('option').allTextContents()).toContain('Smart');
  await defaultModelSelect(app).selectOption('smart');
  await pickDefaultEffort(app, 'low');
  await clean(app, 'accounts-picker-acp');
  await defaultAgentSelect(app).selectOption('terminal');
  await expect(app.locator('[data-row="newDefaultModel"]')).toHaveCount(0);
  await expect(picker.locator('.sds')).toContainText('Plain shell');
  await clean(app, 'accounts-picker-shell');
  // The pinned Antigravity row, opened: its split detail pane with sign-in block and Advanced.
  await openRow(app, 'antigravity');
  const agy = app.locator('#s-accounts .acct-agent[data-agent="antigravity"]');
  await expect(agy.locator('.psplit-dbody')).toBeVisible();
  await agy.scrollIntoViewIfNeeded();
  await clean(app, 'accounts-antigravity-pinned');
});

test('accounts & models: Antigravity approved, its own models and levels in the picker', { tag: '@shots' }, async ({ app, core }) => {
  test.setTimeout(120_000);
  startedAcp(core, 'antigravity');
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'Providers');
  await expect.poll(() => defaultAgentSelect(app).locator('option').allTextContents()).toContain('Antigravity');
  await defaultAgentSelect(app).selectOption('acp:antigravity');
  await expect.poll(() => defaultModelSelect(app).locator('option').allTextContents()).toContain('Smart');
  await defaultModelSelect(app).selectOption('smart');
  await expect(defaultEffortRow(app)).toContainText('High');
  await app.locator('[data-row="newDefaultAgent"]').scrollIntoViewIfNeeded();
  await clean(app, 'accounts-picker-antigravity');
  await openRow(app, 'antigravity');
  await app.locator('#s-accounts .acct-agent[data-agent="antigravity"]').scrollIntoViewIfNeeded();
  await clean(app, 'accounts-antigravity-approved');
});

test('machines: access ceiling, project folders, the four-step pair flow, Safety list and Run on', { tag: '@shots' }, async ({ app, core }) => {
  test.setTimeout(180_000);
  const local = localProject(core);
  await mockMachines(app, [row('macbook', 'up', { access: 'auto', projects: { [local]: '/srv/app' } }), row('studio', 'down')]);
  await openPage(app, 'SSH machines');
  await expect(card(app, 'macbook').locator('.machine-row .machine-access')).toHaveText('Auto');
  await expect(card(app, 'studio').locator('.machine-row .machine-access')).toHaveText('Approval required');
  await clean(app, 'machines-list');
  // The open row: the four access levels (the ceiling), the project folders and More.
  const mac = card(app, 'macbook');
  await mac.locator('.machine-row').click();
  const level = mac.getByRole('radiogroup', { name: 'Access on macbook', exact: true });
  await expect(level.getByRole('radio')).toHaveCount(4);
  await expect(level.getByRole('radio', { name: 'Auto', exact: true })).toBeChecked();
  await mac.scrollIntoViewIfNeeded();
  await clean(app, 'machines-access-levels');
  await level.locator('label', { hasText: 'Full access' }).click();
  await expect(mac.getByRole('group', { name: 'Full access', exact: true })).toContainText('Folder trust and new commands still ask you.');
  await clean(app, 'machines-full-access-ask');
  await mac.getByRole('group', { name: 'Full access', exact: true }).getByRole('button', { name: 'Cancel', exact: true }).click();
  const folders = mac.getByRole('group', { name: 'Project folders', exact: true });
  await expect(folders.locator('li')).toHaveText('local → /srv/app');
  await folders.getByRole('button', { name: 'Edit folders', exact: true }).click();
  const field = folders.getByRole('textbox', { name: 'Folder on macbook for local', exact: true });
  await field.fill('srv/app/');
  await folders.getByRole('button', { name: 'Save folders', exact: true }).click();
  await expect(folders.getByRole('alert')).toContainText('Each folder is a full path on macbook');
  await clean(app, 'machines-folders-error');
  await field.fill('/srv/app2');
  await clean(app, 'machines-folders-edit');
  await folders.getByRole('button', { name: 'Save folders', exact: true }).click();
  await expect(folders.locator('li')).toHaveText('local → /srv/app2');
  await mac.getByRole('button', { name: 'More', exact: true }).click();
  await expect(mac.getByRole('button', { name: 'Diagnostics', exact: true })).toBeVisible();
  await clean(app, 'machines-more');
  // Pair a machine: Address, Verify, Access, Project folders.
  const form = app.locator('form.machine-add');
  const step = form.locator('[aria-current="step"]');
  const press = (name: string) => form.getByRole('button', { name, exact: true }).click();
  await app.getByRole('button', { name: 'Pair a machine', exact: true }).click();
  await expect(step).toHaveText('1. Address');
  await form.getByRole('combobox', { name: 'Host', exact: true }).fill('mini');
  await clean(app, 'machines-pair-1-address');
  await press('Continue');
  await expect(step).toHaveText('2. Verify');
  await clean(app, 'machines-pair-2-verify');
  await press('Continue');
  await expect(step).toHaveText('3. Access');
  await form.locator('label', { hasText: 'Full access' }).click();
  await expect(form).toContainText('Folder trust questions and new-command approvals stay yours');
  await clean(app, 'machines-pair-3-access');
  await press('Continue');
  await expect(step).toHaveText('4. Project folders');
  await press('Add a folder');
  await form.getByRole('textbox', { name: 'Folder on mini for local', exact: true }).fill('/srv/app');
  await clean(app, 'machines-pair-4-folders');
  await app.keyboard.press('Escape');
  await expect(form).toHaveCount(0);
  // Sharing & access lists each paired machine's level beside the rule that holds at every level.
  await goPage(app, 'browser');
  await app.locator('#sec-paired-machines').scrollIntoViewIfNeeded();
  await expect(app.locator('.settings [data-paired="macbook"] .machine-access')).toHaveText('Auto');
  await clean(app, 'safety-paired-machines');
  // New tab: Run on lists This Mac and the paired machines, a machine that is not connected disabled.
  await closeSettings(app);
  await app.evaluate((project) => window.dispatchEvent(new CustomEvent('nunchiro:session.new', { detail: { project } })), local);
  const tab = app.getByRole('dialog', { name: 'New tab', exact: true });
  const runOn = tab.getByRole('combobox', { name: 'Run on', exact: true });
  await expect(runOn.locator('option')).toHaveText(['This Mac', 'macbook · Auto', 'studio · Approval required (not connected)']);
  await both(app, 'dialog-new-tab-run-on');
  await runOn.selectOption('macbook');
  await expect(tab.locator('.nt-in')).toHaveText('in app2 on macbook');
  await both(app, 'dialog-new-tab-run-on-machine');
});

// The folder-trust question (a card, since ticket 1190): in the Decisions widget with Yes and No on it, in the empty chat
// that waits for the answer, and as the tree's decision line.
const TRUST = ' Accessing workspace:\r\n\r\n /work/repo\r\n\r\n Quick safety check: Is this a project you created or one you trust?\r\n\r\n ❯ 1. Yes, I trust this folder\r\n   2. No, exit\r\n';
test('folder trust: the card, the tree line and the empty chat', { tag: '@shots' }, async ({ app, core }) => {
  test.setTimeout(120_000);
  fakes(core);
  const repo = decisionRepo(core, 'repo');
  const agent = core.agent(repo, 'wt-a', 'go-a', true);
  await openWindow(app);
  await app.locator(`.tab[data-tab="${agent.id}"]`).click();
  const head = app.locator(`.chat[data-session="${agent.id}"] .empty .ehead`);
  show(agent.cwd, 'go-a', TRUST.replace('/work/repo', agent.cwd));
  await expect(head.locator('h3')).toHaveText('wt-a asks you something first', { timeout: 8000 });
  await both(app, 'folder-trust-chat');
  await icon(app, 'right', 'Decisions').click();
  const item = sidebar(app, 'right').locator('.dc-item');
  await expect(item).toHaveCount(1);
  await expect(item.locator('[data-act="trust"]')).toHaveText('Yes, I trust this folder');
  await expect(item.locator('[data-act="deny"]')).toHaveText('No, exit');
  await both(app, 'folder-trust-card');
  await both(app, 'folder-trust-card-only', item);
});

// Sweep part 3 (views): Night tidy card, Context widget, Room view, Home group.
test('night tidy: the card in Decisions', { tag: '@shots' }, async ({ app, core }) => {
  await tidyCard(app, core);
  await openWindow(app, {}, core);
  await icon(app, 'right', 'Decisions').click();
  const tidy = app.locator('aside.sbar[data-side="right"] [data-night-tidy]');
  await expect(tidy).toContainText('3 of 5 lines checked');
  await both(app, 'night-tidy-card');
});

chatTest('context widget: the counts and the breakdown', { tag: '@shots' }, async ({ page: app, chatCore }) => {
  const s = chatCore.chat('context');
  const rows = [
    { label: 'System prompt', tokens: 4500, pct: 0.4 },
    { label: 'Messages', tokens: 232_500, pct: 23.2 },
    { label: 'Free space', tokens: 711_300, pct: 71.1 },
  ];
  const f = await contextFake(app, { used: 255_700, window: 1_000_000, model: 'claude-fable-5-2' }, { at: Date.UTC(2026, 10, 23, 2, 22), rows });
  await openChat(app, s.id);
  f.state(s.id, (x) => ({ state: 'running', pending: [], attention: { ...x.attention, working: false, waiting: false, stale: false } }));
  const w = await addContext(app);
  await expect(w.locator('.ctxw-n')).toHaveText('255.7K / 1M');
  await both(app, 'context-widget');
  await w.getByRole('button', { name: 'Show breakdown' }).click();
  await expect(w.locator('.ctxw-rows li')).toHaveCount(3);
  await both(app, 'context-widget-breakdown');
});

test('room view: a project room with a thread and a question for you', { tag: '@shots' }, async ({ app, core }) => {
  const { worker, rev } = await room(core);
  roomAs(core, worker, 'send', '--to', rev.id, '--thread', 'review', 'please check the storage path');
  roomAs(core, rev, 'send', '--to', worker.id, '--thread', 'review', 'links are followed, add a test');
  roomAs(core, worker, 'ask', '--to', 'person', '--thread', 'q', 'which one?');
  await openWindow(app, {}, core);
  await app.locator('[data-room-tab]').click();
  await expect(app.locator('.room-thread[data-thread="q"] .room-state')).toHaveText('Needs you');
  await both(app, 'room-view');
});

test('home group: Assistants in the tree, the lead first, the rest unfolded', { tag: '@shots' }, async ({ app, core }) => {
  core.shell(core.project('nunchiro'), 'alpha');
  mates(core, [
    { id: 'mate-inbox', name: 'Inbox' },
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'mate-res', name: 'Researcher' },
  ]);
  const home = path.join(core.home, 'team', 'home');
  fs.mkdirSync(home, { recursive: true });
  core.shell(fs.realpathSync(home), 'notes');
  await openWindow(app, {}, core);
  const group = app.locator('.tree .home-grp');
  await group.locator('.home-rest .row').click();
  await expect(group.locator('.home-mate')).toHaveCount(3);
  await both(app, 'home-group');
});

// Sweep part 5 (dialogs B): setup script, projects by status, full question, push, rename project, move to group, new group.
// The scenes are the specs' own (setup-scripts, board-queue, git-push, status-picker, project-menu, tree-groups).
test('setup script: the approval sheet from Decisions', { tag: '@shots' }, async ({ app, core }) => {
  const dir = setupRepo(core, { 'orca.yaml': 'scripts:\n  setup: |\n    echo from-repo > ran.txt\n' });
  core.shell(dir, 'alpha');
  stripOnTop(core);
  await openWindow(app);
  const made = core.cli('worktree', 'create', '--project', dir, '--branch', 'feature');
  const wt = (made.worktrees as { branch: string; path: string }[]).find((w) => w.branch === 'feature')!.path;
  await expect(app.locator('#waiting-strip .qcard[data-kind="owner"]').filter({ hasText: 'approve the setup script of worktree' })).toBeVisible({ timeout: 10_000 });
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Decisions' }).click();
  await app.locator(`[data-widget-body="decisions"] [data-setup="${wt}"]`).getByRole('button', { name: 'Review' }).click();
  const sheet = app.getByRole('dialog', { name: /^Approve the setup script of / });
  await expect(sheet.locator('[data-field="script"]')).toHaveText('echo from-repo > ran.txt');
  await both(app, 'dialog-setup-script');
});

test('board: the full question of a flagged card', { tag: '@shots' }, async ({ app, core }) => {
  stripOnTop(core, { below: true });
  decisionBoard(core);
  core.shell(core.project('gamma'), 'gamma shell');
  await openWindow(app);
  boardCards(core, [boardFlag('long', (HANGUL + ' ').repeat(2000).slice(0, 26800))]);
  const c = stripCard(app, 'integration:roadmap:long@1');
  await expect(c).toBeVisible();
  await c.click();
  await c.getByRole('button', { name: 'Full text' }).click();
  await expect(app.getByRole('dialog', { name: 'roadmap: full question' })).toBeVisible();
  await both(app, 'dialog-full-question');
});

test('git push: the confirm strip in the Diff dock', { tag: '@shots' }, async ({ app, core }) => {
  pushScene(core, 3);
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true }).click();
  const dock = app.getByRole('complementary', { name: 'Diff' });
  await dock.getByRole('button', { name: 'Push', exact: true }).click();
  await expect(dock.getByRole('alertdialog', { name: 'Push' })).toContainText('Push 3 commits to origin/fix-login?');
  await both(app, 'dialog-push');
});

test('tree dialogs: projects by status, rename project, move to group, new group', { tag: '@shots' }, async ({ app, core }) => {
  const [w, quiet, other] = ['waiting', 'quiet', 'other'].map((n) => core.project(n));
  core.agent(w, 'w1', 'go');
  core.shell(quiet, 's1');
  core.shell(other, 's2');
  treeSeed(core, { op: 'group_create', name: 'Web', project: w }, { op: 'group_create', name: 'Core', project: other });
  addedBeta(core);
  await openWindow(app);
  fs.writeFileSync(path.join(w, 'go'), '');
  await expect(app.locator('.pgrp[data-group="Web"]')).toHaveAttribute('data-urgency', 'waiting', { timeout: 5000 });
  await app.mouse.move(900, 400);
  await app.keyboard.press('Control+Space');
  await app.keyboard.press('KeyJ');
  const picker = app.getByRole('dialog', { name: 'Projects by status' });
  await expect(picker.getByRole('option').first()).toContainText('waiting');
  await both(app, 'dialog-projects-by-status');
  await app.keyboard.press('Escape');
  await expect(picker).toHaveCount(0);

  const beta = app.locator('.grp[data-project="beta"] .head .n');
  await beta.click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).locator('[data-command="project.rename"]').click();
  const rename = app.getByRole('dialog', { name: 'Rename project' });
  await expect(rename.getByRole('textbox', { name: 'Project name' })).toHaveValue('beta');
  await both(app, 'dialog-rename-project');
  await app.keyboard.press('Escape');
  await expect(rename).toHaveCount(0);

  await app.locator('.grp[data-project="quiet"] .head .n').click(); // the palette's group commands act on a session's project
  await runCommand(app, 'Move to group');
  await expect(app.locator('.tpick input')).toBeFocused();
  await both(app, 'dialog-move-to-group');
  await app.keyboard.press('Escape');
  await runCommand(app, 'New group');
  await expect(app.locator('.gname input')).toBeFocused();
  await app.locator('.gname input').fill('Docs');
  await both(app, 'dialog-new-group');
  await app.keyboard.press('Escape');
});

// Sweep part 4 (dialogs A): Stop, running sessions, decision peek, usage, done popover, image viewer, Go to file, knock.
test('stop: a running agent asks before it stops', { tag: '@shots' }, async ({ app, core }) => {
  const agent = core.agent(core.project('demo'), 'agent', 'never').id;
  await openWindow(app);
  await app.locator(`.tab[data-tab="${agent}"]`).click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Stop this session' }).click();
  await expect(app.getByRole('alertdialog', { name: 'Stop agent?' })).toBeVisible();
  await both(app, 'dialog-stop');
});

test('running sessions: removing a worktree with a live agent', { tag: '@shots' }, async ({ app, core }) => {
  const p = wtRepo(core);
  core.shell(p, 'main-shell');
  core.agent(p, 'live agent', 'go', true);
  await openWindow(app);
  const g = app.locator('.grp[data-project="repo"]');
  await expect(g.getByRole('button', { name: 'Actions for live agent' })).toHaveCount(1);
  await g.locator('.row.wt2:not([data-menu="treerow"])').filter({ hasText: 'live agent' }).focus();
  await app.keyboard.press('Backspace');
  const sheet = app.getByRole('alertdialog', { name: 'live agent has running sessions' });
  await expect(sheet.getByRole('listitem')).toHaveText(['live agent']);
  await both(app, 'dialog-running-sessions');
});

test('decision peek: what, why, allow and deny', { tag: '@shots' }, async ({ app, core }) => {
  fakes(core);
  const a = core.agent(decisionRepo(core, 'repo'), 'wt-a', 'go-a', true);
  await openWindow(app);
  show(a.cwd, 'go-a', PERMISSION('touch out-a'));
  const line = app.locator(`.q[data-line="${a.id}"]`);
  await expect(line).toBeVisible({ timeout: 8000 });
  await line.locator('[data-act="peek"]').click();
  await expect(app.locator('.peek code')).toContainText('touch out-a');
  await both(app, 'decision-peek');
});

test('usage popover: Claude limits', { tag: '@shots' }, async ({ app, core }) => {
  usageRecord(core, 30);
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app);
  await app.locator('footer.status button.usg').click();
  await expect(app.getByRole('dialog', { name: 'Usage' }).locator('[data-usage-row="claude:own"]')).toBeVisible();
  await both(app, 'usage-popover');
});

test('done popover: the sessions finished today', { tag: '@shots' }, async ({ app, core }) => {
  const dir = core.project('demo');
  core.shell(dir, 'keep');
  await doneEnded(core, dir, 'today-1', 'today-2');
  await openWindow(app);
  const bars = app.locator('.grp[data-project="demo"] > .row.head button.dbar');
  await expect(bars).toHaveAttribute('data-done-bars', '2');
  await bars.click();
  await expect(app.getByRole('dialog', { name: 'demo · 2 finished' }).locator('[data-done-item]')).toHaveCount(2);
  await both(app, 'done-popover');
});

chatTest('image viewer: an inline image at full size', { tag: '@shots' }, async ({ page: app, chatCore }) => {
  const s = chatCore.chat();
  const user = (text: string, source: unknown) => ({ type: 'user', uuid: crypto.randomUUID(), message: { role: 'user', content: [{ type: 'text', text }, { type: 'image', source }] } });
  append(s.file, user('inline', { type: 'base64', media_type: 'image/png', data: ONE_PNG.toString('base64') }), rec.assistant('ok'));
  await openChat(app, s.id);
  await app.getByRole('button', { name: 'Open image png image' }).first().click();
  await expect(app.getByRole('dialog', { name: 'Image png image' })).toBeVisible();
  await both(app, 'image-viewer');
});

test('go to file: Cmd+P finds by name', { tag: '@shots' }, async ({ app, core }) => {
  quickSetup(core);
  await openWindow(app, {}, core);
  await app.keyboard.press('Meta+KeyP');
  const finder = app.getByRole('dialog', { name: 'Go to file' });
  await finder.getByRole('combobox').fill('tree');
  await expect(finder.getByRole('option')).toHaveCount(4);
  await both(app, 'dialog-go-to-file');
});

test('knock popover: a message from Ada waiting', { tag: '@shots' }, async ({ app, core }) => {
  const { w, lead, worker } = await knockSetup(app, core);
  w.edit = (s) => {
    if (s.id === lead.id) s.teammate = 'ada';
    if (s.id !== worker.id) return;
    s.send_queue = [knockRow('k1', lead.id, 'Run the full test suite and report failures before you touch the parser again.')];
    s.send_waits = { k1: 'typing' };
  };
  await knockApply(app, w, '.knocks .knock');
  await app.locator('.knocks .knock').first().click();
  await expect(app.locator('.kpop .kpop-b')).toHaveText(/^Run the full test suite/);
  await both(app, 'knock-popover');
});
