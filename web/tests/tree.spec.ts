import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { boxes, expect, openWindow, test, unmoved, type Core, stripOnTop } from './fixtures';
import { arrive, openQuiet } from './tree-seed';

test.beforeEach(({ core }) => stripOnTop(core, { below: true })); // D5b: the default window has no AGENTS rows; ticket 180: strip under the composer (needs 107)

/** The default fake leaves its dialog on screen after an answer; this one clears it, so the item really resolves. */
const clearing = (core: Core) => {
  const file = path.join(core.home, 'bin/claude');
  fs.writeFileSync(file, fs.readFileSync(file, 'utf8').replace("printf 'answered %s", "printf '\\033[2J\\033[Hanswered %s"), { mode: 0o700 });
};
/** Answers the fake agent's dialog: option 1, then Enter. */
const answerAgent = (core: Core, id: string) => core.cli('session', 'send-keys', id, '1', 'enter') // lane w102: send-text waits out a start question;
const grpOf = (app: import('@playwright/test').Page, name: string) => app.locator(`.grp[data-project="${name}"]`);
/** The rows of a project that wear the needs-you mark: the sidebar says an ask on the row, with no line under it. */
const asks = (grp: import('@playwright/test').Locator) => grp.locator('button.row.wt2[data-mark="need"]');
/** The head row's your-turn count (ticket 388: the orange strip colour's `data-n`), or 0 when it shows none. One read: an
 *  element counted and then read separately can vanish in between, and textContent() then waits forever (V1A-46). */
const headWaiting = (grp: import('@playwright/test').Locator) =>
  grp.locator('.head').first().evaluate((h) => Number(h.querySelector(':scope > .hbars > .hb[data-tone="need"]')?.getAttribute('data-n') ?? 0));
/** needs-decision board.toml with one file source, as in board-queue.spec. */
function boardCard(core: Core, project: string) {
  const toml = `version = 1
[[columns]]
id = 'ask'
title = 'Needs decision'
needs_decision = true
states = ['needs_decision']
[sources]
version = 1
[[sources.entries]]
name = 'roadmap'
kind = 'file'
path = ${JSON.stringify(path.join(core.home, 'cards.json'))}
`;
  fs.writeFileSync(path.join(core.home, 'board.toml'), toml);
  const write = (cards: object[]) => {
    const tmp = path.join(core.home, 'cards.tmp');
    fs.writeFileSync(tmp, JSON.stringify({ cards }));
    fs.renameSync(tmp, path.join(core.home, 'cards.json'));
  };
  write([]);
  return () => write([{ id: 'c1', title: 'Card c1', updated_at: 1, project, needs_decision: { question: 'Ship it?' } }]);
}
// An expanded project draws its Lead, its bots and its worktrees. An ordinary session of the main folder is a tab, so the
// specs below that are about a session's row start it in a worktree.
test('tree C: a project with one ordinary session shows its head row alone; the session is a tab', async ({ app, core }) => {
  core.shell(core.project('nunchiro'), 'shell');
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  const grp = grpOf(app, 'nunchiro');
  await expect(grp.locator('.head')).toBeVisible();
  await expect(grp.locator('.q')).toHaveCount(0);
  await expect(grp.locator('.more')).toHaveCount(0);
  await expect(grp.locator('.row')).toHaveCount(1);
  await expect(app.locator('.tab').filter({ hasText: 'shell' })).toHaveCount(1);
  await expect(grp).not.toContainText('+N');
});

test('tree C: one waiting item marks its row and no +N', async ({ app, core }) => {
  const p = core.project('nunchiro');
  core.agent(p, 'agent-a', 'go-a', true);
  await openWindow(app);
  const grp = grpOf(app, 'nunchiro');
  await expect(asks(grp)).toHaveCount(0);
  arrive(p, 'go-a');
  await expect(asks(grp)).toHaveCount(1, { timeout: 5000 });
  await expect(grp.locator('.q, .more')).toHaveCount(0);
  await expect(app.locator('.tree')).not.toContainText('+', { useInnerText: true });
});

test('tree C: a collapsed project hides its worktree rows, shows a waiting session on its head alone', async ({ app, core }) => {
  const p = core.project('lumen');
  const git = (...args: string[]) => execFileSync('git', ['-C', p, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', ...args]);
  git('init', '-q');
  git('commit', '-q', '--allow-empty', '-m', 'init');
  const ui = core.agent(p, 'ui-02', 'go', true);
  core.cli('session', 'start', '--kind', 'shell', '--project', p, '--label', 'wt', '--worktree', '--', '/bin/cat'); // a worktree row to hide
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  const grp = app.locator('.grp[data-project="lumen"]');
  await expect(grp.locator(`.row.wt2:not([data-menu-session="${ui.id}"])`)).toHaveCount(1);
  await grp.getByRole('button', { name: 'Collapse lumen' }).click();
  await expect(grp.locator('.row.wt2')).toHaveCount(0);
  arrive(p, 'go');
  await expect(grp).toHaveAttribute('data-urgency', 'waiting');
  await expect(grp.locator('.head .r')).toHaveAttribute('aria-label', /1 waiting/);
  await expect(grp.locator('.head .chip')).toHaveText('new 1'); // the pointer is in the tree (needs 49)
  await app.mouse.move(900, 400);
  await app.locator('.cbox textarea').focus(); // the chevron kept focus in the tree (Chromium)
  await expect(grp.locator('.head .chip')).toHaveText('');
  await expect(grp.locator('.head')).toHaveAttribute('data-wash', 'need');
  await expect(grp.locator('.row.wt2')).toHaveCount(0); // folded: the head alone, with its bar and wash
  // Collapse is remembered by the window.
  await app.reload();
  await expect(app.locator('.grp[data-project="lumen"] .head .chev')).toHaveAttribute('aria-expanded', 'false');
  await expect(app.locator(`.grp[data-project="lumen"] .row.wt2:not([data-menu-session="${ui.id}"])`)).toHaveCount(0);
});

test('tree C: two projects, pointer on one while the other receives items: neither moves, arrivals wait as "new N"', async ({ app, core }) => {
  const a = core.project('alpha');
  const b = core.project('beta');
  core.agent(a, 'a1', 'go-1', true);
  core.agent(a, 'a2', 'go-2', true);
  core.agent(a, 'a3', 'go-3', true);
  core.shell(b, 'b1');
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  await expect(app.locator('.grp[data-project]')).toHaveCount(2);
  // Pointer rests on beta's head row, below alpha's slots.
  await app.locator('.grp[data-project="beta"] .head .n').hover();
  const before = await boxes(app);
  for (const t of ['go-1', 'go-2', 'go-3']) arrive(a, t);
  const alpha = app.locator('.grp[data-project="alpha"]');
  await expect(alpha).toHaveAttribute('data-urgency', 'waiting', { timeout: 5000 });
  await expect(alpha.locator('.head .chip')).toHaveText('new 3');
  // A brand-new project does not push rows in either.
  core.shell(core.project('gamma'), 'g1');
  await app.waitForTimeout(400);
  await expect(app.locator('.grp[data-project]')).toHaveCount(2);
  // The Needs you tray always reserves its slot, so neither the tray, the composer, nor any tree row moves.
  await expect.poll(async () => unmoved(before, await boxes(app)).sort(), { timeout: 3000 }).toEqual([]);
  // Leaving the sidebar releases the freeze.
  await app.mouse.move(900, 400);
  await expect(alpha.locator('.head .chip')).toHaveText('');
  await expect(asks(alpha)).toHaveCount(3);
  await expect(app.locator('.grp[data-project]')).toHaveCount(3);
});

test('tree C: keyboard focus freezes rows and chip the same way', async ({ app, core }) => {
  const a = core.project('alpha');
  core.agent(a, 'a1', 'go-1', true);
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  await app.locator('.grp[data-project="alpha"] .head .n').focus();
  await app.mouse.move(900, 400);
  arrive(a, 'go-1');
  const alpha = app.locator('.grp[data-project="alpha"]');
  await expect(alpha.locator('.head .chip')).toHaveText('new 1', { timeout: 5000 });
  await app.locator('.cbox textarea').focus();
  await expect(alpha.locator('.head .chip')).toHaveText('');
});

test('tree C: a worktree shows as its own row (rail and icon) whenever the project is open; the old fold row is gone', async ({ app, core }) => {
  const p = core.project('repo');
  const git = (...args: string[]) => execFileSync('git', ['-C', p, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', ...args]);
  git('init', '-q');
  git('commit', '-q', '--allow-empty', '-m', 'init');
  core.shell(p, 'main-shell');
  core.agent(p, 'wt-agent', 'go', true);
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  const grp = app.locator('.grp[data-project="repo"]');
  await expect(grp.getByRole('button', { name: /worktree 1/ })).toHaveCount(0);
  await expect(grp.locator('.row.wt2:not([data-menu="treerow"])')).toHaveCount(1); // the main folder's idle session has none
  await expect(grp.locator('.row.wt2:not([data-menu="treerow"]) .ic svg')).toHaveCount(0); // ticket 1041: an idle row is bare (owner 11-22)
  await grp.getByRole('button', { name: 'Collapse repo' }).click(); // a user-folded project hides its rows
  await expect(grp.locator('.row.wt2')).toHaveCount(0);
});

test('tree C: an item arriving while hovered changes no row and shows the new chip, then applies after leave', async ({ app, core }) => {
  const p = core.project('alpha');
  core.agent(p, 'a1', 'go-1', true);
  core.agent(p, 'a2', 'go-2', true);
  core.shell(core.project('beta'), 'b1');
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  const alpha = grpOf(app, 'alpha');
  await alpha.locator('.head .n').hover();
  const before = await boxes(app);
  arrive(p, 'go-1');
  await expect(alpha).toHaveAttribute('data-urgency', 'waiting', { timeout: 5000 });
  await expect(alpha.locator('.head .chip')).toHaveText('new 1');
  arrive(p, 'go-2');
  await expect(alpha.locator('.head .chip')).toHaveText('new 2');
  // The Needs you tray always reserves its slot, so neither the tray, the composer, nor any tree row moves.
  await expect.poll(async () => unmoved(before, await boxes(app)).sort(), { timeout: 3000 }).toEqual([]);
  await app.mouse.move(900, 400);
  await expect(alpha.locator('.head .chip')).toHaveText('');
  await expect(asks(alpha)).toHaveCount(2);
});

test('tree C: a worktree line that appears while hovered shows only after leave', async ({ app, core }) => {
  const p = core.project('repo');
  const git = (...args: string[]) => execFileSync('git', ['-C', p, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', ...args]);
  git('init', '-q');
  git('commit', '-q', '--allow-empty', '-m', 'init');
  core.shell(p, 'main-shell');
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  const grp = grpOf(app, 'repo');
  await grp.locator('.head .n').hover();
  core.agent(p, 'wt-agent', 'go', true);
  await app.waitForTimeout(500);
  await expect(grp.locator('.row.wt2:not([data-menu="treerow"])')).toHaveCount(0);
  await app.mouse.move(900, 400);
  await expect(grp.locator('.row.wt2:not([data-menu="treerow"])')).toHaveCount(1);
});

test('tree C: collapsed during a freeze, the head counts follow and the rows come back expanded after leave', async ({ app, core }) => {
  const p = core.project('alpha');
  core.agent(p, 'a1', 'go-1', true);
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  const alpha = grpOf(app, 'alpha');
  await alpha.getByRole('button', { name: 'Collapse alpha' }).click();
  arrive(p, 'go-1');
  await expect(alpha.locator('.head .r')).toHaveAttribute('aria-label', /1 waiting/, { timeout: 5000 });
  await expect(alpha.locator('.row.wt2')).toHaveCount(0);
  await expect(alpha).toHaveAttribute('data-urgency', 'waiting');
});

test('tree C: answering while hovered keeps the head count until the pointer leaves', async ({ app, core }) => {
  clearing(core);
  const p = core.project('alpha');
  const a = core.agent(p, 'a1', 'go-1', true);
  core.shell(core.project('beta'), 'b1');
  // V1A-46: the hover hold also ends after 5 s idle (Sidebar IDLE_MS), and the answer's Enter alone may wait 3 s (core
  // SETTLE): on a loaded host the real clock released the row before the checks below.
  await app.clock.install();
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  const alpha = grpOf(app, 'alpha');
  arrive(p, 'go-1');
  await expect(asks(alpha)).toHaveCount(1, { timeout: 5000 });
  // Paused before the hover arms the idle bound, 1 s ahead so a host stall cannot put the target in the past.
  await app.clock.pauseAt((await app.evaluate(() => Date.now())) + 1000);
  await alpha.locator('.head .n').hover();
  const before = await boxes(app);
  answerAgent(core, a.id);
  // TREEHEAD-FREEZE (tree4 r3, owner 2026-11-02): the live label has the new count at once, but the hovered head still draws the pill it drew
  // when the hover began, and the pill goes when the pointer leaves (below).
  await expect(alpha.locator('.head .r')).not.toHaveAttribute('aria-label', /1 waiting/, { timeout: 5000 });
  expect(await headWaiting(alpha)).toBe(1);
  // The Needs you tray always reserves its slot, so neither the tray, the composer, nor any tree row moves.
  await expect.poll(async () => unmoved(before, await boxes(app)).sort(), { timeout: 3000 }).toEqual([]);
  // V1A-50: with the clock paused nothing can end the hold but the pointer, so no leave has started yet.
  await expect(app.locator('aside.dock.l')).not.toHaveAttribute('data-leaving', 'true');
  await app.mouse.move(900, 400);
  await app.clock.resume(); // the 150 ms leave
  await expect(asks(alpha)).toHaveCount(0);
  await expect(alpha.locator('.row')).toHaveCount(2); // the head, and the answered session's row (idle now, it stays: needs 213)
  expect(await headWaiting(alpha)).toBe(0);
});

test('tree C: the head count matches the rows that ask; a board item counts on neither', async ({ app, core }) => {
  const p = core.project('alpha');
  for (const t of ['a', 'b', 'c']) core.agent(p, `agent-${t}`, `go-${t}`, true);
  const q = core.project('beta');
  core.shell(q, 'beta shell');
  const flag = boardCard(core, q);
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  const alpha = grpOf(app, 'alpha');
  const beta = grpOf(app, 'beta');
  expect(await headWaiting(alpha)).toBe(0);
  for (const t of ['a', 'b', 'c']) arrive(p, `go-${t}`);
  await expect(asks(alpha)).toHaveCount(3, { timeout: 5000 });
  await expect.poll(() => headWaiting(alpha)).toBe(3);
  // A board item is no waiting session: the head's bars count sessions only (ticket 388), and it draws no line.
  flag();
  await expect(app.locator('.tree .q')).toHaveCount(0);
  expect(await headWaiting(beta)).toBe(0);
});

test('tree C: the chip has an accessible name', async ({ app, core }) => {
  const p = core.project('alpha');
  core.agent(p, 'a1', 'go-1', true);
  core.agent(p, 'a2', 'go-2', true);
  await openWindow(app);
  const alpha = grpOf(app, 'alpha');
  arrive(p, 'go-1');
  await expect(asks(alpha)).toHaveCount(1, { timeout: 5000 });
  await alpha.getByRole('button', { name: /^a1, / }).focus();
  arrive(p, 'go-2');
  await expect(alpha.getByRole('status', { name: '1 new waiting item' })).toHaveText('new 1');
});

// A parked pointer, a lost window or a cancelled pointer must never leave the tree frozen (review r1 MUST).
const RELEASES: [string, (app: import('@playwright/test').Page) => Promise<void>][] = [
  ['window blur', (app) => app.evaluate(() => void window.dispatchEvent(new Event('blur')))],
  [
    'the page turning hidden',
    (app) =>
      app.evaluate(() => {
        Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => 'hidden' });
        document.dispatchEvent(new Event('visibilitychange'));
      }),
  ],
  ['pointercancel', (app) => app.evaluate(() => void document.querySelector('aside.dock.l')!.dispatchEvent(new PointerEvent('pointercancel', { bubbles: true })))],
  ['the pointer leaving the window', (app) => app.evaluate(() => void document.body.dispatchEvent(new PointerEvent('pointerout', { bubbles: true, relatedTarget: null })))],
];
for (const [name, release] of RELEASES) {
  test(`tree C: the freeze releases on ${name}`, async ({ app, core }) => {
    const p = core.project('alpha');
    core.agent(p, 'a1', 'go-1', true);
    core.shell(core.project('beta'), 'b1');
    openQuiet(core); // V2-9a: quiet projects start folded
    await openWindow(app);
    const alpha = grpOf(app, 'alpha');
    await grpOf(app, 'beta').locator('.head .n').hover();
    arrive(p, 'go-1');
    await expect(alpha.locator('.head .chip')).toHaveText('new 1', { timeout: 5000 });
    await release(app);
    await expect(alpha.locator('.head .chip')).toHaveText('');
    await expect(app.locator('aside.dock.l')).toHaveAttribute('data-held', 'false');
  });
}

test('tree C: a parked pointer releases after 5 s idle and a pointer move freezes again', async ({ app, core }) => {
  const p = core.project('alpha');
  core.agent(p, 'a1', 'go-1', true);
  core.agent(p, 'a2', 'go-2', true);
  core.shell(core.project('beta'), 'b1');
  await app.clock.install();
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  const alpha = grpOf(app, 'alpha');
  const head = grpOf(app, 'beta').locator('.head .n');
  await head.hover();
  arrive(p, 'go-1');
  await expect(alpha.locator('.head .chip')).toHaveText('new 1', { timeout: 5000 });
  await app.clock.fastForward(4000);
  await expect(alpha.locator('.head .chip')).toHaveText('new 1');
  await app.clock.fastForward(1500);
  await expect(alpha.locator('.head .chip')).toHaveText('');
  // The pointer moves again: frozen again, the next arrival waits.
  const at = (await head.boundingBox())!;
  await app.mouse.move(at.x + 5, at.y + 5);
  await app.mouse.move(at.x + 9, at.y + 6);
  arrive(p, 'go-2');
  await expect(alpha.locator('.head .chip')).toHaveText('new 1', { timeout: 5000 });
  await expect(app.locator('aside.dock.l')).toHaveAttribute('data-held', 'true');
});

test('tree C: the chip is one persistent live region: empty first, then holding the text', async ({ app, core }) => {
  const p = core.project('alpha');
  core.agent(p, 'a1', 'go-1', true);
  core.shell(core.project('beta'), 'b1');
  openQuiet(core); // V2-9a: quiet projects start folded
  await openWindow(app);
  const alpha = grpOf(app, 'alpha');
  const region = alpha.locator('.head [role="status"]');
  await expect(region).toHaveCount(1);
  await expect(region).toHaveText('');
  await expect(region).toHaveAttribute('aria-live', 'polite');
  const node = await region.elementHandle();
  await grpOf(app, 'beta').locator('.head .n').hover();
  arrive(p, 'go-1');
  await expect(region).toHaveText('new 1', { timeout: 5000 });
  expect(await node!.evaluate((e) => e.isConnected)).toBe(true); // the same element, not a new one
});
