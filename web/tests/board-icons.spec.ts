// The Board names an agent with the tabs' provider logo and marks a live state with the tree's RowIcon, in every view.
// Real core: a fake Claude, a fake Codex and a shell; `overlay` only fakes attachment states and a subagents reply.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, REPO, test } from './fixtures';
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
  ]);
  await overlay(app, {
    board: (b) => ({ ...b, cards: (b.cards as Card[]).map((c) => (STATES[c.id] ? { ...c, attachments: c.attachments?.map((x) => ({ ...x, state: STATES[c.id] })) } : c)) }),
    ops: { subagents: (r) => ({ kids: r.id === free.id ? [{ id: 'k1', label: 'scout', state: 'working' }] : [] }) },
  });
}

const logo = (kind: string) => `.blogo[data-kind="${kind}"] ${kind === 'shell' ? 'svg' : kind === 'claude' ? '.agent-logo.claude' : '.agent-logo'}`;

test('board_icons_columns: cards name the provider with its logo and mark states with RowIcon', async ({ app, core }) => {
  await populate(app, core);
  const board = await openBoard(app, core);
  const session = (title: string) => board.locator('.bcard[data-source="session"]').filter({ has: app.locator('.btt', { hasText: title }) });
  await expect.soft(session('claude-free').locator(`.btop ${logo('claude')}`)).toHaveCount(1);
  await expect.soft(session('codex-free').locator(`.btop ${logo('codex')}`)).toHaveCount(1);
  await expect.soft(session('shell-one').locator(`.btop ${logo('shell')}`)).toHaveCount(1);
  await expect.soft(cardOf(app, 'Claude task').locator(`.btop ${logo('claude')}`)).toHaveCount(1);
  await expect.soft(cardOf(app, 'Codex task').locator(`.btop ${logo('codex')}`)).toHaveCount(1);
  await expect.soft(cardOf(app, 'Claude task').locator('.btop .bdot svg[data-icon="work"]')).toBeVisible();
  await expect.soft(cardOf(app, 'Claude task').locator('.bra svg[data-icon="work"]')).toHaveCount(1);
  await expect.soft(cardOf(app, 'Codex task').locator('.bra svg[data-icon="hand"]')).toHaveCount(1);
  await expect.soft(cardOf(app, 'Shipped task').locator('.btop .bdot svg[data-icon="done"]')).toBeVisible();
  for (const [col, icon] of [['working', 'work'], ['needs_decision', 'hand'], ['done', 'done']]) {
    await expect.soft(board.locator(`.bch [data-col-icon="${col}"] svg[data-icon="${icon}"]`)).toHaveCount(1);
  }
  // Claude keeps its own colour, and the logo sits on the label's line.
  const you = await board.evaluate((el) => {
    const probe = el.appendChild(document.createElement('i'));
    probe.style.color = 'var(--you)';
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  });
  await expect.soft(cardOf(app, 'Claude task').locator('.btop .agent-logo.claude')).toHaveCSS('color', you);
  const [mark, label] = await Promise.all(['.blogo', '.bagent'].map((s) => cardOf(app, 'Claude task').locator(`.btop ${s}`).boundingBox()));
  expect(Math.abs(mark!.y + mark!.height / 2 - (label!.y + label!.height / 2))).toBeLessThanOrEqual(1.5);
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
  await expect.soft(card('claude-free').locator('.wt .bdot svg[data-icon="idle"]')).toBeVisible();
  await expect.soft(card('Claude task').locator(`.wmeta ${logo('claude')}`)).toHaveCount(1);
  await expect.soft(card('Claude task').locator('.wt .bdot svg[data-icon="work"]')).toBeVisible();
  await expect.soft(card('Shipped task').locator('.wt .bdot svg[data-icon="done"]')).toBeVisible();
  const cell = board.locator('.wcell').filter({ has: app.locator('.wtt', { hasText: 'claude-free' }) });
  await cell.locator('.wsub').click();
  await expect.soft(cell.locator(`.wkid ${logo('claude')}`)).toHaveCount(1);
  await expect.soft(cell.locator('.wkid .bdot svg[data-icon="work"]')).toBeVisible();
  await card('claude-free').click();
  const detail = app.getByRole('complementary', { name: 'Card detail' });
  await expect.soft(detail.locator(`.wd-agent ${logo('claude')}`)).toHaveCount(1);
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
  await expect.soft(row('Claude task').locator('.bdot svg[data-icon="work"]')).toBeVisible();
});
