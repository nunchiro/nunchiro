import { expect, test } from './fixtures';
import { riskPatches } from './fixtures/fid-tree';
import { repo, show, trading, worktree } from './visual/compare';
import { openQuiet } from './tree-seed';

// fix-menus-tree-d. Rows 02/14 (decision line), 09/13/14 (sidebar head), 06 (nested Agents).
// The approved mockups, not the brief's prose, are the golden: ko/hiderows-r6.html draws the question on ONE line with
// an ellipsis (`.q .qt{white-space:nowrap;text-overflow:ellipsis}`) and the elapsed time on the session row
// (`.row .tm`), and ko/v2-8a-a-folds.html ③ draws "3 projects" wrapping to two lines at the sidebar's width.

test('waiting_row_shows_elapsed_time_from_the_mockup', async ({ app, core }) => {
  const p = repo(core, 'lumen');
  worktree(core, p, 'build-fix');
  openQuiet(core);
  await riskPatches(app, { 'build-fix': { waiting: 'permission', text: 'npm test 실행 허용?' } });
  await show(app, 'light');
  const row = app.locator('.tree button.row.wt2[data-mark="need"]').first();
  await expect(row).toBeVisible();
  // Ticket 1041 (mockup polish-1121): the row shows its word, not its age; the age (observed 2 min ago) is in the tip.
  await expect(row.locator('.tm')).toHaveCount(0);
  // The sidebar's quiet row grammar: the line under the icon and the slot's mark say it, no word.
  await expect(row).toHaveAttribute('data-mark', 'need');
  await expect(row.locator('.tip')).toContainText('2 min');
  // Design book: the dot and the word say it; no glyph follows the word.
  await expect(row.locator('.ic')).toHaveCount(0);
});

// The narrow-sidebar half of rows 09/13/14: at the 256px the brief names, the head holds "3 projects", the strip and
// "+2" whole, and at the sidebar's own width (249px) it holds at least as much as ko/v2-8a-a-folds.html ③ does at that width.
test('folded_head_at_256_keeps_the_strip_and_plus_whole', async ({ app, core }) => {
  const group = await trading(app, core, 'light');
  const head = group.locator('> .row.ghead');
  await expect(head.locator('.d')).toHaveText('3 projects');
  // The head bars count work, need, fail and done only: the three waiting are one bar and its number, idle has no bar.
  await expect(head.locator('.hbars > .hb[data-tone="need"]')).toHaveAttribute('data-n', '3');
  await expect(head.locator('.hbars > .hb[data-tone="need"] .hbn')).toHaveText('3');
  // scrollWidth counts the row's 8px right padding, so the clip is measured against the padding box's inner edge, the
  // place the mockup's own drawing stops (its bar ends at 250px of the same 239px row).
  const measure = (width?: number) =>
    head.evaluate((el, w) => {
      el.style.width = w ? `${w}px` : '';
      const bar = el.querySelector<HTMLElement>(':scope > .hbars')!;
      const d = el.querySelector<HTMLElement>(':scope > .d')!;
      const edge = el.getBoundingClientRect().right - parseFloat(getComputedStyle(el).paddingRight);
      return { width: el.clientWidth, barOver: Math.round(bar.getBoundingClientRect().right - edge), dLines: Math.round(d.getBoundingClientRect().height / 16) };
    }, width);
  const wide = await measure(256);
  expect(wide.width).toBe(256);
  // 2px, the same overhang the approved drawing itself has at 256px (measured: mockup barOver 2, app 2): not a clip the
  // mockup avoids.
  expect(wide.barOver, 'the strip and "+2" reach no further past the edge than the mockup at 256px').toBeLessThanOrEqual(2);
  // At its own width the head cuts what the approved drawing cuts at that width and no more (measured: mockup 19, app
  // 19, both against the padding edge; the row was 239 px wide and its content box 231). Ticket 411 gave a group's rows
  // back the 4px right gutter, one strip column with ungrouped projects, so the head clips no more; a group's name now starts where a project's does, so its head is 249 px.
  const own = await measure();
  expect(own.width).toBe(249);
  expect(own.barOver, 'the head clips more than the approved mockup does at 239px').toBeLessThanOrEqual(19);
  // Ticket 388 took the pills out: "3 projects" now fits on the name's line, as the 388 mock draws "Trading 3 projects".
  expect(own.dLines, '"3 projects" stays on one line').toBe(1);
});

