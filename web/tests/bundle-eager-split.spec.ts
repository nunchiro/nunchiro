// Phase 4 p15 Track A: verify eager startup JS and CSS in the built index.html exclude the lazy-split
// Markdown/KaTeX, SettingsView and THIRD_PARTY_NOTICES chunks.
import fs from 'node:fs';
import path from 'node:path';
import { test, expect } from '@playwright/test';
import { DIST } from './fixtures';

function eagerAssets(html: string) {
  const js = new Set<string>();
  const css = new Set<string>();
  for (const m of html.matchAll(/<script[^>]+src="([^"]+)"/g)) js.add(m[1]);
  for (const m of html.matchAll(/<link[^>]+rel="modulepreload"[^>]+href="([^"]+)"/g)) js.add(m[1]);
  for (const m of html.matchAll(/<link[^>]+href="([^"]+)"[^>]+rel="modulepreload"/g)) js.add(m[1]);
  for (const m of html.matchAll(/<link[^>]+rel="stylesheet"[^>]+href="([^"]+)"/g)) css.add(m[1]);
  for (const m of html.matchAll(/<link[^>]+href="([^"]+)"[^>]+rel="stylesheet"/g)) css.add(m[1]);
  return { js: [...js].sort(), css: [...css].sort() };
}

// rehype-katex brings parse5, but its browser form reads HTML with the web view's own DOMParser. A build that takes the
// other form would ship the parser, and every fault found in it.
test('bundle_holds_no_parse5', () => {
  const dir = path.join(DIST, 'assets');
  const js = fs.readdirSync(dir).filter((f) => f.endsWith('.js'));
  const holding = (text: string) => js.filter((f) => fs.readFileSync(path.join(dir, f), 'utf8').includes(text));
  expect(holding('DOMParser').length, 'the browser form is in the build').toBeGreaterThan(0);
  expect(holding('invalid-first-character-of-tag-name'), 'an error code of parse5').toEqual([]);
});

test('eager_bundle_excludes_lazy_markdown_settings_and_notices', () => {
  const html = fs.readFileSync(path.join(DIST, 'index.html'), 'utf8');
  const { js, css } = eagerAssets(html);
  expect(js.length).toBeGreaterThan(0);
  expect(css.length).toBeGreaterThan(0);

  const KATEX_JS_MARKER = 'KaTeX parse error:';
  const KATEX_CSS_MARKER = 'KaTeX_Main';
  const NOTICES_JS_MARKER = '# Third-party notices';

  const forbidden = /katex|MarkdownImpl|SettingsView|THIRD_PARTY_NOTICES/i;
  for (const p of [...js, ...css]) {
    expect(p, `eager asset ${p} should not preload lazy chunks`).not.toMatch(forbidden);
  }

  for (const p of js) {
    const body = fs.readFileSync(path.join(DIST, p.replace(/^\//, '')), 'utf8');
    expect(body, `eager JS ${p} should not inline KaTeX`).not.toContain(KATEX_JS_MARKER);
    expect(body, `eager JS ${p} should not inline THIRD_PARTY_NOTICES body`).not.toContain(NOTICES_JS_MARKER);
  }

  for (const p of css) {
    const body = fs.readFileSync(path.join(DIST, p.replace(/^\//, '')), 'utf8');
    expect(body, `eager CSS ${p} should not inline katex.min.css`).not.toContain(KATEX_CSS_MARKER);
  }

  const assetsDir = path.join(DIST, 'assets');
  const assets = fs.readdirSync(assetsDir);
  const mdJs = assets.find((f) => /^MarkdownImpl-.*\.js$/.test(f));
  const mdCss = assets.find((f) => /^MarkdownImpl-.*\.css$/.test(f));
  const noticesJs = assets.find((f) => /^THIRD_PARTY_NOTICES-.*\.js$/.test(f));
  expect(mdJs, 'MarkdownImpl lazy JS chunk exists').toBeTruthy();
  expect(mdCss, 'MarkdownImpl lazy CSS chunk exists').toBeTruthy();
  expect(assets.some((f) => /^SettingsView-.*\.js$/.test(f)), 'SettingsView lazy JS chunk exists').toBe(true);
  expect(noticesJs, 'THIRD_PARTY_NOTICES lazy JS chunk exists').toBeTruthy();

  // Positive marker checks so the negative assertions above can never go vacuous.
  expect(fs.readFileSync(path.join(assetsDir, mdJs!), 'utf8'), 'MarkdownImpl JS chunk contains KaTeX JS marker').toContain(KATEX_JS_MARKER);
  expect(fs.readFileSync(path.join(assetsDir, mdCss!), 'utf8'), 'MarkdownImpl CSS chunk contains KaTeX CSS marker').toContain(KATEX_CSS_MARKER);
  expect(fs.readFileSync(path.join(assetsDir, noticesJs!), 'utf8'), 'THIRD_PARTY_NOTICES JS chunk contains notices marker').toContain(NOTICES_JS_MARKER);
});
