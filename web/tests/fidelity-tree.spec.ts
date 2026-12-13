// FIDELITY pass 1 (ticket 64): tree rows, group heads, micro-headers, tooltip and decision line against the ko/ mockups
// (STYLE 2026-10-28; TREEROWS = v2-8a-a-folds + v2-8a-groups G2; HIDEROWS r6). Pixels: Chromium only, via visual/compare.ts.
import AxeBuilder from '@axe-core/playwright';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, test, type Core } from './fixtures';
import { mockupTree, tree } from './fixtures/fid-tree';
import { seed } from './tree-seed';
import { icon } from './d5b';
import { koRows, outDir, patchSnapshots, repo, show, trading, worktree, type Scheme } from './visual/compare';
import { MOCKUPS, mockup } from './visual/mockups';

outDir('fidelity-tree/visual');
test.use({ deviceScaleFactor: 2, viewport: { width: 1440, height: 900 } });

const SCHEMES = ['light', 'dark'] as const;
const FOLDS = 'v2-8a-a-folds.html';
// Ticket 388 replaced these mockups' head pills (.cnt) and per-row bar; the head bars (HeadBars.tsx, tree-strip.spec.ts)
// replaced that strip: the crops compare everything else, with both right ends left out.
test.beforeEach(({ app }) => koRows(app)); // the ko/ mockups' 30 px rows and 29 px .q (ticket 1041 lane 1)
/** How many sessions a head's bars count (working, needs you, failed, done; idle ones have no bar). */
const counted = (head: import('@playwright/test').Locator) => head.locator(':scope > .hbars > .hb').evaluateAll((es) => es.reduce((n, e) => n + Number(e.getAttribute('data-n')), 0));
const GROUPS = 'v2-8a-groups.html';

/** v2-8a-a-folds section ①/②: nunchiro's worktrees lcfollow (your turn), v2-palette (working), v2-spaces (broken). */
async function rows(app: Page, core: Core, scheme: Scheme) {
  const p = repo(core, 'nunchiro');
  for (const b of ['lcfollow', 'v2-palette', 'v2-spaces']) worktree(core, p, b);
  await patchSnapshots(app, { lcfollow: { waiting: 'permission', text: 'npm install' }, 'v2-palette': { working: true }, 'v2-spaces': { failed: true } });
  await show(app, scheme);
  const grp = app.locator('.grp[data-project="nunchiro"]');
  await expect(grp.locator('.row.wt2')).toHaveCount(3);
  return grp;
}

for (const scheme of SCHEMES) {
  test.describe(`tree_rows_match_mockup (${scheme})`, { tag: '@chromium' }, () => {

    test('mockup_copied_and_hashed', async () => {
      const readme = fs.readFileSync(path.join(MOCKUPS, 'README.md'), 'utf8');
      for (const f of [FOLDS, GROUPS, 'hiderows-r6.html']) {
        const sha = createHash('sha256').update(fs.readFileSync(mockup(f))).digest('hex');
        expect(readme, `${f} row with its sha256`).toMatch(new RegExp(`\\| \`${f}\` \\|[^|]*(STYLE|TREEROWS|HIDEROWS)[^|]*\\| \`${sha}\` \\|`));
      }
    });

    // Ticket 1041 lane 4: the worktree, running and broken rows, the heads and the popped-out line follow the approved
    // docs/design/polish-1121 mockup (no rail, state light and word, 32 px heads, the quiet "new N"); their ko/ crops are
    // retired. tree-polish-1041.spec.ts measures the rows against the polish mockup.
  });
}

// FIDELITY BAR (needs 130): the five elements the coordinator found below the mockup. Each renders the mockup's own data
// (fixtures/fid-tree.ts) and asserts the mockup's own shape: mockup ② lumen's bar, ③ Trading's head and rows, ①'s
// clean-up line. Chromium only where a crop is compared; shapes are checked on both.
test.describe('fidelity bar: tree rows equal or better than the mockup', { tag: '@chromium' }, () => {

  // ② "내가 접은 프로젝트: 색 바 + 결정 대기 줄은 그대로 보임": the folded head's bars stay, full strength.
  test('folded_project_colour_strip', async ({ app, core }) => {
    const g = await mockupTree(app, core, 'light', false);
    await app.getByRole('button', { name: 'Collapse lumen', exact: true }).click();
    const head = g.locator('.grp[data-project="lumen"] > .row.head');
    // lumen has a waiting worktree and an idle main session: one bare orange bar (idle sessions have none).
    expect(await head.locator(':scope > .hbars > .hb').evaluateAll((es) => es.map((e) => [e.getAttribute('data-tone'), e.getAttribute('data-n')]))).toEqual([['need', '1']]);
    await expect(head.locator(':scope > .hbars')).toHaveCSS('opacity', '1');
    const bar = await head.locator(':scope > .hbars').boundingBox();
    expect(await head.boundingBox()).not.toBeNull();
    // The bar stays inside its row: no overflow past the row's right edge.
    const row = (await head.boundingBox())!;
    expect(bar!.x + bar!.width).toBeLessThanOrEqual(row.x + row.width);
  });

  // ③ "내가 접은 그룹: 프로젝트 전체를 합친 색 바, 대기 3개 이상이면 2줄 + '+N'": the folded group head carries the
  // merged strip and "N projects", and its waiting rows read "project · session", at most two, then "+N waiting".
  test('folded_group_strip_and_more', async ({ app, core }) => {
    const g = await mockupTree(app, core, 'light');
    const head = g.locator('> .row.ghead');
    // The summed bars: the group's two waiting worktrees (lumen and tide); their idle main sessions have no bar.
    await expect.poll(() => counted(head)).toBe(2);
    // "2 projects" after the counts, the mockup's muted ".d".
    await expect(head.locator('.d')).toHaveText('2 projects');
    // Waiting rows name the project and the session.
    await expect(g.locator('button.row.wt2[data-mark="need"]')).toHaveCount(2);
    const names = g.locator('.row.wt2 .n');
    await expect(names.first()).toContainText('lumen · backtest-runner');
    await expect(names.nth(1)).toContainText('tide · sealed-read-backend');
  });

  // A third waiting item, then: at most two rows and "+1 waiting" (the mockup's ".more").
  test('folded_group_two_rows_then_more', async ({ app, core }) => {
    const k = repo(core, 'lumen');
    for (const b of ['backtest-runner', 'broke', 'tests']) worktree(core, k, b);
    core.shell(k, 'main');
    seed(core, { op: 'group_create', name: 'Trading', project: k }, { op: 'fold', key: 'group:Trading', folded: true });
    await patchSnapshots(app, { 'backtest-runner': { waiting: 'permission' }, broke: { waiting: 'permission' }, tests: { waiting: 'permission' } });
    await show(app, 'light');
    const g = app.locator('.pgrp[data-group="Trading"]');
    await expect(g.locator('button.row.wt2[data-mark="need"]')).toHaveCount(2);
    await expect(g.locator('.more')).toHaveText('+1 waiting');
    // The bars count the three waiting sessions as one orange bar and "3"; the idle main session has none.
    expect(await counted(g.locator('> .row.ghead'))).toBe(3);
    await expect(g.locator('> .row.ghead .hb[data-tone="need"] .hbn')).toHaveText('3');
  });

  // ① "Ready to clean up (2) · Clean up…", now the green bar: merged worktrees leave the rows; its popover cleans them.
  test('cleanup_row_present', async ({ app, core }) => {
    await mockupTree(app, core, 'light', true, true);
    await show(app, 'light');
    const grp = app.locator('.grp[data-project="nunchiro"]');
    await expect(grp).toBeVisible();
    await expect(grp.locator('.cleanup')).toHaveCount(0);
    const done = grp.locator('> .row.head .hb[data-tone="done"]');
    await expect(done).toHaveAttribute('data-n', '2');
    await done.click();
    await expect(app.getByRole('dialog', { name: /^nunchiro · Done/ }).getByRole('button', { name: 'Clean 2 merged' })).toBeVisible();
  });

});

// The acceptance page: mockup and app, same data, light and dark, written to `.scratch/fid-tree/side/` for
// `.scratch/fid-tree/side-by-side.html`. The mockup's panes are its own drawing; `fixtures/fid-tree.ts` reproduces its
// data in the app, so the two sides show the same tree.
test('same_data_side_by_side', async ({ app, core, page }) => {
  const dir = path.resolve(import.meta.dirname, '../../.scratch/fid-tree2/round1-side');
  fs.mkdirSync(dir, { recursive: true });
  await mockupTree(app, core, 'light', true, true);
  const m = await page.context().newPage();
  await m.setViewportSize(page.viewportSize()!);
  for (const scheme of SCHEMES) {
    await show(app, scheme);
    // The merged chips arrive over the socket, so wait for the green bar they produce before the shot.
    await expect(app.locator('.grp[data-project="nunchiro"] > .row.head .hb[data-tone="done"]')).toBeVisible();
    await tree(app).screenshot({ path: path.join(dir, `app-${scheme}.png`), animations: 'disabled' });
    // The mockup draws both schemes on one page (`.pane.lt` and `.pane.dk`), so the scheme picks the pane, not the media.
    await m.goto(`file://${mockup(FOLDS)}`);
    await m.locator(scheme === 'dark' ? '.pane.dk' : '.pane:not(.dk)').first().screenshot({ path: path.join(dir, `mock-${scheme}.png`), animations: 'disabled' });
    for (const f of [`mock-${scheme}.png`, `app-${scheme}.png`]) expect(fs.statSync(path.join(dir, f)).size, f).toBeGreaterThan(2000);
  }
  await m.close();
});

// Gap 1 and gap 4 are the same row at the sidebar's real width: the button must stay one line, and the name must not be
// cut while the row still has room for it.
test.describe('fidelity bar: waiting rows at the real sidebar width', { tag: '@chromium' }, () => {

  // ④ "names_not_cut_early": "backtest-..." in a 240 px sidebar though the row has room for the whole name.
  test('names_not_cut_early', async ({ app, core }) => {
    const g = await mockupTree(app, core, 'light');
    await app.locator('.sbar.l').evaluate((e) => { (e as HTMLElement).style.width = '300px'; });
    const wide = await tree(app).evaluate((e) => e.getBoundingClientRect().width);
    // Under a folded group the row names its project too (mockup ③, "lumen · rehfix"); the whole of it must fit.
    for (const [name, shown] of [['backtest-runner', 'lumen · backtest-runner'], ['sealed-read-backend', 'tide · sealed-read-backend']] as const) {
      const n = g.locator('.row.wt2 .n', { hasText: name });
      await expect(n).toHaveText(shown);
      // Not ellipsised: the name itself fits its box (the project prefix is the one that gives way, to "tide ·").
      const [scroll, client, box] = await n.evaluate((e) => {
        const nm = e.querySelector('.nm') as HTMLElement;
        return [nm.scrollWidth, nm.clientWidth, Math.round(nm.getBoundingClientRect().width)];
      });
      expect(scroll, `${name} is cut to ${box}px at a ${Math.round(wide)}px sidebar`).toBeLessThanOrEqual(client + 1);
    }
  });
});

test.describe('micro headers and tooltip', () => {
  test('micro_headers_sentence_case', async ({ app, core }) => {
    core.shell(repo(core, 'lumen'), 'main');
    await show(app, 'light');
    const muted = await app.evaluate(() => {
      const e = document.createElement('i');
      e.style.color = 'var(--muted)';
      document.body.append(e);
      return getComputedStyle(e).color;
    });
    // With one Mac there is no machine header at all (tree-and-permissions spec §1.8).
    await expect(app.locator('.tree .mach')).toHaveCount(0);
    for (const [loc, text] of [[app.locator('.ph', { hasText: 'Projects' }), 'Projects']] as const) {
      await expect(loc).toBeVisible();
      const css = await loc.evaluate((e) => {
        const c = getComputedStyle(e);
        return { tt: c.textTransform, fs: c.fontSize, fw: c.fontWeight, color: c.color, ls: c.letterSpacing };
      });
      expect(css).toMatchObject({ tt: 'none', fs: '11px', fw: '600', color: muted, ls: 'normal' });
      expect((await loc.textContent())!).toContain(text);
    }
  });

  test('tooltip_bubble_matches_tip', async ({ app, core }) => {
    await rows(app, core, 'light');
    await icon(app, 'right', 'Decisions').hover();
    const tip = app.locator('.apptip');
    await expect(tip).toBeVisible();
    const css = await tip.evaluate((e) => {
      const c = getComputedStyle(e);
      // WebKit prints 12px x 1.45 as 17.400002px; a hundredth of a pixel is float noise, not a different line height.
      return { bg: c.backgroundColor, color: c.color, fs: c.fontSize, lh: `${Math.round(parseFloat(c.lineHeight) * 100) / 100}px`, pad: c.padding, r: c.borderRadius, shadow: c.boxShadow };
    });
    // Ticket 1041 lane 6 (N183, polish-1121 `.tip`): one tooltip look, ink --text with --panel text at 11 px on the float
    // shadow; it replaced the ko/v2-8a-a-folds.html .tip (12 px, --hov text, no shadow).
    expect(css).toEqual({ bg: 'rgb(35, 39, 43)', color: 'rgb(250, 251, 249)', // Stone Light's --text and --panel (the default light theme)
      fs: '11px', lh: '15.4px', pad: '4px 8px', r: '6px', shadow: 'rgba(0, 0, 0, 0.14) 0px 12px 32px 0px, rgba(0, 0, 0, 0.08) 0px 1px 3px 0px' });
    await expect(tip).toContainText('Decisions');
  });
});

test.describe('tree has no duplicate controls and passes axe', () => {
  /** A tree with every row kind: worktree rows in each state, a waiting row, a folded and an unfolded group. */
  async function everything(app: Page, core: Core, scheme: Scheme) {
    const g = await trading(app, core, scheme, false);
    const [a, b] = ['q1', 'q2'].map((n) => core.project(n));
    [a, b].forEach((d, i) => core.shell(d, `s${i}`));
    seed(core, { op: 'group_create', name: 'Archive', project: a }, { op: 'project_move', project: b, group: 'Archive' });
    return g;
  }

  test('nodup_tree', async ({ app, core }) => {
    await everything(app, core, 'light');
    await expect(app.locator('.tree button.row.wt2[data-mark="need"]').first()).toBeVisible();
    const dup = await app.locator('.tree .row, .tree .q').evaluateAll((els) =>
      els.flatMap((row) => {
        const acts = [...row.querySelectorAll<HTMLElement>('button:not(.n), [role=button]:not(.n)')].map((b) => (b.getAttribute('aria-label') ?? b.textContent ?? '').trim()).filter(Boolean);
        const text = (row.querySelector('.n')?.textContent ?? '').trim();
        const same = acts.filter((a, i) => acts.indexOf(a) !== i);
        // an icon plus a same-text button: a button whose label repeats the row's own visible text
        const echo = text ? acts.filter((a) => a === text && !row.matches('button')) : [];
        return [...same, ...echo].map((x) => `${(row as HTMLElement).className}: ${x}`);
      }),
    );
    expect(dup).toEqual([]);
  });

  for (const scheme of SCHEMES) {
    test(`axe_tree (${scheme})`, async ({ app, core }) => {
      await everything(app, core, scheme);
      const q = app.locator('.tree button.row.wt2[data-mark="need"]').first();
      await expect(q).toBeVisible();
      await q.hover(); // its tip showing
      await expect(q.locator('.tip')).toBeVisible();
      const r = await new AxeBuilder({ page: app }).include('.dock.l').analyze();
      expect(r.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(' ')).join(' | ')}`)).toEqual([]);
    });
  }
});
