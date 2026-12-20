// M2 BRD-1: Board Visual Craft — 3-tier card anatomy (quiet mono meta row with 4px live-state dot replacing left rail
// bars, 13px hero title muted in Done, folded bottom chip row with +N overflow), 14px geometric column header icons,
// 3-tier neutral surface layering, neutral selection ring, and WCAG AA contrast across Light and Dark themes.
// Review round: your turn and broken keep their glyph (never colour alone) and never fold, 240-280 px columns, the To do
// fold, the design book focus ring, and a named +N button.
import { expect, test } from './fixtures';
import { cardOf, openBoard, overlay, seed } from './fixtures/board/coord';

function parseRgb(color: string): [number, number, number] {
  const m = color.match(/rgba?\(\s*([\d.]+),\s*([\d.]+),\s*([\d.]+)/);
  if (!m) throw new Error(`unexpected color: ${color}`);
  return [Number(m[1]), Number(m[2]), Number(m[3])];
}

function luminance([r, g, b]: [number, number, number]) {
  const c = [r, g, b].map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
}

function contrast(fg: string, bg: string) {
  const [l1, l2] = [luminance(parseRgb(fg)), luminance(parseRgb(bg))].sort((a, b) => b - a);
  return (l1 + 0.05) / (l2 + 0.05);
}

test('board_craft_3tier_card_anatomy: 4px live-state dot + mono meta row, 13px hero title (muted in Done), no left status rail bar', async ({ app, core }) => {
  const p = core.project('nunchiro');
  const worker = core.shell(p, 'codex-1');
  seed(core, [
    { id: 't201', title: 'Live agent task', column: 'working', attachments: [{ session_id: worker.id, role: 'Builder' }] },
    { id: 't202', title: 'Needs decision card', column: 'needs-decision' },
    { id: 't203', title: 'Shipped work item', column: 'done', receipt: { sha: 'abcdef1234', command: 'cargo test', result: 'pass' } },
  ]);
  await overlay(app, {
    board: (b) => ({
      ...b,
      cards: (b.cards as { id: string; attachments?: { session_id: string; state: string | null }[] }[]).map((c) =>
        c.id === 't201' ? { ...c, attachments: c.attachments?.map((a) => ({ ...a, state: 'working' })) } : c,
      ),
    }),
  });
  await openBoard(app, core);

  const live = cardOf(app, 'Live agent task');
  // Tier 1: quiet 11px mono top meta row with 12px live-state mark + #id · agent.
  const dot = live.locator('.btop .bdot');
  await expect(dot).toHaveAttribute('data-s', 'working');
  await expect(dot).toHaveCSS('width', '12px');
  await expect(dot.locator('svg[data-mark="work"]')).toBeVisible();
  await expect(live.locator('.btop .bid')).toHaveText('#t201');
  await expect(live.locator('.btop .bagent')).toHaveText('codex-1');
  await expect(live.locator('.btop')).toHaveCSS('font-size', '11px');

  // Tier 2: standalone 13px medium hero title below top meta row.
  const title = live.locator('.btt');
  await expect(title).toHaveCSS('font-size', '13px');
  await expect(title).toHaveCSS('font-weight', '500');
  const [topBox, titleBox, chipsBox] = await Promise.all([
    live.locator('.btop').boundingBox(),
    title.boundingBox(),
    live.locator('.bchips').boundingBox(),
  ]);
  expect(titleBox!.y).toBeGreaterThanOrEqual(topBox!.y + topBox!.height - 1);
  expect(chipsBox!.y).toBeGreaterThanOrEqual(titleBox!.y + titleBox!.height - 1);

  // Left status rail bars are replaced by the live-state mark.
  for (const name of ['Live agent task', 'Needs decision card', 'Shipped work item']) {
    const beforeContent = await cardOf(app, name).evaluate((el) => getComputedStyle(el, '::before').content);
    expect(beforeContent, name).toBe('none');
  }

  // Done card title is muted compared to active card title.
  const doneCard = cardOf(app, 'Shipped work item');
  await expect(doneCard).toHaveAttribute('data-done', 'true');
  const activeColor = await title.evaluate((el) => getComputedStyle(el).color);
  const doneColor = await doneCard.locator('.btt').evaluate((el) => getComputedStyle(el).color);
  expect(doneColor).not.toBe(activeColor);
});

test('board_craft_geometric_column_icons: 14px distinct geometric icons on all 5 columns and Watch 4+1 buckets', async ({ app, core }) => {
  seed(core, [{ id: 't1', title: 'Check icons', column: 'todo' }]);
  const board = await openBoard(app, core);

  // Columns view: 5 default columns each have a crisp 14px geometric icon with unique shape (WCAG 1.4.1).
  const colIcons = board.locator('.bch .bcol-ic');
  await expect(colIcons).toHaveCount(5);
  await expect(colIcons.nth(0)).toHaveAttribute('data-col-icon', 'todo');
  await expect(colIcons.nth(1)).toHaveAttribute('data-col-icon', 'working');
  await expect(colIcons.nth(2)).toHaveAttribute('data-col-icon', 'needs_decision');
  await expect(colIcons.nth(3)).toHaveAttribute('data-col-icon', 'review');
  await expect(colIcons.nth(4)).toHaveAttribute('data-col-icon', 'done');
  const colShapes = await colIcons.evaluateAll((els) =>
    els.map((el) => ({ w: el.getBoundingClientRect().width, h: el.getBoundingClientRect().height, markup: el.innerHTML })),
  );
  for (const s of colShapes) {
    expect(Math.round(s.w)).toBe(14);
    expect(Math.round(s.h)).toBe(14);
  }
  expect(new Set(colShapes.map((s) => s.markup)).size).toBe(5);

  // Watch view: 4+1 buckets also show distinct 14px geometric icons.
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemradio', { name: 'View: watch' }).click();
  await app.getByRole('menuitemcheckbox', { name: 'Show idle' }).click();
  await app.keyboard.press('Escape');
  const watchIcons = board.locator('.wch .bcol-ic');
  await expect(watchIcons).toHaveCount(5);
  await expect(watchIcons.nth(0)).toHaveAttribute('data-col-icon', 'needs_decision');
  await expect(watchIcons.nth(1)).toHaveAttribute('data-col-icon', 'working');
  await expect(watchIcons.nth(2)).toHaveAttribute('data-col-icon', 'todo');
  await expect(watchIcons.nth(3)).toHaveAttribute('data-col-icon', 'done');
  await expect(watchIcons.nth(4)).toHaveAttribute('data-col-icon', 'idle');
  const watchShapes = await watchIcons.evaluateAll((els) => els.map((el) => el.innerHTML));
  expect(new Set(watchShapes).size).toBe(5);
});

test('board_craft_chip_overflow_folding: >2 chips fold behind +N with tooltip and expand/collapse without opening card editor', async ({ app, core }) => {
  const p = core.project('nunchiro');
  const [a1, a2, a3, a4] = ['Opus', 'Sonnet', 'Codex', 'Haiku'].map((l) => core.shell(p, l));
  seed(core, [
    {
      id: 'c2',
      title: 'Two chip card',
      column: 'working',
      attachments: [
        { session_id: a1.id, role: 'build' },
        { session_id: a2.id, role: 'review' },
      ],
    },
    {
      id: 'c4',
      title: 'Four chip card',
      column: 'working',
      attachments: [
        { session_id: a1.id, role: 'build' },
        { session_id: a2.id, role: 'review' },
        { session_id: a3.id, role: 'docs' },
        { session_id: a4.id, role: 'qa' },
      ],
    },
  ]);
  await openBoard(app, core);

  const two = cardOf(app, 'Two chip card');
  const four = cardOf(app, 'Four chip card');
  await expect(two.locator('.bra')).toHaveCount(2);
  await expect(two.locator('.bchip-more')).toHaveCount(0);

  // Collapsed: only 2 chips shown + "+2" overflow pill with tooltip naming folded chips.
  await expect(four.locator('.bra')).toHaveCount(2);
  const more = four.locator('.bchip-more');
  await expect(more).toHaveText('+2');
  await expect(more).toHaveAttribute('aria-expanded', 'false');
  await expect(more).toHaveAttribute('title', /docs.*Codex.*qa.*Haiku/);
  await expect(more).toHaveAccessibleName('Show 2 more: docs · Codex · idle, qa · Haiku · idle');

  // Height stays compact while folded (no vertical bloat compared to the 2-chip card).
  const [hTwo, hFourFolded] = [(await two.boundingBox())!.height, (await four.boundingBox())!.height];
  expect(Math.abs(hFourFolded - hTwo)).toBeLessThanOrEqual(4);

  // Expanding shows all 4 chips without opening Edit card dialog; clicking again re-folds.
  await more.click();
  await expect(app.getByRole('dialog', { name: 'Edit card' })).toHaveCount(0);
  await expect(four.locator('.bra')).toHaveCount(4);
  await expect(more).toHaveAttribute('aria-expanded', 'true');
  await expect(more).toHaveAccessibleName('Show fewer');
  await more.click();
  await expect(four.locator('.bra')).toHaveCount(2);
  await expect(more).toHaveText('+2');
});

for (const scheme of ['light', 'dark'] as const) {
  test(`board_craft_neutral_surfaces_and_wcag_aa (${scheme}): 3-tier layering, neutral selection ring, filter count badge, and AA contrast`, async ({ app, core }) => {
    await app.emulateMedia({ colorScheme: scheme });
    seed(core, [
      { id: 'a1', title: 'Active neutral card', column: 'todo' },
      { id: 'a2', title: 'Done neutral card', column: 'done' },
    ]);
    const board = await openBoard(app, core);

    // 3-tier surface layering: canvas (.board) -> rounded 12px lane (.bcell) -> elevated 8px card (.bcard).
    const surfaces = await board.evaluate((el) => {
      const cell = el.querySelector('.bcell')!;
      const card = el.querySelector('.bcard')!;
      const sBoard = getComputedStyle(el);
      const sCell = getComputedStyle(cell);
      const sCard = getComputedStyle(card);
      return {
        canvasBg: sBoard.backgroundColor,
        laneBg: sCell.backgroundColor,
        laneRadius: sCell.borderTopLeftRadius,
        cardBg: sCard.backgroundColor,
        cardRadius: sCard.borderTopLeftRadius,
        cardBorderWidth: sCard.borderTopWidth,
      };
    });
    expect(surfaces.laneRadius).toBe('12px');
    expect(surfaces.cardRadius).toBe('8px');
    expect(surfaces.cardBorderWidth).toBe('1px');
    expect(surfaces.laneBg).not.toBe(surfaces.canvasBg);
    expect(surfaces.cardBg).not.toBe(surfaces.laneBg);

    // Selecting a card opens the right-docked panel and applies neutral --text selection ring (never working-blue).
    const active = cardOf(app, 'Active neutral card');
    await active.locator('.bmain').click();
    await expect(app.getByRole('complementary', { name: 'Card detail' })).toBeVisible();
    await expect(active).toHaveAttribute('data-open', 'true');
    const ring = await active.evaluate((el) => {
      const cs = getComputedStyle(el);
      return { border: cs.borderTopColor, outline: cs.outlineColor, text: getComputedStyle(el.querySelector('.btt')!).color };
    });
    expect(ring.border).toBe(ring.text);
    expect(ring.outline).toBe(ring.text);

    // WCAG 2.2 AA contrast (>= 4.5:1) on hero title, Done muted title, mono meta row, and primary + Card button.
    const done = cardOf(app, 'Done neutral card');
    const checks = await board.evaluate((el) => {
      const activeTitle = el.querySelector('.bcard:not([data-done]) .btt')!;
      const doneTitle = el.querySelector('.bcard[data-done] .btt')!;
      const meta = el.querySelector('.bcard .btop')!;
      const card = el.querySelector('.bcard')!;
      const addBtn = el.querySelector('.bhead .badd-primary')!;
      return {
        cardBg: getComputedStyle(card).backgroundColor,
        activeTitle: getComputedStyle(activeTitle).color,
        doneTitle: getComputedStyle(doneTitle).color,
        meta: getComputedStyle(meta).color,
        addFg: getComputedStyle(addBtn).color,
        addBg: getComputedStyle(addBtn).backgroundColor,
      };
    });
    expect(contrast(checks.activeTitle, checks.cardBg), `${scheme} active title`).toBeGreaterThanOrEqual(4.5);
    expect(contrast(checks.doneTitle, checks.cardBg), `${scheme} done title`).toBeGreaterThanOrEqual(4.5);
    expect(contrast(checks.meta, checks.cardBg), `${scheme} meta`).toBeGreaterThanOrEqual(4.5);
    expect(contrast(checks.addFg, checks.addBg), `${scheme} + Card`).toBeGreaterThanOrEqual(4.5);

    // Quiet filter count badge appears when filters are active and clears when turned off.
    await expect(board.locator('.bflt-cnt')).toHaveCount(0);
    await board.locator('.bstrip').getByRole('button', { name: /^Needs you only/ }).click();
    await expect(board.locator('.bflt-cnt')).toHaveText('1');
    await board.locator('.bstrip').getByRole('button', { name: /^stale/ }).click();
    await expect(board.locator('.bflt-cnt')).toHaveText('2');
    await board.locator('.bstrip').getByRole('button', { name: /^Needs you only/ }).click();
    await board.locator('.bstrip').getByRole('button', { name: /^stale/ }).click();
    await expect(board.locator('.bflt-cnt')).toHaveCount(0);
    await expect(done).toBeVisible();
  });
}

/** The colour a token resolves to on the page (a probe element reads it back as rgb). */
const tokenColour = (app: import('@playwright/test').Page, token: string) =>
  app.evaluate((name) => {
    const probe = document.createElement('i');
    probe.style.color = `var(${name})`;
    document.querySelector('.board')!.append(probe);
    const rgb = getComputedStyle(probe).color;
    probe.remove();
    return rgb;
  }, token);

test('board_craft_state_glyphs_never_fold: your turn and broken show their glyph and words by default in Columns and Watch (WCAG 1.4.1)', async ({ app, core }) => {
  const p = core.project('nunchiro');
  const [a1, a2, a3, a4] = ['Opus', 'Sonnet', 'Codex', 'Haiku'].map((l) => core.shell(p, l));
  const four = [
    { session_id: a1.id, role: 'build' },
    { session_id: a2.id, role: 'review' },
    { session_id: a3.id, role: 'docs' },
    { session_id: a4.id, role: 'qa' },
  ];
  seed(core, [
    { id: 'y1', title: 'Asks you card', column: 'working', ref: 'tickets/7', attachments: four },
    { id: 'b1', title: 'Broken card', column: 'review', ref: 'tickets/8', attachments: four, receipt: { sha: 'abcdef1234', command: 'cargo test', result: 'fail' } },
  ]);
  // The last attached seat asks: its "your turn" chip comes 5th in attachment order, so only pinning keeps it shown.
  await overlay(app, {
    board: (b) => ({
      ...b,
      cards: (b.cards as { id: string; attachments?: { session_id: string; state: string | null }[] }[]).map((c) =>
        c.id === 'y1' ? { ...c, attachments: c.attachments?.map((a) => ({ ...a, state: a.session_id === a4.id ? 'needs_decision' : 'working' })) } : c,
      ),
    }),
  });
  const board = await openBoard(app, core);

  // Columns: the meta row draws the 12 px shield / x-circle mark instead of the 4 px dot, before any +N is pressed.
  const you = cardOf(app, 'Asks you card');
  const bad = cardOf(app, 'Broken card');
  await expect(you.locator('.bchip-more')).toHaveAttribute('aria-expanded', 'false');
  await expect(bad.locator('.bchip-more')).toHaveAttribute('aria-expanded', 'false');
  const shield = you.locator('.btop .bdot[data-g="need"] svg');
  await expect(shield).toBeVisible();
  expect(Math.round((await shield.boundingBox())!.width)).toBe(12);
  await expect(bad.locator('.btop .bdot[data-g="fail"] svg')).toBeVisible();
  // The your-turn words are pinned first in the chip row, never folded behind +N.
  const turn = you.locator('.bchips > .bchip-slot').first().locator('.bra');
  await expect(turn).toHaveText('qaHaiku needs you');
  await expect(turn).toBeVisible();
  await expect(you.locator('.bchip-more')).not.toHaveAttribute('title', /needs you/);

  // Watch: the same glyphs lead the card's first row.
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemradio', { name: 'View: watch' }).click();
  await app.keyboard.press('Escape');
  const wYou = board.locator('.wcard').filter({ hasText: 'Asks you card' });
  const wBad = board.locator('.wcard').filter({ hasText: 'Broken card' });
  await expect(wYou.locator('.wt .bdot[data-g="need"] svg')).toBeVisible();
  await expect(wBad).toHaveAttribute('data-bad', 'true');
  await expect(wBad.locator('.wt .bdot[data-g="fail"] svg')).toBeVisible();
});

test('board_craft_column_widths_and_todo_fold: columns 240-280 px, shared down to 140 px in a narrow zone; To do folds to a rail and stays folded', async ({ app, core }) => {
  seed(core, [
    { id: 'f1', title: 'Folded away', column: 'todo' },
    { id: 'f2', title: 'Still shown', column: 'working' },
  ]);
  const board = await openBoard(app, core);
  const widths = () => board.locator('.bcol').evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().width)));
  const scrolls = () => board.locator('.bcols').evaluate((e) => e.scrollWidth > e.clientWidth + 1);
  // Wide: every column within 240-280 px.
  await app.setViewportSize({ width: 1920, height: 900 });
  await expect.poll(widths).toEqual([280, 280, 280, 280, 280]);
  await app.setViewportSize({ width: 1440, height: 900 });
  await expect.poll(async () => (await widths()).every((w) => w >= 240 && w <= 280)).toBe(true);
  expect(await scrolls()).toBe(false);
  // Narrow: the columns share the zone evenly and still fit, no sideways scroll.
  await app.setViewportSize({ width: 900, height: 900 });
  await expect.poll(async () => new Set(await widths()).size).toBe(1);
  expect((await widths())[0]).toBeLessThan(240);
  expect(await scrolls()).toBe(false);
  await app.setViewportSize({ width: 1440, height: 900 });

  // One click folds To do to a 40 px rail with its icon and count; its cards leave the face.
  const todo = board.locator('.bcol[data-head="todo"]');
  await todo.getByRole('button', { name: 'Collapse To do' }).click();
  await expect(todo).toHaveAttribute('data-folded', 'true');
  await expect.poll(async () => Math.round((await todo.boundingBox())!.width)).toBe(40);
  const expand = todo.getByRole('button', { name: 'Expand To do' });
  await expect(expand).toHaveAttribute('aria-expanded', 'false');
  await expect(expand.locator('.bcol-ic[data-col-icon="todo"]')).toBeVisible();
  await expect(expand.locator('.bcount')).toHaveText('1');
  await expect(cardOf(app, 'Folded away')).toHaveCount(0);
  await expect(cardOf(app, 'Still shown')).toBeVisible();
  // The fold is kept in window storage: a reload keeps the rail.
  await app.reload();
  await app.mouse.move(2, 2); // the board stays open across a reload
  await expect(app.locator('.board .bcol[data-head="todo"]')).toHaveAttribute('data-folded', 'true');
  await app.locator('.board .bcol[data-head="todo"]').getByRole('button', { name: 'Expand To do' }).click();
  await expect(cardOf(app, 'Folded away')).toBeVisible();
  await expect(app.locator('.board .bcol[data-head="todo"]').getByRole('button', { name: 'Collapse To do' })).toHaveAttribute('aria-expanded', 'true');
});

test('board_craft_focus_ring: keyboard focus on cards and the +N button draws the design book --focus-ring, not the selection colour', async ({ app, core, browserName }) => {
  const p = core.project('nunchiro');
  const [a1, a2, a3] = ['Opus', 'Sonnet', 'Codex'].map((l) => core.shell(p, l));
  seed(core, [{ id: 'r1', title: 'Ring card', column: 'working', attachments: [{ session_id: a1.id, role: 'build' }, { session_id: a2.id, role: 'review' }, { session_id: a3.id, role: 'docs' }] }]);
  const board = await openBoard(app, core);
  const ringColour = await tokenColour(app, '--focus-ring');
  // Keyboard focus, so `:focus-visible` applies in WebKit too: Tab away and Shift+Tab back (macOS WebKit tabs to
  // buttons only with Alt).
  const tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab';
  const keyFocus = async (target: import('@playwright/test').Locator) => {
    await target.focus();
    await app.keyboard.press(tab);
    await app.keyboard.press(`Shift+${tab}`);
    await expect(target).toBeFocused();
  };
  const card = cardOf(app, 'Ring card');
  for (const target of [card.locator('.bmain'), card.locator('.bchip-more')]) {
    await keyFocus(target);
    await expect(target).toHaveCSS('outline-color', ringColour);
    await expect(target).toHaveCSS('outline-style', 'solid');
  }
  await board.getByRole('button', { name: 'View options' }).click();
  await app.getByRole('menuitemradio', { name: 'View: watch' }).click();
  await app.keyboard.press('Escape');
  const wcard = board.locator('.wcard').filter({ hasText: 'Ring card' });
  await keyFocus(wcard);
  await expect(wcard).toHaveCSS('outline-color', ringColour);
});
