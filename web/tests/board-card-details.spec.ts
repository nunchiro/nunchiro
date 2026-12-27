// A click on a card shows its details in every Board view and never jumps to the session; "Open session" inside the
// details does that. In a bar the details take the place of the cards. Real core, board.json seeds, real sessions.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, REPO, test, type Core } from './fixtures';
import { sidebar } from './d5b';
import { openSettings } from './settings-modal';
import { busyShell, seed } from './fixtures/board/coord';

const BIN = path.join(REPO, 'target/debug/nunchiro');
const VIEWS = ['watch', 'columns', 'list'] as const;
type View = (typeof VIEWS)[number];

const detail = (app: Page) => app.getByRole('complementary', { name: 'Card detail' });
const activeTab = (app: Page) => app.locator('.tab[aria-selected="true"]');
const exact = (title: string) => new RegExp(`^${title}$`);
/** A card in any view: the element that takes the click and the focus. */
const cardIn = (app: Page, title: string, scope = '.board') =>
  app.locator(`${scope} :is(.wcard, .bcard, .bli)`).filter({ has: app.locator('.wtt, .btt, .bltt', { hasText: exact(title) }) });

/** The card holds the focus: a card with chips is a plain box around its button. */
const focused = (card: Locator) => expect.poll(() => card.evaluate((el) => el.contains(document.activeElement)));
const focusCard = (card: Locator) => card.evaluate((el) => (el.matches('button, [tabindex="0"]') ? (el as HTMLElement) : el.querySelector<HTMLElement>('[role="button"]')!).focus());

/** A session whose one turn is finished and not seen yet. */
const finishedShell = (core: Core, project: string, label: string) =>
  core.shell(project, label, '/bin/sh', '-c', `printf '{}' | '${BIN}' hook UserPromptSubmit; printf '{}' | '${BIN}' hook Stop; exec cat`);

/** Two session cards, two task cards, and `front`, whose tab is the active one. */
function populate(core: Core) {
  const p = core.project('demo');
  const front = core.shell(p, 'front');
  const busy = busyShell(core, p, 'busy');
  const finished = finishedShell(core, p, 'finished');
  seed(core, [
    { id: 't1', title: 'Task working', column: 'working' },
    { id: 't2', title: 'Task finished', column: 'done' },
  ]);
  return { front, busy, finished };
}

const view = (density: 'cards' | 'list', mode = 'columns', lane = 'none') => JSON.stringify({ mode, lane, density, filters: { you: false, role: [], stale: false, missing: false, hideIdle: false } });

async function openIn(app: Page, core: Core, v: View, front: string, lane = 'none') {
  await app.addInitScript(([mode, saved]) => {
    if (mode === 'watch') localStorage.removeItem('nunchiro.test.board-mode');
    localStorage.setItem('nunchiro.board.view.centre', saved);
  }, [v, view(v === 'list' ? 'list' : 'cards', v === 'watch' ? 'watch' : 'columns', lane)]);
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${front}"]`).click();
  await app.locator('.ib.r').getByRole('button', { name: /^Board( · |$)/ }).click();
  await expect(app.locator('.ovl .board')).toBeVisible();
  await app.mouse.move(2, 2);
}

/** The Board in the sidebar of one bar, `width` px wide: the right bar shows `saved`, the left bar its default (watch) unless given. */
async function openInBar(app: Page, core: Core, side: 'left' | 'right', width: number, saved = side === 'right' ? view('list') : null) {
  await app.addInitScript(([to, v]) => {
    localStorage.removeItem('nunchiro.test.board-mode');
    if (v) localStorage.setItem(`nunchiro.board.view.${to}`, v);
  }, [side, saved] as const);
  await openWindow(app, {}, core);
  await app.evaluate(([to, w]) => {
    const k = 'nunchiro.settings.v1';
    const s = JSON.parse(localStorage.getItem(k) ?? '{}');
    const b = s.bars ?? { left: ['tree', 'files', 'search', null, null, null, null, null, null, 'settings'], right: ['decisions', 'board', null, null, null, null, null, null, null, 'layout'], active: { left: 'tree', right: null } };
    const out = (l: (string | null)[]) => l.map((x) => (x === 'board' ? null : x));
    const bars = { ...b, left: out(b.left), right: out(b.right), active: { left: b.active.left === 'board' ? null : b.active.left, right: b.active.right === 'board' ? null : b.active.right, [to as string]: 'board' }, widgetW: { ...b.widgetW, board: w } };
    bars[to as string][bars[to as string].indexOf(null)] = 'board';
    localStorage.setItem(k, JSON.stringify({ ...s, bars }));
  }, [side, width] as const);
  await app.reload();
  const bar = sidebar(app, side);
  await expect(bar.locator('.board')).toHaveAttribute('data-zone', side);
  await app.mouse.move(700, 2);
  return bar;
}

for (const v of VIEWS)
  test(`card_click_shows_details in ${v}: a session card and a task card, working and finished, open the details and the active tab stays`, async ({ app, core }) => {
    const { front } = populate(core);
    await openIn(app, core, v, front.id);
    for (const title of ['busy', 'finished', 'Task working', 'Task finished']) {
      await cardIn(app, title).click();
      await expect(detail(app).getByRole('heading', { name: title }), title).toBeVisible();
      await expect(detail(app), title).toBeFocused();
      await expect(activeTab(app), title).toHaveAttribute('data-tab', front.id);
      await app.keyboard.press('Escape');
      await expect(detail(app), title).toHaveCount(0);
      await expect(app.locator('.ovl .board'), title).toBeVisible();
      await focused(cardIn(app, title)).toBe(true);
    }
  });

for (const v of ['columns', 'list'] as const) {
  test(`card_keys_show_details in ${v}: Enter and Space open the details of a session card; Open session jumps`, async ({ app, core }) => {
    const { front, busy } = populate(core);
    await openIn(app, core, v, front.id);
    for (const key of ['Enter', 'Space']) {
      await focusCard(cardIn(app, 'busy'));
      await app.keyboard.press(key);
      await expect(detail(app), key).toBeVisible();
      await expect(activeTab(app), key).toHaveAttribute('data-tab', front.id);
      await app.keyboard.press('Escape');
      await expect(detail(app), key).toHaveCount(0);
    }
    await cardIn(app, 'busy').click();
    await detail(app).getByRole('button', { name: 'Open session' }).click();
    await expect(activeTab(app)).toHaveAttribute('data-tab', busy.id);
  });

  test(`card_double_click in ${v}: a double click on a session card leaves its details open and opens no session`, async ({ app, core }) => {
    const { front } = populate(core);
    await openIn(app, core, v, front.id);
    await cardIn(app, 'busy').dblclick();
    await expect(detail(app).getByRole('heading', { name: 'busy' })).toBeVisible();
    await expect(activeTab(app)).toHaveAttribute('data-tab', front.id);
  });
}

test('ended_session_details: the card of an ended session shows its details, and Open session opens it', async ({ app, core }) => {
  const { front } = populate(core);
  const gone = core.shell(core.project('demo'), 'gone', '/bin/sh', '-c', 'exit 0');
  await openIn(app, core, 'columns', front.id);
  await cardIn(app, 'gone').click();
  await expect(activeTab(app)).toHaveAttribute('data-tab', front.id);
  await detail(app).getByRole('button', { name: 'Open session' }).click();
  await expect(activeTab(app)).toHaveAttribute('data-tab', gone.id);
});

test('session_card_drag: a drag moves a session card and opens nothing', async ({ app, core }) => {
  const { front } = populate(core);
  await openIn(app, core, 'columns', front.id);
  const from = (await cardIn(app, 'busy').boundingBox())!;
  const to = (await app.locator('.board [data-column="review"] .bcards').first().boundingBox())!;
  await app.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await app.mouse.down();
  await app.mouse.move(from.x + from.width / 2 + 8, from.y + from.height / 2 + 8, { steps: 3 });
  await app.mouse.move(to.x + to.width / 2, to.y + 16, { steps: 8 });
  await app.mouse.up();
  await expect(app.locator('.board [data-column="review"] .btt', { hasText: exact('busy') })).toBeVisible();
  await expect(detail(app)).toHaveCount(0);
  await expect(activeTab(app)).toHaveAttribute('data-tab', front.id);
});

for (const side of ['right', 'left'] as const)
  test(`narrow_details in the ${side} bar: the details take the place of the cards; the back button and Esc return to the card`, async ({ app, core }) => {
    populate(core);
    const bar = await openInBar(app, core, side, 208);
    const card = cardIn(app, 'busy', '.sbar .board');
    const cards = bar.locator('.wcard, .bcard, .bli');
    await card.click();
    await expect(detail(app).getByRole('heading', { name: 'busy' })).toBeVisible();
    for (const c of await cards.all()) await expect(c).toBeHidden();
    const [panel, box] = [(await detail(app).boundingBox())!, (await bar.locator('.board').boundingBox())!];
    expect(panel.x).toBeGreaterThanOrEqual(box.x - 1);
    expect(panel.x + panel.width).toBeLessThanOrEqual(box.x + box.width + 1);
    expect(panel.width).toBeGreaterThan(box.width - 4);
    await expect(detail(app).getByRole('button', { name: /^(Close|Maximise)/ })).toHaveCount(0);
    await expect(bar.getByRole('separator', { name: /detail/i })).toHaveCount(0);
    await detail(app).getByRole('button', { name: 'Cards' }).click();
    await expect(detail(app)).toHaveCount(0);
    await focused(card).toBe(true);
    // A double click whose second half lands on the panel does not press what is under it.
    await card.dblclick();
    await expect(detail(app).getByRole('heading', { name: 'busy' })).toBeVisible();
    await app.keyboard.press('Escape');
    await expect(detail(app)).toHaveCount(0);
    await focused(card).toBe(true);
    // Esc in another part of the window is not the Board's.
    await card.click();
    await activeTab(app).focus();
    await app.keyboard.press('Escape');
    await expect(detail(app)).toBeVisible();
    // On the page itself it is: WebKit leaves the focus there after a click.
    await app.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
    await app.keyboard.press('Escape');
    await expect(detail(app)).toHaveCount(0);
  });

/** The keys that the hint at the foot of the details names, on the task card `t1` whose details are open. */
async function hintKeys(app: Page, core: Core) {
  const stored = () => (JSON.parse(fs.readFileSync(path.join(core.home, 'board.json'), 'utf8')).manual as { id: string; title: string; column: string }[]).find((c) => c.id === 't1');
  await expect(detail(app).locator('.wd-hints')).toHaveText('⌘[ / ⌘] move · ⌘↩ done · ⇧⌘R rename');
  await app.keyboard.press('Shift+Meta+KeyR');
  const input = detail(app).getByRole('textbox', { name: 'Rename card title' });
  await expect(input).toBeFocused();
  await expect(app.locator('.board').getByRole('textbox', { name: 'Rename card title', includeHidden: true })).toHaveCount(1);
  await input.fill('Renamed by key');
  await input.press('Enter');
  await expect(detail(app).getByRole('heading', { name: 'Renamed by key' })).toBeVisible();
  await expect.poll(() => stored()?.title).toBe('Renamed by key');
  for (const [key, column] of [['Meta+BracketRight', 'needs-decision'], ['Meta+BracketRight', 'review'], ['Meta+BracketLeft', 'needs-decision'], ['Meta+Enter', 'done']]) {
    await app.keyboard.press(key);
    await expect.poll(() => stored()?.column, key).toBe(column);
    await expect(detail(app), key).toBeVisible();
  }
}

for (const [name, side, saved] of [['the list', 'right', view('list')], ['columns', 'left', view('cards')]] as const)
  test(`details_hint_keys in a bar, ${name}: rename, move and done do what the hint says on the visible details`, async ({ app, core }) => {
    populate(core);
    await openInBar(app, core, side, 320, saved);
    await cardIn(app, 'Task working', '.sbar .board').click();
    await hintKeys(app, core);
  });

test('details_hint_keys maximised: rename, move and done work on the panel that covers the columns', async ({ app, core }) => {
  const { front } = populate(core);
  await openIn(app, core, 'columns', front.id);
  await cardIn(app, 'Task working').click();
  await detail(app).getByRole('button', { name: /^Maximise/ }).click();
  await hintKeys(app, core);
});

test('details_hint_keys filtered: a card that the search hides still moves from its open details', async ({ app, core }) => {
  populate(core);
  const bar = await openInBar(app, core, 'right', 320);
  await cardIn(app, 'Task working', '.sbar .board').click();
  await bar.getByRole('textbox', { name: 'Search cards' }).fill('finished');
  await detail(app).focus();
  await app.keyboard.press('Meta+BracketRight');
  await expect.poll(() => (JSON.parse(fs.readFileSync(path.join(core.home, 'board.json'), 'utf8')).manual as { id: string; column: string }[]).find((c) => c.id === 't1')?.column).toBe('needs-decision');
});

test('details_esc_behind_settings: Esc in Settings closes Settings, not the details of a Board behind it', async ({ app, core }) => {
  fs.copyFileSync(path.join(import.meta.dirname, 'fixtures/board/layout.toml'), path.join(core.home, 'layout.toml'));
  populate(core);
  await openWindow(app, {}, core);
  await cardIn(app, 'busy').click();
  await expect(detail(app)).toBeVisible();
  await openSettings(app);
  const settings = app.getByRole('dialog', { name: 'Settings' });
  await settings.locator('button').first().focus();
  await app.keyboard.press('Escape');
  await expect(settings).toHaveCount(0);
  await expect(detail(app)).toBeVisible();
});

test('list_kept_behind_details: a folded lane, the open Archive and the scroll position are there again after the details', async ({ app, core }) => {
  const { front } = populate(core);
  seed(core, [
    { id: 'a1', title: 'Folded away', column: 'todo', group: 'M1' },
    ...Array.from({ length: 60 }, (_, i) => ({ id: `b${i}`, title: `Row ${i}`, column: 'todo', group: 'M2' })),
    { id: 'z1', title: 'Long done', column: 'done', group: 'M2', moved: 60 * 24 * 60 },
  ]);
  await openIn(app, core, 'list', front.id, 'group');
  const list = app.locator('.ovl .blist');
  const lane = list.getByRole('button', { name: 'M1' });
  await lane.click();
  await expect(cardIn(app, 'Folded away')).toHaveCount(0);
  await list.locator('.barch summary').click();
  await expect(list.locator('.barch')).toHaveAttribute('open', '');
  await cardIn(app, 'Row 30').scrollIntoViewIfNeeded();
  const top = await list.evaluate((el) => el.scrollTop);
  expect(top).toBeGreaterThan(0);
  await cardIn(app, 'Row 30').click();
  await expect(detail(app)).toBeVisible();
  await expect(list).toBeHidden();
  await detail(app).getByRole('button', { name: 'Cards' }).click();
  await focused(cardIn(app, 'Row 30')).toBe(true);
  await expect(lane).toHaveAttribute('aria-expanded', 'false');
  await expect(list.locator('.barch')).toHaveAttribute('open', '');
  expect(Math.abs((await list.evaluate((el) => el.scrollTop)) - top)).toBeLessThanOrEqual(1);
});

test('narrow_details_shots @shots: a session card and a task card in both bars, light and dark', async ({ app, core }) => {
  const out = process.env.SHOTS_OUT ?? path.join(REPO, '.scratch/shots');
  populate(core);
  for (const [side, width] of [['right', 208], ['right', 320], ['left', 208]] as const) {
    const bar = await openInBar(app, core, side, width);
    for (const scheme of ['light', 'dark'] as const) {
      await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
      await bar.screenshot({ path: path.join(out, `${side}-${width}-cards-${scheme}.png`) });
      for (const [name, title] of [['session', 'busy'], ['task', 'Task working']] as const) {
        await cardIn(app, title, '.sbar .board').click();
        await expect(detail(app)).toBeVisible();
        await bar.screenshot({ path: path.join(out, `${side}-${width}-${name}-${scheme}.png`) });
        await app.keyboard.press('Escape');
        await expect(detail(app)).toHaveCount(0);
      }
    }
  }
});
