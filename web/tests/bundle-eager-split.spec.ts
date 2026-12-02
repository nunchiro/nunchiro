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

test('eager_bundle_excludes_lazy_markdown_settings_and_notices', () => {
  const html = fs.readFileSync(path.join(DIST, 'index.html'), 'utf8');
  const { js, css } = eagerAssets(html);
  expect(js.length).toBeGreaterThan(0);
  expect(css.length).toBeGreaterThan(0);

  const forbidden = /katex|MarkdownImpl|SettingsView|THIRD_PARTY_NOTICES/i;
  for (const p of [...js, ...css]) {
    expect(p, `eager asset ${p} should not preload lazy chunks`).not.toMatch(forbidden);
  }

  for (const p of js) {
    const body = fs.readFileSync(path.join(DIST, p.replace(/^\//, '')), 'utf8');
    expect(body, `eager JS ${p} should not inline KaTeX`).not.toContain('KaTeX_Main');
    expect(body, `eager JS ${p} should not inline THIRD_PARTY_NOTICES body`).not.toContain('# Third-party notices');
  }

  for (const p of css) {
    const body = fs.readFileSync(path.join(DIST, p.replace(/^\//, '')), 'utf8');
    expect(body, `eager CSS ${p} should not inline katex.min.css`).not.toContain('KaTeX_Main');
  }

  const assets = fs.readdirSync(path.join(DIST, 'assets'));
  expect(assets.some((f) => /^MarkdownImpl-.*\.js$/.test(f)), 'MarkdownImpl lazy JS chunk exists').toBe(true);
  expect(assets.some((f) => /^SettingsView-.*\.js$/.test(f)), 'SettingsView lazy JS chunk exists').toBe(true);
  expect(assets.some((f) => /^THIRD_PARTY_NOTICES-.*\.js$/.test(f)), 'THIRD_PARTY_NOTICES lazy JS chunk exists').toBe(true);
});
