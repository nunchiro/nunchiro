// Diff/Files redesign, narrow file card layout, and honest Open gating tests.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { buildDirGitMarks, type DirListing } from '../src/files/api';
import { THEMES } from '../src/themes/catalog/catalog.gen';
import { parseGhostty } from '../src/themes/ghostty';
import type { ThemePick } from '../src/themes/nunchiro';
import { append, chat, ChatCore, expect, openChat, rec, test } from './fixtures/chat/harness';

const git = (dir: string, ...args: string[]) =>
  execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'gc.auto=0', '-c', 'core.autocrlf=false', ...args], { encoding: 'utf8' });

function gitSession(core: ChatCore, before: Record<string, string>, after: Record<string, string> = {}) {
  const dir = core.project('redesign');
  git(dir, 'init', '-q');
  const writeAll = (files: Record<string, string>) => {
    for (const [p, body] of Object.entries(files)) {
      fs.mkdirSync(path.dirname(path.join(dir, p)), { recursive: true });
      fs.writeFileSync(path.join(dir, p), body);
    }
  };
  writeAll(before);
  git(dir, 'add', '-A');
  git(dir, 'commit', '-q', '-m', 'init');
  const s = core.chat('redesign');
  writeAll(after);
  return { dir, s };
}

const diffDock = (page: Page) => page.getByRole('complementary', { name: 'Diff' });
const openDiffDock = async (page: Page) => {
  await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true }).click();
  await expect(diffDock(page)).toBeVisible();
};
const openFilesDock = async (page: Page) => {
  await page.getByRole('button', { name: 'Files', exact: true }).click();
  await expect(page.getByRole('tree')).toBeVisible();
};

test('diff_all_files_default_one_file_viewed_fold_and_full_file_toggle', async ({ page, chatCore }) => {
  const longAlpha = Array.from({ length: 16 }, (_, i) => `const a${i + 1} = ${i + 1};`).join('\n') + '\n';
  const alphaAfter = longAlpha.replace('const a10 = 10;', 'const a10 = 99;');
  const { s } = gitSession(
    chatCore,
    {
      'src/alpha.ts': longAlpha,
      'src/beta.ts': 'export const beta = 1;\n',
    },
    {
      'src/alpha.ts': alphaAfter,
      'src/beta.ts': 'export const beta = 2;\n',
      'noise/untracked-1.txt': 'local noise 1\n',
      'noise/untracked-2.txt': 'local noise 2\n',
    },
  );
  await openChat(page, s.id);
  await openDiffDock(page);
  const dock = diffDock(page);

  // Default mode is continuous All files scroll with 1-click [All files | One file] and [Diff | Full file] toggles.
  const filesMode = dock.getByRole('group', { name: 'Diff files mode' });
  await expect(filesMode.getByRole('button', { name: 'All files' })).toHaveAttribute('aria-pressed', 'true');
  await expect(filesMode.getByRole('button', { name: 'One file' })).toHaveAttribute('aria-pressed', 'false');

  const contentMode = dock.getByRole('group', { name: 'Diff content mode' });
  await expect(contentMode.getByRole('button', { name: 'Diff', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(contentMode.getByRole('button', { name: 'Full file' })).toHaveAttribute('aria-pressed', 'false');

  // Both tracked files render in the continuous scroll; untracked noise is folded out of the default stack.
  const alpha = dock.getByRole('region', { name: 'Diff of src/alpha.ts' });
  const beta = dock.getByRole('region', { name: 'Diff of src/beta.ts' });
  await expect(alpha.locator('tr.add')).toContainText('const a10 = 99;');
  await expect(beta.locator('tr.add')).toContainText('export const beta = 2;');
  await expect(dock.getByRole('region', { name: 'Diff of noise/untracked-1.txt' })).toHaveCount(0);

  // Code area keeps at least 85% of the Diff panel height in compact mode (1-line selector, no 45% vertical list).
  const ratio = await dock.evaluate((el) => {
    const stack = el.querySelector('.dstack');
    if (!stack) return 0;
    return stack.getBoundingClientRect().height / el.getBoundingClientRect().height;
  });
  expect(ratio).toBeGreaterThanOrEqual(0.85);

  // Untracked files are collapsed by default inside the 1-line file selector popover.
  const pick = dock.locator('.dpick');
  await expect(pick).toBeVisible();
  await pick.click();
  const untrackedToggle = dock.locator('.dpop button[data-local-toggle]');
  await expect(untrackedToggle).toHaveAttribute('aria-expanded', 'false');
  await expect(untrackedToggle).toContainText('2');
  await untrackedToggle.click();
  await expect(untrackedToggle).toHaveAttribute('aria-expanded', 'true');
  await expect(dock.locator('.dpop [data-path="noise/untracked-1.txt"]')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dock.locator('.dpop')).toHaveCount(0);

  // Per-file Viewed fold collapses the file cleanly and updates the viewed counter (with untracked count beside it).
  await expect(dock.locator('[data-viewed-count]')).toHaveText('0/2 viewed · +2 untracked');
  const viewedAlpha = alpha.getByRole('checkbox', { name: 'Viewed' });
  await viewedAlpha.click();
  await expect(viewedAlpha).toHaveAttribute('aria-checked', 'true');
  await expect(alpha.locator('table.dl')).toHaveCount(0);
  await expect(dock.locator('[data-viewed-count]')).toHaveText('1/2 viewed · +2 untracked');
  // Expanding a viewed file via chevron keeps its Viewed checkmark and counter intact.
  await alpha.getByRole('button', { name: 'Expand src/alpha.ts' }).click();
  await expect(alpha.locator('tr.add')).toContainText('const a10 = 99;');
  await expect(viewedAlpha).toHaveAttribute('aria-checked', 'true');
  await expect(dock.locator('[data-viewed-count]')).toHaveText('1/2 viewed · +2 untracked');
  // Re-folding via chevron and clicking Expand all also preserves Viewed.
  await alpha.getByRole('button', { name: 'Collapse src/alpha.ts' }).click();
  await expect(alpha.locator('table.dl')).toHaveCount(0);
  await dock.getByRole('button', { name: 'Expand all' }).click();
  await expect(alpha.locator('tr.add')).toContainText('const a10 = 99;');
  await expect(viewedAlpha).toHaveAttribute('aria-checked', 'true');
  await expect(dock.locator('[data-viewed-count]')).toHaveText('1/2 viewed · +2 untracked');
  // Unchecking Viewed clears the mark and keeps it expanded.
  await viewedAlpha.click();
  await expect(viewedAlpha).toHaveAttribute('aria-checked', 'false');
  await expect(dock.locator('[data-viewed-count]')).toHaveText('0/2 viewed · +2 untracked');
  await expect(alpha.locator('tr.add')).toContainText('const a10 = 99;');

  // 1-click [Diff | Full file] shows unchanged context lines (e.g. line 1 & line 16) with changed lines tinted in place.
  await expect(alpha).not.toContainText('const a1 = 1;');
  await contentMode.getByRole('button', { name: 'Full file' }).click();
  await expect(contentMode.getByRole('button', { name: 'Full file' })).toHaveAttribute('aria-pressed', 'true');
  await expect(alpha).toContainText('const a1 = 1;');
  await expect(alpha).toContainText('const a16 = 16;');
  await expect(alpha.locator('tr.add')).toContainText('const a10 = 99;');
  await expect(alpha.locator('tr.del')).toContainText('const a10 = 10;');
  await contentMode.getByRole('button', { name: 'Diff', exact: true }).click();
  await expect(alpha).not.toContainText('const a1 = 1;');

  // 1-click [All files | One file] switches to single-file mode and steps with Next/Previous.
  await filesMode.getByRole('button', { name: 'One file' }).click();
  await expect(filesMode.getByRole('button', { name: 'One file' })).toHaveAttribute('aria-pressed', 'true');
  await expect(dock.locator('.dsec')).toHaveCount(1);
  await dock.getByRole('button', { name: 'Next file' }).click();
  await expect(beta.locator('tr.add')).toContainText('export const beta = 2;');
  await expect(dock.locator('.dsec')).toHaveCount(1);

  // Wide mode (>= 660px) shows a collapsible left file tree beside the code.
  await dock.evaluate((el) => {
    (el as HTMLElement).style.width = '720px';
  });
  await expect(dock.locator('.dmain[data-tree] .dtree')).toBeVisible();
  const treeToggle = dock.getByRole('button', { name: 'Toggle file tree' });
  await expect(treeToggle).toHaveAttribute('aria-pressed', 'true');
  await treeToggle.click();
  await expect(treeToggle).toHaveAttribute('aria-pressed', 'false');
  await expect(dock.locator('.dtree')).toHaveCount(0);
});

test('diff_rows_read_green_and_red_in_the_default_themes', async ({ page, chatCore }) => {
  const { s } = gitSession(chatCore, { 'a.ts': 'const x = 1;\n' }, { 'a.ts': 'const x = 2;\n' });
  await openChat(page, s.id);
  await openDiffDock(page);
  const dock = diffDock(page);
  await expect(dock.locator('tr.add').first()).toBeVisible();
  const panels = new Set<string>();
  for (const scheme of ['dark', 'light'] as const) {
    await page.emulateMedia({ colorScheme: scheme });
    await expect(page.locator('html')).toHaveCSS('color-scheme', new RegExp(scheme));
    // What the eye gets: the row's tint painted over the panel behind it, as sRGB bytes.
    const [panel, add, del] = await dock.evaluate((el) => {
      const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
      const panel = getComputedStyle(document.documentElement).getPropertyValue('--panel');
      const over = (paint: string) => {
        for (const p of [panel, paint]) (c.fillStyle = p), c.fillRect(0, 0, 1, 1);
        return [...c.getImageData(0, 0, 1, 1).data].slice(0, 3);
      };
      const bg = (row: string) => getComputedStyle(el.querySelector(row)!).backgroundColor;
      return [over(panel), over(bg('tr.add')), over(bg('tr.del'))];
    });
    panels.add(String(panel));
    expect.soft(add[1] - Math.max(add[0], add[2]), `${scheme} added row ${add}`).toBeGreaterThanOrEqual(10);
    expect.soft(del[0] - Math.max(del[1], del[2]), `${scheme} removed row ${del}`).toBeGreaterThanOrEqual(10);
  }
  expect(panels.size, 'both themes were measured').toBe(2);
});

test('diff_leaves_an_untracked_file_for_the_first_tracked_change', async ({ page, chatCore }) => {
  const { dir, s } = gitSession(chatCore, { 'src/a.ts': 'const a = 1;\n', 'src/b.ts': 'const b = 1;\n' }, { 'notes.txt': 'mine\n' });
  await openChat(page, s.id);
  await openDiffDock(page);
  const dock = diffDock(page);
  await expect(dock.locator('.dpick-nm')).toHaveText('notes.txt');
  // Nobody picked the untracked file: the first tracked change takes the view.
  fs.writeFileSync(path.join(dir, 'src/b.ts'), 'const b = 2;\n');
  await dock.getByRole('button', { name: 'Refresh Diff' }).click();
  await expect(dock.locator('.dpick-nm')).toHaveText('b.ts');
  await expect(dock.getByRole('region', { name: 'Diff of src/b.ts' })).toBeVisible();
  // A file the person picked stays.
  await dock.locator('.dpick').click();
  await dock.locator('.dpop button[data-local-toggle]').click();
  await dock.locator('.dpop [data-path="notes.txt"]').click();
  await expect(dock.locator('.dpick-nm')).toHaveText('notes.txt');
  fs.writeFileSync(path.join(dir, 'src/a.ts'), 'const a = 2;\n');
  await dock.getByRole('button', { name: 'Refresh Diff' }).click();
  await expect(dock.locator('[data-viewed-count]')).toContainText('0/2');
  await expect(dock.locator('.dpick-nm')).toHaveText('notes.txt');
});

test('files_three_tier_folder_colors_tinted_default_and_search', async ({ page, chatCore }) => {
  const { s } = gitSession(
    chatCore,
    {
      '.gitignore': '.scratch/\nnode_modules/\ntarget/\n',
      'src/app.ts': 'export const app = 1;\n',
      'src/deep/nested-target.ts': 'export const nested = true;\n',
      '.agents/config.toml': 'name = "a"\n',
      '.claude/settings.json': '{}\n',
      'README.md': '# hi\n',
    },
    {
      '.scratch/review.md': '# review\n',
      'node_modules/pkg/index.js': 'module.exports = 1;\n',
    },
  );

  const LATTE: ThemePick = { id: 'catalog:Catppuccin Latte', name: 'Catppuccin Latte', colors: parseGhostty(THEMES['Catppuccin Latte']) };
  await openChat(page, s.id);
  await openFilesDock(page);

  const filesAside = page.getByRole('complementary', { name: 'Files' });
  // Default folder style is Tinted.
  await expect(filesAside).toHaveAttribute('data-folders', 'tinted');

  const normalRow = filesAside.locator('.frow[data-path="src"]');
  const dotRow = filesAside.locator('.frow[data-path=".agents"]');
  const claudeRow = filesAside.locator('.frow[data-path=".claude"]');
  const ignDotRow = filesAside.locator('.frow[data-path=".scratch"]');
  const ignBuildRow = filesAside.locator('.frow[data-path="node_modules"]');

  await expect(normalRow).toHaveAttribute('data-tier', 'normal');
  await expect(dotRow).toHaveAttribute('data-tier', 'dot');
  await expect(claudeRow).toHaveAttribute('data-tier', 'dot');
  // Gitignored beats dot: .scratch starts with '.' AND is gitignored, so it MUST be tier 3 (ign).
  await expect(ignDotRow).toHaveAttribute('data-tier', 'ign');
  await expect(ignDotRow).toHaveAttribute('data-ign', '');
  await expect(ignBuildRow).toHaveAttribute('data-tier', 'ign');

  // .claude keeps its sunburst badge.
  await expect(claudeRow.locator('svg.fi-badge use')).toHaveAttribute('href', '#fi-claude');

  // All 3 tiers have distinct computed icon colors in Light, Dark, and Catppuccin Latte.
  const tierColors = () =>
    filesAside.evaluate((el) => {
      const col = (p: string) => getComputedStyle(el.querySelector(`.frow[data-path="${p}"] svg.fi`)!).color;
      return [col('src'), col('.agents'), col('.scratch')];
    });

  await page.evaluate(() => (document.documentElement.dataset.theme = 'light'));
  const lightCols = await tierColors();
  expect(new Set(lightCols).size).toBe(3);

  await page.evaluate(() => (document.documentElement.dataset.theme = 'dark'));
  const darkCols = await tierColors();
  expect(new Set(darkCols).size).toBe(3);

  await page.evaluate((theme) => {
    localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ themeMode: 'fixed', themeFixed: theme }));
  }, LATTE);
  await page.reload();
  await expect(page.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  if (!(await filesAside.isVisible())) await openFilesDock(page);
  await expect(normalRow).toBeVisible();
  const latteCols = await tierColors();
  expect(new Set(latteCols).size).toBe(3);

  // Chevrons style remains available as a toggle option.
  const styleBtn = filesAside.getByRole('button', { name: /Folder style/i });
  await styleBtn.click();
  await expect(filesAside).toHaveAttribute('data-folders', 'chevron');
  await expect(normalRow.locator('svg.fi')).toBeHidden();
  await styleBtn.click();
  await expect(filesAside).toHaveAttribute('data-folders', 'tinted');
  await expect(normalRow.locator('svg.fi')).toBeVisible();

  // Top Search files input filters cleanly including nested files and clears cleanly.
  const search = filesAside.getByRole('textbox', { name: 'Search files' });
  await expect(search).toBeVisible();
  await search.fill('nested-target');
  await expect(filesAside.locator('.frow[data-path="src/deep/nested-target.ts"]')).toBeVisible();
  await expect(filesAside.locator('.frow[data-path="README.md"]')).toHaveCount(0);
  // Pressing Enter on a search folder row must not toggle hidden expanded state.
  const searchSrc = filesAside.locator('.frow[data-path="src"]');
  await searchSrc.focus();
  await page.keyboard.press('Enter');
  await filesAside.getByRole('button', { name: 'Clear search' }).click();
  await expect(search).toHaveValue('');
  await expect(filesAside.locator('.frow[data-path="README.md"]')).toBeVisible();
  await expect(filesAside.locator('.frow[data-path="src"]')).toHaveAttribute('aria-expanded', 'false');
});

test('chat_file_card_honest_open_gating_gitignored_label_and_narrow_no_overlap', async ({ page, chatCore }) => {
  const { dir, s } = gitSession(
    chatCore,
    {
      '.gitignore': '.scratch/\n',
      'src/tracked.ts': 'export const a = 1;\n',
    },
    {
      'src/tracked.ts': 'export const a = 2;\n',
      '.scratch/reviews/very-long-review-document-name.md': '# Scratch Review\n\nInside the session folder.\n',
    },
  );
  const scratchFull = path.join(dir, '.scratch/reviews/very-long-review-document-name.md');
  const trackedFull = path.join(dir, 'src/tracked.ts');
  const outsideFull = ['', 'Users', 'someone', 'Desktop', 'outside-secret-note.md'].join('/');
  const at = (r: object) => ({ ...r, cwd: s.cwd });

  append(
    s.file,
    at(rec.user('write review and edit tracked')),
    at(rec.use('w1', 'Write', { file_path: scratchFull, content: '# Scratch Review\n\nInside the session folder.\n' })),
    at(rec.result('w1', `File created at: ${scratchFull}`, { toolUseResult: { type: 'create', filePath: scratchFull, content: '# Scratch Review\n\nInside the session folder.\n', structuredPatch: [] } })),
    ...rec.edit('e1', trackedFull, ['-export const a = 1;', '+export const a = 2;']).map(at),
    at(rec.use('w2', 'Write', { file_path: outsideFull, content: '# Outside\n' })),
    at(rec.result('w2', `File created at: ${outsideFull}`, { toolUseResult: { type: 'create', filePath: outsideFull, content: '# Outside\n', structuredPatch: [] } })),
    at(rec.assistant('Updated files.')),
    at(rec.end()),
  );

  await openChat(page, s.id);
  const card = chat(page, s.id).locator('.chcard');
  await expect(card).toHaveCount(1);

  // 1. Gitignored .scratch file inside session folder: labeled honestly as Gitignored AND Open works -> Preview in single right slot.
  const scratchLi = card.locator('li').filter({ has: page.locator(`.frow[data-path="${scratchFull}"]`) });
  await expect(scratchLi).toHaveAttribute('data-ignored', '');
  await expect(scratchLi.locator('.ch-chip[data-kind="ignored"]')).toHaveText('Gitignored');
  const scratchOpen = scratchLi.getByRole('button', { name: 'Open' });
  await expect(scratchOpen).toBeVisible();
  await scratchOpen.click();
  await expect(page.locator('.sbar.r .preview .pv-body h1')).toHaveText('Scratch Review');

  // 2. Truly outside file: NEVER offers a clickable Open button and NEVER opens a blank Preview or Diff pane.
  const outsideLi = card.locator('li').filter({ has: page.locator(`.frow[data-path="${outsideFull}"]`) });
  await expect(outsideLi).toHaveAttribute('data-outside', '');
  await expect(outsideLi.getByRole('button', { name: 'Open' })).toHaveCount(0);
  await expect(outsideLi.locator('.frow')).toHaveAttribute('aria-disabled', 'true');

  // 3. Narrow card (260px): zero overlap between filename, chips, Open button, and +/- counts.
  await card.evaluate((el) => (el.style.width = '260px'));
  for (const li of await card.locator('li').all()) {
    const rects = await li.evaluate((rowEl) => {
      const items = [...rowEl.querySelectorAll('.frow .p, .ch-chip, .af-chip.open, .n, .add, .del')]
        .filter((el) => {
          const r = el.getBoundingClientRect();
          return r.width > 0 && r.height > 0;
        })
        .map((el) => {
          const r = el.getBoundingClientRect();
          return { cls: el.className, x1: r.left, y1: r.top, x2: r.right, y2: r.bottom };
        });
      // Ignore parent/child containment (.n contains .add/.del)
      const leaves = items.filter((a) => !items.some((b) => b !== a && b.x1 >= a.x1 && b.y1 >= a.y1 && b.x2 <= a.x2 && b.y2 <= a.y2));
      const overlaps: string[] = [];
      for (let i = 0; i < leaves.length; i++) {
        for (let j = i + 1; j < leaves.length; j++) {
          const a = leaves[i];
          const b = leaves[j];
          const ox = Math.min(a.x2, b.x2) - Math.max(a.x1, b.x1);
          const oy = Math.min(a.y2, b.y2) - Math.max(a.y1, b.y1);
          if (ox > 1 && oy > 1) overlaps.push(`${a.cls} vs ${b.cls} (${ox.toFixed(1)}x${oy.toFixed(1)})`);
        }
      }
      return overlaps;
    });
    expect(rects).toEqual([]);
  }

  // 4. Clicking an in-session file row passes the exact file path to Diff (Turn files focused).
  const trackedBtn = card.locator(`.frow[data-path="${trackedFull}"]`);
  await trackedBtn.click();
  const dock = diffDock(page);
  await expect(dock).toBeVisible();
  await expect(dock.getByRole('radio', { name: 'Turn files' })).toHaveAttribute('aria-checked', 'true');
  await expect(dock.getByRole('region', { name: 'Diff of src/tracked.ts' })).toBeVisible();
});

test('diff_viewed_resets_on_file_change_and_full_file_too_large_note', async ({ page, chatCore }) => {
  const { dir, s } = gitSession(
    chatCore,
    { 'src/alpha.ts': 'export const v = 1;\n' },
    { 'src/alpha.ts': 'export const v = 2;\n' },
  );
  // Intercept file_read for src/alpha.ts so we can deterministically verify the too_large note in Full file mode.
  const pendingFileReads = new Set<number>();
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op === 'file_read' && msg?.request?.path === 'src/alpha.ts' && typeof msg.id === 'number') {
        pendingFileReads.add(msg.id);
      }
      server.send(m);
    });
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (typeof msg?.id === 'number' && pendingFileReads.delete(msg.id)) {
        ws.send(JSON.stringify({ id: msg.id, response: { Ok: { kind: 'large', size: 5_000_000, too_large: true, text: null } } }));
        return;
      }
      ws.send(m);
    });
  });

  await openChat(page, s.id);
  await openDiffDock(page);
  const dock = diffDock(page);
  const alpha = dock.getByRole('region', { name: 'Diff of src/alpha.ts' });

  // No untracked files -> plain viewed counter without untracked suffix.
  await expect(dock.locator('[data-viewed-count]')).toHaveText('0/1 viewed');
  const viewedAlpha = alpha.getByRole('checkbox', { name: 'Viewed' });
  await viewedAlpha.click();
  await expect(viewedAlpha).toHaveAttribute('aria-checked', 'true');
  await expect(alpha.locator('table.dl')).toHaveCount(0);
  await expect(dock.locator('[data-viewed-count]')).toHaveText('1/1 viewed');

  // Modifying the file on disk and refreshing clears Viewed and unfolds the file to show the new change.
  fs.writeFileSync(path.join(dir, 'src/alpha.ts'), 'export const v = 3;\nexport const extra = true;\n');
  await dock.getByRole('button', { name: 'Refresh' }).click();
  await expect(viewedAlpha).toHaveAttribute('aria-checked', 'false');
  await expect(dock.locator('[data-viewed-count]')).toHaveText('0/1 viewed');
  await expect(alpha.locator('tr.add')).toContainText(['export const v = 3;', 'export const extra = true;']);

  // Switching to Full file mode when file_read returns too_large renders a calm inline note and falls back to Diff.
  await dock.getByRole('group', { name: 'Diff content mode' }).getByRole('button', { name: 'Full file' }).click();
  await expect(alpha.locator('.dfull-note')).toHaveText('File is too large for Full file view; showing Diff instead.');
  await expect(alpha.locator('tr.add').first()).toContainText('export const v = 3;');
});

test('files_dir_git_marks_priority_and_ignored', () => {
  const mk = (name: string, kind: string, git: string | null, ignored = false) => ({ name, kind, size: 0, ignored, git });
  const map = new Map<string, DirListing>([
    [
      '',
      [
        mk('src', 'dir', null),
        mk('docs', 'dir', null),
        mk('ign', 'dir', null, true),
      ],
    ],
    [
      'src',
      [
        mk('a.ts', 'file', 'M'),
        mk('b.ts', 'file', 'D'), // must NOT overwrite M
        mk('c.ts', 'file', 'R'), // must NOT overwrite M
        mk('sub', 'dir', null),
      ],
    ],
    ['src/sub', [mk('new.ts', 'file', 'A'), mk('local.ts', 'file', '?')]],
    ['docs', [mk('u.md', 'file', '?'), mk('ignored.md', 'file', 'M', true)]],
    ['ign', [mk('secret.ts', 'file', 'M')]],
  ]);
  const marks = buildDirGitMarks(map);
  expect(marks.get('src')).toBe('M');
  expect(marks.get('src/sub')).toBe('A');
  expect(marks.get('docs')).toBe('?');
  expect(marks.has('ign')).toBe(false);
});
