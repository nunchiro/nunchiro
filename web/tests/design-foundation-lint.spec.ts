// Page-free design foundation ratchets (no browser, no core):
// 1. Bans `color: var(--faint)` on any non-SVG text/container selector across web/src/**/*.css.
// 2. Bans `font-size: calc(...)` across web/src/**/*.css.
// 3. Bans dead `--traffic-light-x`/`--traffic-light-y` tokens and direct `backdrop-filter: var(--glass-blur)` bypasses.
// 4. Locks Design Book v0.5 token sync in web/src/book-tokens.css and web/src/themes/nunchiro.ts.
// 5. Locks Design Book M04 Idle/Resting icon (`#st-idle`) and proves all contrast pairs in docs/design/design-book/index.html pass.
import { expect, test } from '@playwright/test';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const REPO = fileURLToPath(new URL('../..', import.meta.url));
const SRC = join(REPO, 'web/src');

function cssFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? cssFiles(join(dir, e.name)) : e.name.endsWith('.css') ? [join(dir, e.name)] : [],
  );
}

/** Strips CSS block comments while preserving line count so reported line numbers stay accurate. */
function stripComments(css: string): string {
  return css.replace(/\/\*[\s\S]*?\*\//g, (m) => m.replace(/[^\n]/g, ' '));
}

/** Extracts top-level and nested `{ ... }` declaration blocks with their selector headers and start line numbers. */
function blocksOf(css: string): { selector: string; body: string; line: number }[] {
  const clean = stripComments(css);
  const out: { selector: string; body: string; line: number }[] = [];
  const stack: { selector: string; start: number }[] = [];
  let bufStart = 0;
  for (let i = 0; i < clean.length; i++) {
    const c = clean[i];
    if (c === '{') {
      const selector = clean.slice(bufStart, i).trim();
      stack.push({ selector, start: i + 1 });
      bufStart = i + 1;
    } else if (c === '}') {
      const top = stack.pop();
      if (top && !top.selector.startsWith('@')) {
        const body = clean.slice(top.start, i);
        if (!body.includes('{')) {
          const line = clean.slice(0, top.start).split('\n').length;
          out.push({ selector: top.selector, body, line });
        }
      }
      bufStart = i + 1;
    } else if (c === ';' && stack.length > 0) {
      // Keep scanning inside declaration block; selector buffer resets only on block boundaries.
    }
  }
  return out;
}

test('no_faint_text_color: color: var(--faint) is banned on non-SVG text selectors across web/src/**/*.css', () => {
  const bad: string[] = [];
  for (const file of cssFiles(SRC)) {
    const rel = relative(SRC, file);
    for (const blk of blocksOf(readFileSync(file, 'utf8'))) {
      if (!/(?:^|[;\s])color\s*:\s*var\(\s*--faint\s*\)/.test(blk.body)) continue;
      const sels = blk.selector.split(',').map((s) => s.trim()).filter(Boolean);
      const nonSvg = sels.filter((s) => !/\bsvg(?:\.[a-z0-9_-]+|\[[^\]]+\])*$/i.test(s));
      if (nonSvg.length > 0) {
        bad.push(`${rel}:${blk.line} (${nonSvg.join(', ')}): use var(--muted) for text; --faint is 3:1 marks/edges/SVG icons only`);
      }
    }
  }
  expect(bad).toEqual([]);
});

test('no_calc_font_size: font-size: calc(...) is banned across web/src/**/*.css', () => {
  const bad: string[] = [];
  for (const file of cssFiles(SRC)) {
    const rel = relative(SRC, file);
    const lines = stripComments(readFileSync(file, 'utf8')).split('\n');
    lines.forEach((line, idx) => {
      if (/font-size\s*:[^;]*calc\(/i.test(line)) {
        bad.push(`${rel}:${idx + 1}: ${line.trim()}`);
      }
    });
  }
  expect(bad).toEqual([]);
});

test('no_dead_traffic_light_tokens_or_glass_blur_bypass', () => {
  const bad: string[] = [];
  for (const file of [...cssFiles(SRC), join(REPO, 'docs/design/design-book/tokens.css')]) {
    const rel = relative(REPO, file);
    const clean = stripComments(readFileSync(file, 'utf8'));
    if (/--traffic-light-[xy]\b/.test(clean)) bad.push(`${rel}: dead --traffic-light-x/y token`);
    if (file.startsWith(SRC) && /backdrop-filter\s*:[^;]*var\(\s*--glass-blur\s*\)/.test(clean)) {
      bad.push(`${rel}: backdrop-filter must reference var(--glass-filter), not var(--glass-blur)`);
    }
  }
  expect(bad).toEqual([]);
});

test('v05_book_tokens_and_nunchiro_sync: app tokens match Design Book v0.5 and preserve Reduce Transparency and PlanStrip spin', () => {
  const bookTokens = readFileSync(join(SRC, 'book-tokens.css'), 'utf8');
  const nunchiroTs = readFileSync(join(SRC, 'themes/nunchiro.ts'), 'utf8');
  for (const token of [
    '--graphite-950: #101114;',
    '--graphite-900: #16181c;',
    '--graphite-850: #1d2026;',
    '--graphite-800: #262a32;',
    '--glass-chrome: rgb(16 17 20 / 0.6);',
    '--glass-float: rgb(29 32 38 / 0.8);',
    '--tool-cmd: var(--indigo-600);',
    '--tool-skill: var(--terracotta-600);',
    '--tool-plugin: var(--teal-600);',
    '--tool-mcp: var(--violet-600);',
    '--tool-cmd: var(--indigo-300);',
    '--tool-skill: var(--terracotta-300);',
    '--tool-plugin: var(--teal-300);',
    '--tool-mcp: var(--violet-300);',
    '--status-mark: 14px;',
    '--bar-urgent: 3.5px;',
    '--bar-work: 2.5px;',
    '--bar-calm: 2px;',
    '--streamline-h: 1.5px;',
    ':root[data-reduce-transparency]',
    '--motion-spin: var(--dur-spin);',
  ]) {
    expect(bookTokens, `book-tokens.css missing ${token}`).toContain(token);
  }
  expect(nunchiroTs).toContain('background = #16181c');
  expect(nunchiroTs).toContain('cursor-text = #16181c');
  expect(nunchiroTs).toContain('palette = 0=#262a32');
});

test('design_book_m04_idle_icon_and_all_contrast_pairs_pass', () => {
  const html = readFileSync(join(REPO, 'docs/design/design-book/index.html'), 'utf8');
  const readme = readFileSync(join(REPO, 'docs/design/design-book/README.md'), 'utf8');
  expect(html).toContain(
    '<symbol id="st-idle" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M9.6 12.2A5.2 5.2 0 0 1 6.2 3.4a5.4 5.4 0 1 0 3.4 8.8Z"/><path d="M9.2 6h2.4l-2.4 2.6h2.4"/><path d="M11.4 2.6h2.1l-2.1 2.3h2.1" stroke-width="1.25"/></symbol>',
  );
  expect(readme).toContain('Idle / Resting');
  expect(readme).toContain('M04');

  // Evaluate the book's contrast-check script up to its module.exports line and verify every pair across all 4 themes.
  const scriptMatch = html.match(/<script>([\s\S]*?if \(typeof module !== 'undefined'\) module\.exports = [^;]+;)/);
  expect(scriptMatch, 'design book script block found').not.toBeNull();
  const sandbox: { module: { exports: Record<string, unknown> } } = { module: { exports: {} } };
  vm.runInNewContext(scriptMatch![1], sandbox);
  const { THEMES, pairs } = sandbox.module.exports as {
    THEMES: { name: string; t: Record<string, string> }[];
    pairs: (t: Record<string, string>) => { label: string; fg: string; bg: string; min: number; r: number }[];
  };
  expect(THEMES.length).toBe(4);
  const failures: string[] = [];
  let total = 0;
  for (const th of THEMES) {
    for (const p of pairs(th.t)) {
      total++;
      if (p.r < p.min) failures.push(`${th.name}: ${p.label} ${p.r.toFixed(2)} < ${p.min}`);
    }
  }
  expect(total).toBeGreaterThan(200);
  expect(failures).toEqual([]);
});
