// Page-free design foundation ratchets (no browser, no core):
// 1. Bans `color: var(--faint)` on any non-SVG text/container selector across web/src/**/*.css.
// 2. Bans `font-size: calc(...)` across web/src/**/*.css.
// 3. Bans dead `--traffic-light-x`/`--traffic-light-y` tokens and direct `backdrop-filter: var(--glass-blur)` bypasses.
// 4. Locks Design Book v0.5 token sync in web/src/book-tokens.css and web/src/themes/nunchiro.ts.
// 5. Locks Design Book M04 Idle/Resting icon (`#st-idle`) and proves all contrast pairs in docs/design/design-book/index.html pass.
// 6. Enforces that every user-facing `Settings > <Title>` reference across web, Rust, and guides names a live Settings rail page.
// 7. Bans `arcspin` outside its keyframes (styles.css) and PlanStrip (chat/plan-strip.css), and any `var(--x)`, with or
//    without a fallback, when `--x` is defined nowhere in web/src.
// 8. Locks the HIG polish rules that CSS alone carries: contrast of dimmed or disabled text, focus rings, the Design Book switch,
//    the 24px target floor and the long machine name.
import { expect, test } from '@playwright/test';
import { readdirSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { findStaleRailTitlesInText, liveRailTitles, scanRepoForStaleRailTitles, stripRustComments, stripTsComments } from './settings-rail-titles';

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

test('settings_rail_title_parser_self_test: accepts live rail paths and rejects stale Settings > titles', () => {
  const live = new Set(liveRailTitles(REPO).values());
  expect(live.size).toBe(21);
  expect(live.has('Extensions')).toBe(true);
  expect(live.has('Nunchiro plugins')).toBe(true);
  expect(live.has('Keyboard')).toBe(true);
  expect(live.has('Git & worktrees')).toBe(true);
  expect(live.has('Phone & web access')).toBe(false);

  const validSamples = [
    'Change keys in Settings > Keyboard',
    'Turn on in Settings > Layout > Widgets',
    'Fix the script in Settings › Git & worktrees, then retry.',
    'Runs with the mode in Settings > Permissions & Approvals and its lock.',
    'Update Nunchiro there (Settings > Machines shows the command).',
    'Turn it off in Settings > Nunchiro plugins.',
    'Allow notifications in System Settings > Notifications > Nunchiro.',
    'Turn on Remote Login in macOS Settings > General > Sharing.',
  ].join('\n');
  expect(findStaleRailTitlesInText('valid.txt', validSamples, live)).toEqual([]);

  const staleSamples = [
    'no split key bound (Settings > Keys)',
    'edit in Settings > Skills & hooks.',
    'open Settings > Phone & web access',
    'set Settings > Git & Worktrees > Folder for new worktrees',
    'Open Settings › Git',
    'turned off in Settings -> Accounts.',
    'press Run check on its row in Settings → Agents',
    'review and turn it on in Settings > Plugins (or CLI)',
    'Codex resets are off (Settings > Accounts & Usage > Show Codex resets)',
  ].join('\n');
  const stale = findStaleRailTitlesInText('stale.txt', staleSamples, live);
  expect(stale.map((h) => `${h.line}:${h.segment}`)).toEqual([
    '1:Keys',
    '2:Skills & hooks',
    '3:Phone & web access',
    '4:Git & Worktrees',
    '5:Git',
    '6:Accounts',
    '7:Agents',
    '8:Plugins',
    '9:Accounts & Usage',
  ]);

  // Comments in TS and Rust are ignored without shifting reported line numbers (including after regex/char quotes).
  const tsSample = 'const re = /[^\'"<>]+/g;\n// old Settings > Keys\nconst ok = "Settings > Keyboard";\nconst bad = "Settings > Keys";\n';
  expect(findStaleRailTitlesInText('sample.ts', stripTsComments(tsSample), live).map((h) => `${h.line}:${h.segment}`)).toEqual([
    '4:Keys',
  ]);
  const rsSample = 'let q = \'"\';\n/* old Settings > Plugins */\nconst A: &str = "Settings > Extensions";\nconst B: &str = "Settings > Plugins";\n';
  expect(findStaleRailTitlesInText('sample.rs', stripRustComments(rsSample), live).map((h) => `${h.line}:${h.segment}`)).toEqual([
    '4:Plugins',
  ]);
});

// Two refusals that still say the old name of Model routing. Their files change in another branch at the same time, so
// the new name follows after it; the window shows `autoUse.offRefusal` for the first one. Exact on purpose: a corrected
// line fails here too, and then its entry goes.
const RENAME_LATER = [
  'crates/nunchiro-core/src/accounts/auto.rs: Staffing',
  'crates/nunchiro-core/src/sessions/launch_plan/auto_tests.rs: Staffing',
  'crates/nunchiro-core/src/sessions/launch_plan/table.rs: Staffing',
  'web/src/errors-groups.ts: Staffing',
];
test('settings_rail_titles_match_live_nav: every Settings > <Title> across web, Rust, and guides names a live rail page', () => {
  const stale = scanRepoForStaleRailTitles(REPO);
  const at = stale.map((h) => `${h.file}:${h.line}`).join(', ');
  expect(stale.map((h) => `${h.file}: ${h.segment}`).sort(), at).toEqual(RENAME_LATER);
});

test('arcspin_runs_only_in_plan_strip: no other stylesheet may animate with it', () => {
  const bad: string[] = [];
  for (const file of cssFiles(SRC)) {
    const rel = relative(SRC, file);
    if (rel === 'chat/plan-strip.css') continue;
    stripComments(readFileSync(file, 'utf8')).split('\n').forEach((line, i) => {
      if (rel === 'styles.css' && /@keyframes\s+arcspin\b/.test(line)) return; // the one keyframes rule
      if (/\barcspin\b/.test(line)) bad.push(`${rel}:${i + 1}: ${line.trim()} (Design Book rule 7: only PlanStrip spins)`);
    });
  }
  expect(bad).toEqual([]);
  // The one keyframes rule stays in styles.css, and PlanStrip keeps spinning with it.
  const keyframes = cssFiles(SRC).filter((f) => /@keyframes\s+arcspin\b/.test(stripComments(readFileSync(f, 'utf8'))));
  expect(keyframes.map((f) => relative(SRC, f))).toEqual(['styles.css']);
  expect(rule('chat/plan-strip.css', '.pstrip .arc')).toMatch(/animation:\s*arcspin\b/);
});

/** Pairs that were undefined before the guard and sit outside the polish pass. Remove an entry when its file is fixed;
 *  a new undefined token never belongs here. */
const KNOWN_UNDEFINED = new Set([
  'bots/templates.css --fg',
  'chat/chat.css --dim',
  'chat/chat.css --border',
  'settings/shell/shell.css --warn-bg',
  'settings/shell/shell.css --err-bg',
  'settings/shell/shell.css --err',
  // Read with a fallback, set nowhere: the fallback is the only value that ever applies.
  'tree/tree.css --depth',
  'bots/bots.css --sp-24',
]);

function sourceFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? sourceFiles(join(dir, e.name)) : /\.(css|tsx?)$/.test(e.name) ? [join(dir, e.name)] : [],
  );
}

/** Every custom property web/src declares: `--x:` in a stylesheet or source file, or a quoted `'--x'` key that code sets at run
 *  time (style={{ '--x': v }}, setProperty('--x', v), a derived token map). A commented-out declaration does not count. */
function declaredVars(files: Record<string, string>): Set<string> {
  const defined = new Set<string>();
  for (const [name, raw] of Object.entries(files)) {
    const text = name.endsWith('.css') ? stripComments(raw) : stripTsComments(raw);
    for (const m of text.matchAll(/(--[\w-]+)\s*:/g)) defined.add(m[1]);
    for (const m of text.matchAll(/['"`](--[\w-]+)['"`]/g)) defined.add(m[1]);
  }
  return defined;
}

/** Each `var(--x)` or `var(--x, fallback)` in `css` (file name -> text) whose `--x` is declared nowhere. A fallback does not
 *  excuse it: a name that nothing sets is a typo or a deleted token, and the fallback hides that. */
function undefinedVars(css: Record<string, string>, defined: Set<string>, known = new Set<string>()): string[] {
  const bad: string[] = [];
  for (const [rel, text] of Object.entries(css)) {
    stripComments(text).split('\n').forEach((line, i) => {
      for (const m of line.matchAll(/var\(\s*(--[\w-]+)\s*[,)]/g)) {
        if (!defined.has(m[1]) && !known.has(`${rel} ${m[1]}`)) bad.push(`${rel}:${i + 1}: ${m[1]} is declared nowhere in web/src`);
      }
    });
  }
  return bad;
}

test('undefined_css_variable_lint_self_test: a var() of a name nothing declares is caught, with or without a fallback', () => {
  const defined = declaredVars({
    'a.css': '.a { --known: 1px; color: var(--known); } /* --ghost: 2px; */',
    'b.tsx': "const s = { '--from-code': 1 }; el.style.setProperty('--set-at-run-time', v);",
  });
  expect([...defined].sort()).toEqual(['--from-code', '--known', '--set-at-run-time']);
  const css = {
    'ok.css': '.a { margin: var(--known) var(--from-code) var(--set-at-run-time, 1px); }',
    'bad.css': '.a { color: var(--does-not-exist); }\n.b { color: var(--typo-with-fallback, red); }\n.c { color: var(--ghost); }\n.d { color: var(--outer-ghost, var(--known)); }',
  };
  expect(undefinedVars(css, defined)).toEqual([
    'bad.css:1: --does-not-exist is declared nowhere in web/src',
    'bad.css:2: --typo-with-fallback is declared nowhere in web/src',
    'bad.css:3: --ghost is declared nowhere in web/src',
    'bad.css:4: --outer-ghost is declared nowhere in web/src',
  ]);
  expect(undefinedVars(css, defined, new Set(['bad.css --outer-ghost', 'bad.css --ghost', 'bad.css --does-not-exist', 'bad.css --typo-with-fallback']))).toEqual([]);
});

test('no_undefined_css_variable: every var(--x) in web/src/**/*.css names a custom property that web/src declares', () => {
  const sources = Object.fromEntries(sourceFiles(SRC).map((f) => [relative(SRC, f), readFileSync(f, 'utf8')]));
  const css = Object.fromEntries(Object.entries(sources).filter(([name]) => name.endsWith('.css')));
  expect(undefinedVars(css, declaredVars(sources), KNOWN_UNDEFINED)).toEqual([]);
});

/** The declarations of every rule in `file` (under web/src) whose selector list holds `selector`, as one line. */
function rule(file: string, selector: string): string {
  const norm = (s: string) => s.replace(/\s+/g, ' ').trim();
  const hit = blocksOf(readFileSync(join(SRC, file), 'utf8')).filter((b) => b.selector.split(',').map(norm).includes(norm(selector)));
  expect(hit, `${file}: no rule for ${selector}`).not.toHaveLength(0);
  return hit.map((b) => norm(b.body)).join(' ');
}
const decl = (body: string, prop: string) => new RegExp(`(?:^|[;\\s])${prop}\\s*:\\s*([^;]+)`).exec(body)?.[1].trim();

test('hig_dimmed_and_disabled_text_keeps_aa_contrast', () => {
  // An open project dims the bar glyphs only; the counts stay at full strength in --muted.
  const dimBars = blocksOf(readFileSync(join(SRC, 'tree/tp2.css'), 'utf8')).filter((b) => b.selector.trim() === '.hbars[data-dim]' && /(^|[;\s])opacity\s*:/.test(b.body));
  expect(dimBars.map((b) => b.selector)).toEqual([]);
  expect(decl(rule('tree/tp2.css', '.hbars[data-dim] .hb > i'), 'opacity')).toBe('0.4');
  const count = rule('tree/tp2.css', '.hbars[data-dim] .hbn');
  expect(decl(count, 'color')).toBe('var(--muted)');
  expect(decl(count, 'opacity')).toBe('1');
  // A stale AGY quota pill is not faded; a dashed edge says it is cached.
  const fade = blocksOf(readFileSync(join(SRC, 'usage/usage-v4.css'), 'utf8')).filter((b) => /\.is-stale\b/.test(b.selector) && /(^|[;\s])opacity\s*:/.test(b.body));
  expect(fade.map((b) => b.selector)).toEqual([]);
  expect(decl(rule('usage/usage-v4.css', '.usage4 .u5-prov-quota.is-stale .u5-prov-quota-chip'), 'outline')).toMatch(/dashed/);
  // The reason a machine cannot start and the Inspector's disabled branch and PR lines are information, not decoration.
  expect(decl(rule('tree/tp2.css', ".loc-target[aria-disabled='true']"), 'opacity')).toBe('1');
  expect(decl(rule('inspector/inspector.css', '.insp-line:disabled'), 'opacity')).toBe('1');
});

test('hig_picker_menu_rows_draw_a_keyboard_ring_that_the_checked_fill_does_not_hide', () => {
  const css = stripComments(readFileSync(join(SRC, 'picker/picker.css'), 'utf8'));
  // `outline: none` may sit only on a `:focus:not(:focus-visible)` rule, or it hides the :focus-visible ring (same specificity, later).
  for (const blk of blocksOf(css)) {
    if (!/outline\s*:\s*none/.test(blk.body) || !/menuitem/.test(blk.selector)) continue;
    for (const sel of blk.selector.split(',').map((x) => x.trim())) expect(sel, `picker.css:${blk.line}`).toContain(':not(:focus-visible)');
  }
  for (const role of ['menuitem', 'menuitemradio', 'menuitemcheckbox']) {
    expect(decl(rule('picker/picker.css', `.pk-menu [role='${role}']:focus-visible`), 'outline'), role).toMatch(/solid var\(--focus-ring\)/);
  }
});

test('hig_inspector_switch_matches_the_design_book_switch', () => {
  expect(decl(rule('inspector/inspector.css', '.insp-switch::before'), 'background')).toBe('var(--tint-3)');
  expect(decl(rule('inspector/inspector.css', '.insp-switch::before'), 'box-shadow')).toBe('var(--ring-faint)');
  expect(decl(rule('inspector/inspector.css', ".insp-switch[aria-checked='true']::before"), 'background')).toBe('var(--accent-fill)');
  expect(decl(rule('inspector/inspector.css', ".insp-switch[aria-checked='true']::after"), 'background')).toBe('var(--on-primary)');
});

test('hig_small_targets_reach_the_24px_floor', () => {
  expect(decl(rule('usage/usage-v4.css', '.usage4 .u5-spot-clear'), 'min-height')).toBe('var(--hit)');
  expect(decl(rule('machines/machines.css', '.mach-lab button'), 'min-height')).toBe('var(--hit)');
  expect(decl(rule('machines/machines.css', '.mach-lab button'), 'min-width')).toBe('var(--hit)');
  expect(decl(rule('tree/tp2.css', '.hpop-more'), 'min-height')).toBe('var(--hit)');
});

test('hig_long_machine_name_is_cut_and_the_path_column_stays', () => {
  expect(decl(rule('tree/tp2.css', '.loc-row'), 'grid-template-columns')).toBe('var(--sp-12) fit-content(50%) minmax(0, 1fr) auto');
  const name = rule('tree/tp2.css', '.loc-mname');
  expect(decl(name, 'min-width')).toBe('0');
  expect(decl(name, 'overflow')).toBe('hidden');
  expect(decl(name, 'text-overflow')).toBe('ellipsis');
});
