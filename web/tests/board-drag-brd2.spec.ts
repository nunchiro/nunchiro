// M2 BRD-2: Board Drag Physics — real-sized lifted card preview following cursor, open card-height drop-slot
// placeholder in target column/lane, ~170ms ease-out smooth landing (disabled under prefers-reduced-motion),
// 64px horizontal edge auto-scroll, and clean Escape / cancel cleanup.
import AxeBuilder from '@axe-core/playwright';
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { expect, test } from './fixtures';
import { cardOf, openBoard, seed } from './fixtures/board/coord';

const cardsIn = (page: Page, column: string) =>
  page.$$eval(`.board .bcell[data-column="${column}"] .bcard .btt`, (els) => els.map((e) => e.textContent));

async function startDrag(page: Page, card: Locator) {
  const box = (await card.boundingBox())!;
  const cx = box.x + box.width / 2;
  const cy = box.y + box.height / 2;
  await page.mouse.move(cx, cy);
  await page.mouse.down();
  await page.mouse.move(cx + 12, cy + 6, { steps: 3 });
  return box;
}

test('board_drag_lifted_preview_preserves_dimensions_and_follows_cursor', async ({ app, core }) => {
  seed(core, [
    { id: 'd1', title: 'Lifted preview card with realistic title', column: 'todo', ref: 'tickets/42' },
    { id: 'd2', title: 'Neighbor card', column: 'working' },
  ]);
  const board = await openBoard(app, core);
  const src = cardOf(app, 'Lifted preview card with realistic title');
  const origBox = await startDrag(app, src);

  const ghost = board.locator('.bdrag .bghost');
  await expect(ghost).toBeVisible();

  // Layer is non-interactive and hidden from assistive tech.
  await expect(board.locator('.bdrag')).toHaveAttribute('aria-hidden', 'true');
  await expect(ghost).toHaveCSS('pointer-events', 'none');

  // Preview preserves real card width/height (allowing slight visual lift scale ~1.02) and carries card content.
  const ghostBox1 = (await ghost.boundingBox())!;
  expect(ghostBox1.width).toBeGreaterThanOrEqual(origBox.width * 0.95);
  expect(ghostBox1.width).toBeLessThanOrEqual(origBox.width * 1.1);
  expect(ghostBox1.height).toBeGreaterThanOrEqual(origBox.height * 0.95);
  expect(ghostBox1.height).toBeLessThanOrEqual(origBox.height * 1.15);
  await expect(ghost).toContainText('#d1');
  await expect(ghost).toContainText('Lifted preview card with realistic title');
  const shadow = await ghost.evaluate((el) => getComputedStyle(el).boxShadow);
  expect(shadow).not.toBe('none');

  // Preview tracks cursor movement smoothly.
  await pageMoveBy(app, origBox.x + origBox.width / 2 + 120, origBox.y + origBox.height / 2 + 30);
  const ghostBox2 = (await ghost.boundingBox())!;
  expect(ghostBox2.x - ghostBox1.x).toBeGreaterThan(80);
  expect(ghostBox2.y - ghostBox1.y).toBeGreaterThan(10);

  await app.mouse.up();
  await expect(ghost).toHaveCount(0);
});

async function pageMoveBy(page: Page, x: number, y: number) {
  await page.mouse.move(x, y, { steps: 6 });
}

test('board_drag_drop_slot_placeholder_opens_in_target_column_without_jump', async ({ app, core }) => {
  seed(core, [
    { id: 's1', title: 'Alpha task', column: 'todo' },
    { id: 's2', title: 'Beta task', column: 'working' },
    { id: 's3', title: 'Gamma task', column: 'working' },
  ]);
  const board = await openBoard(app, core);
  const alpha = cardOf(app, 'Alpha task');
  const beta = cardOf(app, 'Beta task');
  const gamma = cardOf(app, 'Gamma task');

  const alphaBox = (await alpha.boundingBox())!;
  const [betaBefore, gammaBefore] = [(await beta.boundingBox())!, (await gamma.boundingBox())!];

  await startDrag(app, alpha);

  // Move pointer between Beta and Gamma in the Working column.
  const midX = betaBefore.x + betaBefore.width / 2;
  const midY = (betaBefore.y + betaBefore.height + gammaBefore.y) / 2;
  await app.mouse.move(midX, midY, { steps: 8 });

  const workingCell = board.locator('.bcell[data-column="working"]');
  const slot = workingCell.locator('[data-drop-slot="true"]');
  await expect(slot).toBeVisible();
  await expect(slot).toHaveAttribute('aria-hidden', 'true');

  // Drop slot opens to match dragged card height and pushes Gamma down cleanly.
  const slotBox = (await slot.boundingBox())!;
  expect(Math.abs(slotBox.height - alphaBox.height)).toBeLessThanOrEqual(4);
  const gammaDuring = (await gamma.boundingBox())!;
  expect(gammaDuring.y).toBeGreaterThan(gammaBefore.y + alphaBox.height * 0.7);

  // Record target cell height with open slot, then drop: no layout jump after landing.
  const workingHeightBeforeDrop = (await workingCell.boundingBox())!.height;
  await app.mouse.up();

  await expect(slot).toHaveCount(0);
  await expect.poll(() => cardsIn(app, 'working')).toEqual(['Beta task', 'Alpha task', 'Gamma task']);
  const workingHeightAfterDrop = (await workingCell.boundingBox())!.height;
  expect(Math.abs(workingHeightAfterDrop - workingHeightBeforeDrop)).toBeLessThanOrEqual(4);
});

type Landed = { seen: boolean; duration: string; timing: string };
type LandingProbe = { __landing?: Promise<Landed>; __landingSeen?: boolean; __landingObs?: MutationObserver };

test('board_drag_smooth_landing_and_reduced_motion_disable', async ({ app, core }) => {
  seed(core, [
    { id: 'm1', title: 'Motion card', column: 'todo' },
    { id: 'm2', title: 'Target anchor', column: 'working' },
  ]);
  const board = await openBoard(app, core);

  // Default motion: landing sets data-landing="true" with ~170ms ease-out transition and clears cleanly.
  await app.emulateMedia({ reducedMotion: 'no-preference' });
  const motion = cardOf(app, 'Motion card');
  const workingList = board.locator('.bcell[data-column="working"] .bcards');
  const workingBox = (await workingList.boundingBox())!;

  await startDrag(app, motion);
  await app.mouse.move(workingBox.x + workingBox.width / 2, workingBox.y + workingBox.height + 16, { steps: 6 });

  // Observe the landing attribute and transition right on pointerup before it finishes. The observer is attached before
  // the release is sent (the attribute lives only ~230ms), and its deadline starts after it: a slow runner spends neither.
  await app.evaluate(() => {
    const w = window as unknown as LandingProbe;
    w.__landing = new Promise((resolve) => {
      w.__landingObs = new MutationObserver(() => {
        const el = document.querySelector<HTMLElement>('.bcols .bcards > li[data-landing="true"]');
        if (!el) return;
        const cs = getComputedStyle(el);
        w.__landingObs!.disconnect();
        resolve({ seen: true, duration: cs.transitionDuration, timing: cs.transitionTimingFunction });
      });
      w.__landingObs.observe(document.querySelector('.bcols')!, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-landing'] });
    });
  });

  let landed: Landed;
  try {
    await app.mouse.up();
    landed = await app.evaluate(() =>
      Promise.race([
        (window as unknown as LandingProbe).__landing!,
        new Promise<Landed>((resolve) => setTimeout(() => resolve({ seen: false, duration: '0s', timing: '' }), 1000)),
      ]),
    );
  } finally {
    await app.evaluate(() => {
      const w = window as unknown as LandingProbe;
      w.__landingObs?.disconnect();
      delete w.__landingObs;
      delete w.__landing;
    });
  }
  expect(landed.seen).toBe(true);
  expect(landed.duration).toBe('0.17s');
  await expect.poll(() => cardsIn(app, 'working')).toEqual(['Target anchor', 'Motion card']);
  // Landing state cleans up automatically after the ~170ms transition completes.
  await expect(board.locator('[data-landing="true"]')).toHaveCount(0);

  // Reduced motion: landing transition is completely disabled and preview has no tilt/scale lift.
  await app.emulateMedia({ reducedMotion: 'reduce' });
  const reviewBox = (await board.locator('.bcell[data-column="review"]').boundingBox())!;
  await startDrag(app, cardOf(app, 'Motion card'));
  const ghost = board.locator('.bdrag .bghost');
  await expect(ghost).toBeVisible();
  const matrix = await ghost.evaluate((el) => getComputedStyle(el).transform);
  // Pure translation matrix: matrix(1, 0, 0, 1, tx, ty) — no scale or rotation under reduced motion.
  expect(matrix).toMatch(/^matrix\(1, 0, 0, 1,/);

  await app.mouse.move(reviewBox.x + reviewBox.width / 2, reviewBox.y + 24, { steps: 6 });
  // Attached before the release, as above: an observer that came late would pass here without having looked.
  await app.evaluate(() => {
    const w = window as unknown as LandingProbe;
    w.__landingSeen = false;
    w.__landingObs = new MutationObserver(() => {
      if (document.querySelector('.bcols .bcards > li[data-landing="true"]')) w.__landingSeen = true;
    });
    w.__landingObs.observe(document.querySelector('.bcols')!, { subtree: true, childList: true, attributes: true, attributeFilter: ['data-landing'] });
  });

  try {
    await app.mouse.up();
    await app.waitForTimeout(150);
    expect(await app.evaluate(() => (window as unknown as LandingProbe).__landingSeen)).toBe(false);
  } finally {
    await app.evaluate(() => {
      const w = window as unknown as LandingProbe;
      w.__landingObs?.disconnect();
      delete w.__landingObs;
      delete w.__landingSeen;
    });
  }
  await expect.poll(() => cardsIn(app, 'review')).toEqual(['Motion card']);
  const liDuration = await cardOf(app, 'Motion card').evaluate((el) => getComputedStyle(el.closest('li')!).transitionDuration);
  expect(liDuration).toBe('0s');
});

test('board_drag_horizontal_edge_autoscroll_within_64px_and_clean_stop', async ({ app, core }) => {
  // Seed 14 columns so .bcols overflows horizontally (~2100px > 1392px) and can auto-scroll left and right.
  const columns = Array.from({ length: 14 }, (_, i) => ({
    id: `col-${i + 1}`,
    title: `Column ${i + 1}`,
    states: i === 1 ? ['working'] : i === 13 ? ['done'] : [],
    needs_decision: false,
    proof: false,
  }));
  const now = Date.now();
  const manual = [
    {
      id: 'edge-1',
      title: 'Edge scroll card',
      note: '',
      session_id: null,
      column: 'col-1',
      updated_at: now,
      group: '',
      ref: '',
      receipt: null,
      waits_on: [],
      attachments: [],
      last_moved_at: now,
      history: [{ at: now, actor: 'owner', kind: 'create', from: null, to: 'col-1', reason: null }],
    },
  ];
  fs.writeFileSync(path.join(core.home, 'board.json'), JSON.stringify({ version: 1, columns, config_stamp: null, config_error: null, manual }));

  const board = await openBoard(app, core);
  const scroller = board.locator('.bcols');
  const metrics = await scroller.evaluate((el) => ({ scrollWidth: el.scrollWidth, clientWidth: el.clientWidth, scrollLeft: el.scrollLeft }));
  expect(metrics.scrollWidth).toBeGreaterThan(metrics.clientWidth + 100);
  expect(metrics.scrollLeft).toBe(0);

  const sBox = (await scroller.boundingBox())!;
  const card = cardOf(app, 'Edge scroll card');
  await startDrag(app, card);

  // Move outside the 64px right edge zone (90px inset): must NOT auto-scroll.
  await app.mouse.move(sBox.x + sBox.width - 90, sBox.y + 80, { steps: 4 });
  await app.waitForTimeout(160);
  expect(await scroller.evaluate((el) => el.scrollLeft)).toBe(0);

  // Move within 64px of the right edge (20px inset): smoothly auto-scrolls right.
  await app.mouse.move(sBox.x + sBox.width - 20, sBox.y + 80, { steps: 4 });
  await expect.poll(() => scroller.evaluate((el) => el.scrollLeft), { timeout: 2_000 }).toBeGreaterThan(60);

  // Move back to center: stops auto-scrolling cleanly.
  await app.mouse.move(sBox.x + sBox.width / 2, sBox.y + 80, { steps: 4 });
  const pausedAt = await scroller.evaluate((el) => el.scrollLeft);
  await app.waitForTimeout(160);
  expect(await scroller.evaluate((el) => el.scrollLeft)).toBe(pausedAt);

  // Move within 64px of the left edge (20px inset): smoothly auto-scrolls left.
  await app.mouse.move(sBox.x + 20, sBox.y + 80, { steps: 4 });
  await expect.poll(() => scroller.evaluate((el) => el.scrollLeft), { timeout: 2_000 }).toBeLessThan(pausedAt - 30);

  // Release cancels rAF loop cleanly (scrollLeft stays fixed after mouseup).
  await app.mouse.up();
  const afterUp = await scroller.evaluate((el) => el.scrollLeft);
  await app.waitForTimeout(160);
  expect(await scroller.evaluate((el) => el.scrollLeft)).toBe(afterUp);
});

test('board_drag_escape_and_pointercancel_clean_up_without_moving_or_opening', async ({ app, core }) => {
  seed(core, [
    { id: 'c1', title: 'Cancel me', column: 'todo' },
    { id: 'c2', title: 'Stay put', column: 'working' },
  ]);
  const board = await openBoard(app, core);
  const card = cardOf(app, 'Cancel me');
  const workingBox = (await board.locator('.bcell[data-column="working"]').boundingBox())!;

  // Escape during drag over another column cleans up preview, drop-slot, and leaves card in original column.
  await startDrag(app, card);
  await app.mouse.move(workingBox.x + workingBox.width / 2, workingBox.y + 24, { steps: 6 });
  await expect(board.locator('.bdrag .bghost')).toBeVisible();
  await expect(board.locator('[data-drop-slot="true"]')).toBeVisible();

  // WCAG 2.2 AA: zero serious/critical axe violations while lifted preview and drop slot are active.
  const axeDuringDrag = await new AxeBuilder({ page: app }).include('.board').analyze();
  expect(axeDuringDrag.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical')).toEqual([]);

  await app.keyboard.press('Escape');
  await expect(board.locator('.bdrag')).toHaveCount(0);
  await expect(board.locator('[data-drop-slot="true"]')).toHaveCount(0);
  await expect(board.locator('[data-drop-target="true"]')).toHaveCount(0);
  await expect(card).not.toHaveAttribute('data-dragging', 'true');
  await app.mouse.up();
  expect(await cardsIn(app, 'todo')).toEqual(['Cancel me']);
  expect(await cardsIn(app, 'working')).toEqual(['Stay put']);
  await expect(app.getByRole('dialog', { name: 'Edit card' })).toHaveCount(0);

  // pointercancel also cleans up completely.
  await startDrag(app, card);
  await app.mouse.move(workingBox.x + workingBox.width / 2, workingBox.y + 24, { steps: 6 });
  await expect(board.locator('.bdrag .bghost')).toBeVisible();
  await expect(board.locator('[data-drop-slot="true"]')).toBeVisible();
  await app.evaluate(() => window.dispatchEvent(new PointerEvent('pointercancel')));
  await expect(board.locator('.bdrag')).toHaveCount(0);
  await expect(board.locator('[data-drop-slot="true"]')).toHaveCount(0);
  await app.mouse.up();
  expect(await cardsIn(app, 'todo')).toEqual(['Cancel me']);

  // pointermove with buttons === 0 (lost pointerup after blur / Cmd+Tab) also cleans up completely.
  await startDrag(app, card);
  await app.mouse.move(workingBox.x + workingBox.width / 2, workingBox.y + 24, { steps: 6 });
  await expect(board.locator('.bdrag .bghost')).toBeVisible();
  await expect(board.locator('[data-drop-slot="true"]')).toBeVisible();
  await app.evaluate(
    ({ x, y }) => window.dispatchEvent(new PointerEvent('pointermove', { clientX: x, clientY: y, buttons: 0 })),
    { x: workingBox.x + workingBox.width / 2, y: workingBox.y + 24 },
  );
  await expect(board.locator('.bdrag')).toHaveCount(0);
  await expect(board.locator('[data-drop-slot="true"]')).toHaveCount(0);
  await expect(board.locator('[data-drop-target="true"]')).toHaveCount(0);
  await app.mouse.up();
  expect(await cardsIn(app, 'todo')).toEqual(['Cancel me']);

  // Keyboard Alt+Arrow move parity still works after cancelled drags.
  await card.locator('.bmain').focus();
  await app.keyboard.press('Alt+ArrowRight');
  await expect.poll(() => cardsIn(app, 'working')).toEqual(['Cancel me', 'Stay put']);
});

test('board_drag_same_column_reorder_and_folded_column_guard', async ({ app, core }) => {
  seed(core, [
    { id: 'r1', title: 'First card', column: 'working' },
    { id: 'r2', title: 'Second card', column: 'working' },
    { id: 'r3', title: 'Third card', column: 'working' },
  ]);
  const board = await openBoard(app, core);

  // Fold To do to a 40px rail; dragging across it must not throw or open a slot on the rail.
  await board.locator('.bcol[data-head="todo"]').getByRole('button', { name: 'Collapse To do' }).click();
  const foldedCell = board.locator('.bcell[data-column="todo"][data-folded]');
  const foldedBox = (await foldedCell.boundingBox())!;

  const workingCell = board.locator('.bcell[data-column="working"]');
  const initialHeight = (await workingCell.boundingBox())!.height;
  const firstBox = (await cardOf(app, 'First card').boundingBox())!;

  await startDrag(app, cardOf(app, 'Third card'));
  // Hover over folded rail first: no drop slot opens there.
  await app.mouse.move(foldedBox.x + foldedBox.width / 2, foldedBox.y + 30, { steps: 4 });
  await expect(board.locator('[data-drop-slot="true"]')).toHaveCount(0);

  // Drag back into the same Working column above First card: source collapses and slot opens without column height jump.
  await app.mouse.move(firstBox.x + firstBox.width / 2, firstBox.y + 4, { steps: 6 });
  await expect(workingCell.locator('[data-drop-slot="true"]')).toBeVisible();
  await expect(workingCell.locator('li[data-drag-hidden="true"]')).toHaveCount(1);
  const duringHeight = (await workingCell.boundingBox())!.height;
  expect(Math.abs(duringHeight - initialHeight)).toBeLessThanOrEqual(4);

  await app.mouse.up();
  await expect(workingCell.locator('[data-drop-slot="true"]')).toHaveCount(0);
  await expect.poll(() => cardsIn(app, 'working')).toEqual(['Third card', 'First card', 'Second card']);
});

test('board_drag_cross_lane_drop_slot_opens_in_origin_lane_not_hovered_lane', async ({ app, core }) => {
  seed(core, [
    { id: 'a1', title: 'Alpha drag', column: 'todo', group: 'alpha' },
    { id: 'a2', title: 'Alpha existing', column: 'working', group: 'alpha' },
    { id: 'b1', title: 'Beta anchor', column: 'working', group: 'beta' },
  ]);
  const board = await openBoard(app, core);
  const alphaWorking = board.locator('.bcell[data-column="working"][data-lane="g:alpha"]');
  const betaWorking = board.locator('.bcell[data-column="working"][data-lane="g:beta"]');
  const betaBox = (await betaWorking.boundingBox())!;

  await startDrag(app, cardOf(app, 'Alpha drag'));
  // Hover over lane g:beta in Working: card cannot change lanes, so the drop slot must open at the end of (working, g:alpha).
  await app.mouse.move(betaBox.x + betaBox.width / 2, betaBox.y + betaBox.height / 2, { steps: 8 });

  await expect(betaWorking.locator('.bdropslot')).toHaveCount(0);
  await expect(betaWorking).not.toHaveAttribute('data-drop-target', 'true');
  await expect(alphaWorking).toHaveAttribute('data-drop-target', 'true');
  await expect(alphaWorking.locator('.bdropslot')).toBeVisible();
  // Slot sits at the end of (working, g:alpha), after Alpha existing.
  const order = await alphaWorking.locator('.bcards > li').evaluateAll((els) =>
    els.map((el) => (el.classList.contains('bdropslot') ? 'slot' : (el.querySelector('.btt')?.textContent ?? ''))),
  );
  expect(order).toEqual(['Alpha existing', 'slot']);

  await app.mouse.up();
  await expect(board.locator('.bdropslot')).toHaveCount(0);
  await expect
    .poll(() => alphaWorking.locator('.bcard .btt').allTextContents())
    .toEqual(['Alpha existing', 'Alpha drag']);
  await expect(betaWorking.locator('.bcard .btt')).toHaveText(['Beta anchor']);
});

test('board_drag_ghost_is_inert_and_strips_focusable_ref_links', async ({ app, core }) => {
  seed(core, [
    { id: 'f1', title: 'Linked task card', column: 'todo', ref: 'https://example.com/org/repo/issues/42' },
    { id: 'f2', title: 'Other task', column: 'working' },
  ]);
  const board = await openBoard(app, core);
  const src = cardOf(app, 'Linked task card');
  await expect(src.locator('a.bref[href]')).toHaveCount(1);

  await startDrag(app, src);
  const dragLayer = board.locator('.bdrag');
  await expect(dragLayer.locator('.bghost')).toBeVisible();
  await expect(dragLayer).toHaveAttribute('aria-hidden', 'true');
  await expect(dragLayer).toHaveAttribute('inert', '');
  await expect(dragLayer.locator('a[href]')).toHaveCount(0);
  await expect(dragLayer.locator('a.bref')).toHaveAttribute('tabindex', '-1');

  // WCAG 4.1.2: zero serious/critical axe violations (including aria-hidden-focus) when dragging a card with a ref link.
  const axe = await new AxeBuilder({ page: app }).include('.board').analyze();
  expect(axe.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical')).toEqual([]);

  // Pressing Tab repeatedly during drag must never move focus inside .bdrag.
  for (let i = 0; i < 6; i++) {
    await app.keyboard.press('Tab');
    const insideDrag = await app.evaluate(() => !!document.activeElement?.closest('.bdrag'));
    expect(insideDrag).toBe(false);
  }

  await app.keyboard.press('Escape');
  await app.mouse.up();
  await expect(dragLayer).toHaveCount(0);
});
