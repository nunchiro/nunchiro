// The Board names an agent with the tabs' provider logo and marks a live state with the tree row's StatusMark, in every view;
// and a card's detail reads as a briefing.
// Real core: a fake Claude, a fake Codex and a shell; `overlay` only fakes attachment states and a subagents reply.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { type Core, expect, REPO, test } from './fixtures';
import { cardOf, openBoard, overlay, seed } from './fixtures/board/coord';

type Card = { id: string; attachments?: { state: string | null }[] };
const STATES: Record<string, string> = { a: 'working', b: 'needs_decision' };

async function populate(app: Page, core: Parameters<typeof seed>[0]) {
  const p = core.project('demo');
  const claude = core.agent(p, 'claude-one', 'never');
  // The fake that answers the core's hook question before a Codex start.
  fs.writeFileSync(path.join(core.home, 'bin/codex'), fs.readFileSync(path.join(REPO, 'crates/nunchiro-core/tests/fixtures/claude-mode')), { mode: 0o700 });
  const codex = core.cli('session', 'start', '--kind', 'codex', '--project', p, '--label', 'codex-one').session as { id: string };
  core.shell(p, 'shell-one');
  // A session attached to a task card has no card of its own: these two do.
  const free = core.agent(p, 'claude-free', 'never');
  core.cli('session', 'start', '--kind', 'codex', '--project', p, '--label', 'codex-free');
  seed(core, [
    { id: 'a', title: 'Claude task', column: 'working', attachments: [{ session_id: claude.id, role: 'build' }] },
    { id: 'b', title: 'Codex task', column: 'needs-decision', attachments: [{ session_id: codex.id, role: 'qa' }] },
    { id: 'c', title: 'Shipped task', column: 'done' },
    { id: 'd', title: 'Broken task', column: 'done', receipt: { sha: 'abc1234def', command: 'make check', result: 'failed: 2 tests' } },
  ]);
  await overlay(app, {
    board: (b) => ({ ...b, cards: (b.cards as Card[]).map((c) => (STATES[c.id] ? { ...c, attachments: c.attachments?.map((x) => ({ ...x, state: STATES[c.id] })) } : c)) }),
    ops: { subagents: (r) => ({ kids: r.id === free.id ? [{ id: 'k1', label: 'scout', state: 'working' }] : [] }) },
  });
}

const logo = (kind: string) => `.blogo[data-kind="${kind}"] ${kind === 'shell' ? 'svg' : kind === 'claude' ? '.agent-logo.claude' : '.agent-logo'}`;

// The tree row's own drawings (tree/RowIcon.tsx), by the first path: a mark of another set with the same name does not pass.
const PATH = {
  need: 'M8 2.1 13 4v3.8c0 3.2-2.1 5.3-5 6.2-2.9-.9-5-3-5-6.2V4l5-1.9z', // shield
  fail: 'M5.7 5.7l4.6 4.6M10.3 5.7l-4.6 4.6', // x in a circle
  work: 'M8.8 2.4 13.6 7.2 11 9.8 6.2 5l2.6-2.6z', // mallet
  done: 'M3.5 8.5 6.6 11.5 12.8 4.8', // check
  idle: 'M9.6 12.2A5.2 5.2 0 0 1 6.2 3.4a5.4 5.4 0 1 0 3.4 8.8Z', // crescent
};
const mark = (state: string) => `svg.smark[data-mark="${state}"]:has(> path[d="${PATH[state as keyof typeof PATH]}"])`;

/** No drawing of the older set (hand, spinning arc, dashed ring) and nothing that moves. */
async function noOldMarks(board: Locator) {
  await expect.soft(board.locator('[data-icon="hand"], [data-icon="work"], [data-icon="fail"], [data-icon="done"], [data-icon="idle"], [data-icon="rest"], .arc')).toHaveCount(0);
  const moving = await board.locator('.bdot svg, .bcol-ic svg, .bra svg').evaluateAll((els) => els.flatMap((e) => e.getAnimations({ subtree: true })).length);
  expect.soft(moving, 'marks that move').toBe(0);
}

test('board_icons_columns: cards name the provider with its logo and mark states with StatusMark', async ({ app, core }) => {
  await populate(app, core);
  const board = await openBoard(app, core);
  const session = (title: string) => board.locator('.bcard[data-source="session"]').filter({ has: app.locator('.btt', { hasText: title }) });
  await expect.soft(session('claude-free').locator(`.btop ${logo('claude')}`)).toHaveCount(1);
  await expect.soft(session('codex-free').locator(`.btop ${logo('codex')}`)).toHaveCount(1);
  await expect.soft(session('shell-one').locator(`.btop ${logo('shell')}`)).toHaveCount(1);
  await expect.soft(cardOf(app, 'Claude task').locator(`.btop ${logo('claude')}`)).toHaveCount(1);
  await expect.soft(cardOf(app, 'Codex task').locator(`.btop ${logo('codex')}`)).toHaveCount(1);
  await expect.soft(cardOf(app, 'Claude task').locator(`.btop .bdot ${mark('work')}`)).toBeVisible();
  await expect.soft(cardOf(app, 'Claude task').locator(`.bra ${mark('work')}`)).toHaveCount(1);
  await expect.soft(cardOf(app, 'Codex task').locator(`.bra ${mark('need')}`)).toHaveCount(1);
  await expect.soft(cardOf(app, 'Shipped task').locator(`.btop .bdot ${mark('done')}`)).toBeVisible();
  for (const [col, icon] of [['working', 'work'], ['needs_decision', 'need'], ['done', 'done']]) {
    await expect.soft(board.locator(`.bch [data-col-icon="${col}"] ${mark(icon)}`)).toHaveCount(1);
  }
  await expect.soft(cardOf(app, 'Broken task').locator(`.btop .bdot ${mark('fail')}`)).toBeVisible();
  await noOldMarks(board);
  // Claude keeps its own colour, and the logo sits on the label's line.
  const you = await board.evaluate((el) => {
    const probe = el.appendChild(document.createElement('i'));
    probe.style.color = 'var(--you)';
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  });
  await expect.soft(cardOf(app, 'Claude task').locator('.btop .agent-logo.claude')).toHaveCSS('color', you);
  const [pic, label] = await Promise.all(['.blogo', '.bagent'].map((s) => cardOf(app, 'Claude task').locator(`.btop ${s}`).boundingBox()));
  expect(Math.abs(pic!.y + pic!.height / 2 - (label!.y + label!.height / 2))).toBeLessThanOrEqual(1.5);
});

test('board_icons_watch: watch cards, subagent rows and the detail show the same marks and logos', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  await populate(app, core);
  const board = await openBoard(app, core);
  const card = (title: string) => board.locator('.wcard').filter({ has: app.locator('.wtt', { hasText: title }) });
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemcheckbox', { name: /idle/i }).click();
  await app.keyboard.press('Escape');
  await expect.soft(card('claude-free').locator(`.wmeta ${logo('claude')}`)).toHaveCount(1);
  await expect.soft(card('codex-free').locator(`.wmeta ${logo('codex')}`)).toHaveCount(1);
  await expect.soft(card('claude-free').locator(`.wt .bdot ${mark('idle')}`)).toBeVisible();
  await expect.soft(card('Claude task').locator(`.wmeta ${logo('claude')}`)).toHaveCount(1);
  await expect.soft(card('Claude task').locator(`.wt .bdot ${mark('work')}`)).toBeVisible();
  await expect.soft(card('Shipped task').locator(`.wt .bdot ${mark('done')}`)).toBeVisible();
  for (const [bucket, icon] of [['attention', 'need'], ['working', 'work'], ['done', 'done'], ['idle', 'idle']]) {
    await expect.soft(board.locator(`.wch[data-bucket="${bucket}"] ${mark(icon)}`)).toHaveCount(1);
  }
  await expect.soft(card('Codex task').locator(`.wt .bdot ${mark('need')}`)).toBeVisible();
  await expect.soft(card('Broken task').locator(`.wt .bdot ${mark('fail')}`)).toBeVisible();
  const cell = board.locator('.wcell').filter({ has: app.locator('.wtt', { hasText: 'claude-free' }) });
  await cell.locator('.wsub').click();
  await expect.soft(cell.locator(`.wkid ${logo('claude')}`)).toHaveCount(1);
  await expect.soft(cell.locator(`.wkid .bdot ${mark('work')}`)).toBeVisible();
  await card('claude-free').click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  await expect.soft(detail.locator(`.wd-agent ${logo('claude')}`)).toHaveCount(1);
  await expect.soft(detail.locator(`.wd-ribbon ${logo('claude')}`)).toBeVisible();
  await expect.soft(detail.locator(`.wd-badge ${mark('idle')}`)).toBeVisible();
  await noOldMarks(board);
});

test("board_watch_title_flush: a watch card's title row starts where its other lines start, not at the sidebar's 20 px `.wt` indent", async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  core.shell(core.project('demo'), 'lead');
  seed(core, [
    { id: 'a', title: 'Shipped task', column: 'done' },
    { id: 'b', title: 'Planned task', column: 'todo' },
  ]);
  const board = await openBoard(app, core);
  for (const title of ['Shipped task', 'Planned task']) {
    const card = board.locator('.wcard').filter({ hasText: title });
    const [lead, meta] = await Promise.all(['.wt > :first-child', '.wmeta'].map((x) => card.locator(x).boundingBox()));
    expect.soft(Math.abs(lead!.x - meta!.x), `${title}: px between the title row and the line under it`).toBeLessThanOrEqual(1);
  }
});

test('board_icons_list: the one-line list shows the logo and the same mark', async ({ app, core }) => {
  await populate(app, core);
  const zone = await (await openBoard(app, core)).getAttribute('data-zone');
  await app.evaluate((z) => localStorage.setItem(`nunchiro.board.view.${z}`, JSON.stringify({ mode: 'columns', density: 'list', filters: { you: false } })), zone);
  await app.reload();
  await app.mouse.move(2, 2);
  const row = (title: string) => app.locator('.board .bli').filter({ hasText: title });
  await expect.soft(row('Claude task').locator(logo('claude'))).toHaveCount(1);
  await expect.soft(row('Codex task').locator(logo('codex'))).toHaveCount(1);
  await expect.soft(row('codex-free').locator(logo('codex'))).toHaveCount(1);
  await expect.soft(row('Claude task').locator(`.bdot ${mark('work')}`)).toBeVisible();
});

test('board_icons_one_agent: with more than one agent attached, the card and its detail show the same one, in every view', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const p = core.project('demo');
  // The sessions list has Claude first; the cards name Codex first.
  const claude = core.agent(p, 'claude-one', 'never');
  fs.writeFileSync(path.join(core.home, 'bin/codex'), fs.readFileSync(path.join(REPO, 'crates/nunchiro-core/tests/fixtures/claude-mode')), { mode: 0o700 });
  const codex = core.cli('session', 'start', '--kind', 'codex', '--project', p, '--label', 'codex-one').session as { id: string };
  const both = [{ session_id: codex.id, role: 'build' }, { session_id: claude.id, role: 'qa' }];
  const gone = { session_id: 'gone', role: 'build' };
  seed(core, [
    { id: 'a', title: 'Two agents', column: 'done', attachments: both },
    { id: 'b', title: 'First one closed', column: 'done', attachments: [gone, ...both] },
    { id: 'c', title: 'Closed worker', column: 'done', attachments: [gone, ...both] },
  ]);
  // A Work Item whose first worker's session is closed.
  const item = { source: 'item', item_status: 'done', is_code_item: true, session_id: 'gone', workers: [{ root: 'gone', current: 'gone', label: null, role: 'build', attempts: 1, state: 'missing' }] };
  await overlay(app, { board: (b) => ({ ...b, cards: (b.cards as Card[]).map((c) => (c.id === 'c' ? { ...c, ...item } : c)) }) });
  const board = await openBoard(app, core);
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  const same = async (card: Locator, what: string) => {
    await expect.soft(card.locator('.blogo'), `${what}: the card`).toHaveAttribute('data-kind', 'codex');
    await card.locator('.btt, .wtt').click(); // a click on a chip would open its session
    await expect.soft(detail.locator('.wd-ribbon .blogo'), `${what}: the detail's line`).toHaveAttribute('data-kind', 'codex');
    await expect.soft(detail.locator('.wd-agent'), `${what}: the detail's agent`).toContainText('codex-one · codex · build');
    await detail.getByRole('button', { name: 'Close', exact: true }).click();
    await expect(detail).toHaveCount(0);
  };
  const titles = ['Two agents', 'First one closed', 'Closed worker'];
  for (const title of titles) await same(board.locator('.wcard').filter({ hasText: title }), `watch, ${title}`);
  await app.evaluate((z) => localStorage.setItem(`nunchiro.board.view.${z}`, JSON.stringify({ mode: 'columns', filters: { you: false } })), await board.getAttribute('data-zone'));
  await app.reload();
  await app.mouse.move(2, 2);
  for (const title of titles) {
    const card = cardOf(app, title);
    await expect.soft(card.locator('.bagent'), `columns, ${title}: the name beside the logo`).toHaveText('codex-one');
    await same(card, `columns, ${title}`);
  }
});

/** The manual card's note, as the coordinator's CLI writes it. */
function note(core: Core, id: string, text: string) {
  const file = path.join(core.home, 'board.json');
  const board = JSON.parse(fs.readFileSync(file, 'utf8'));
  board.manual.find((c: { id: string }) => c.id === id).note = text;
  fs.writeFileSync(file, JSON.stringify(board));
}

const NOTE = 'Three fixes: 1. Start takes `--no-mcp`. 2. `nunchiro browser open 2. x` works. 3. Docs say **so**.\n\nChecked by hand:\n- the tree\n• the Board\n\nNothing else changed,\nand no file moved. <b>raw</b>';

test('board_detail_briefing: one state, one folder name, the proof, then what was done as lists and code; names and paths in a fold', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const p = core.project('demo');
  const gone = core.shell(p, 'builder', '/bin/sh', '-c', 'exit 0');
  seed(core, [{ id: 'd1', title: 'Ship it', column: 'done', moved: 365, attachments: [{ session_id: gone.id, role: 'build' }] }]);
  note(core, 'd1', NOTE);
  const board = await openBoard(app, core);
  await board.locator('.wcard').filter({ hasText: 'Ship it' }).click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  const row = (name: string) => detail.locator('.wdr').filter({ has: app.locator('.wdk', { hasText: new RegExp(`^${name}$`) }) });
  // The state once, though the column and the ended agent both say it.
  await expect.soft(row('Status').locator('.wdv')).toHaveText('Done');
  await expect.soft(detail.locator(`.wd-badge ${mark('done')}`)).toBeVisible();
  await expect.soft(row('Duration')).toContainText('6h');
  await expect.soft(detail.locator('.wd-proof')).toHaveText('No commit or pull request yet');
  const done = row('What was done');
  await expect.soft(done.locator('ol > li')).toHaveText(['1. Start takes --no-mcp.', '2. nunchiro browser open 2. x works.', '3. Docs say so.']);
  await expect.soft(done.locator('ul > li')).toHaveText(['the tree', 'the Board']);
  await expect.soft(done.locator('p')).toHaveText(['Three fixes:', 'Checked by hand:', 'Nothing else changed, and no file moved. <b>raw</b>']);
  await expect.soft(done.locator('code')).toHaveText(['--no-mcp', 'nunchiro browser open 2. x']);
  await expect.soft(done.locator('b')).toHaveCount(0); // the note is text, never markup
  // The fold keeps every name and the whole path, once.
  const fold = detail.locator('.wd-runtime');
  await expect.soft(row('Agent')).toBeHidden();
  await fold.locator('summary').click({ timeout: 5000 });
  await expect.soft(row('Agent')).toContainText('builder · shell · build');
  await expect.soft(row('Worktree')).toBeVisible();
  expect.soft((await fold.innerText()).split('/demo').length - 1, 'the path, said once').toBe(1);
  // Nothing is cut or pushed sideways at the panel's narrow default width.
  expect(await detail.locator('.wdb').first().evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
});

test('board_detail_briefing_worktree: a worktree with its own name shows beside the project in the fold; this Mac is not named', async ({ app, core }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
  const demo = core.project('demo');
  const shell = core.shell(core.project('demo-fix'), 'builder');
  seed(core, [{ id: 'd1', title: 'Ship it', column: 'done', attachments: [{ session_id: shell.id, role: 'build' }] }]);
  await overlay(app, { board: (b) => ({ ...b, cards: (b.cards as Card[]).map((c) => (c.id === 'd1' ? { ...c, project: demo } : c)) }) });
  const board = await openBoard(app, core);
  await board.locator('.wcard').filter({ hasText: 'Ship it' }).click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  const fold = detail.locator('.wd-runtime');
  await fold.locator('summary').click();
  const row = (name: string) => fold.locator('.wdr').filter({ has: app.locator('.wdk', { hasText: new RegExp(`^${name}$`) }) });
  await expect(row('Worktree')).toContainText('/demo-fix');
  await expect(row('Project')).toContainText(/\/demo$/);
  await expect(detail.locator('.wd-ribbon [data-fact="machine"]')).toHaveCount(0); // this Mac is not named
  await expect(detail.locator('.wd-badge')).toHaveText('Done · idle'); // the agent still runs: two facts
});
