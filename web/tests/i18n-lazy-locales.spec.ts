// Phase 4 p15 (web bundle): English is bundled with the window, every other language is its own chunk that loads on demand
// (vite.config.ts `i18nLocales`, i18n/index.ts `loadLocale`). The build graph, the saved language at boot (no English first
// paint), and a language picked in Settings are checked here against the page this run built (fixtures.ts DIST).
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, stripOnTop, test, DIST } from './fixtures';
import * as common from '../src/i18n/areas/common';
// The node runner has no import.meta.glob, so the merged catalogue holds no area: read the area files themselves.
import * as find from '../src/i18n/areas/fileview-find';

const LANGS = { ko: find.ko, ja: find.ja, 'zh-Hans': find.zhHans, 'zh-Hant': find.zhHant, es: find.es, fr: find.fr, pt: find.pt } as Record<string, Record<string, string>>;
const SETTINGS = 'nunchiro.settings.v1';

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
/** A built file holds this language's `fvfind.label` row (the file viewer's Find panel, one key every language has). */
const holds = (source: string, text: string) => new RegExp(`fvfind\\.label["'\`]?\\s*:\\s*["'\`]${escape(text)}`).test(source);
const asset = (file: string) => path.join(DIST, file.replace(/^\//, ''));

/** The chunks index.html loads before the window draws: its `<script>` and every `modulepreload`. */
function eagerFiles(): string[] {
  const html = fs.readFileSync(path.join(DIST, 'index.html'), 'utf8');
  const scripts = [...html.matchAll(/<script[^>]+\ssrc="([^"]+)"/g)].map((m) => m[1]!);
  const preloads = [...html.matchAll(/<link[^>]+rel="modulepreload"[^>]*>/g)].map((m) => /href="([^"]+)"/.exec(m[0])![1]!);
  return [...new Set([...scripts, ...preloads])];
}
/** Each non-English language's chunk file name (under `/assets/`), found by the Find panel's row it holds. */
function localeChunks(): Record<string, string> {
  const files = fs.readdirSync(path.join(DIST, 'assets')).filter((f) => f.endsWith('.js'));
  const sources = new Map(files.map((f) => [f, fs.readFileSync(path.join(DIST, 'assets', f), 'utf8')]));
  return Object.fromEntries(
    Object.entries(LANGS).map(([lang, table]) => {
      const holding = files.filter((f) => holds(sources.get(f)!, table['fvfind.label']!));
      expect(holding, `${lang}: exactly one built file holds its catalogue`).toHaveLength(1);
      return [lang, holding[0]!];
    }),
  );
}
/** The locale chunks a page asks for, by file name. */
function watchChunks(page: Page, chunks: Record<string, string>) {
  const asked = new Set<string>();
  page.on('request', (r) => {
    const lang = Object.entries(chunks).find(([, f]) => new URL(r.url()).pathname.endsWith(`/${f}`))?.[0];
    if (lang) asked.add(lang);
  });
  return asked;
}

test('lazy_locales_build_keeps_the_seven_catalogues_out_of_the_eager_graph', () => {
  const chunks = localeChunks();
  expect(Object.keys(chunks).sort()).toEqual(Object.keys(LANGS).sort());
  expect(new Set(Object.values(chunks)).size, 'one chunk per language').toBe(7);
  const eager = eagerFiles().map((f) => path.basename(f));
  expect(eager.length).toBeGreaterThan(0);
  for (const [lang, file] of Object.entries(chunks)) expect(eager, `${lang} chunk ${file} is not loaded by index.html`).not.toContain(file);
  // English is the one catalogue in the eager graph, and no other language's rows are there (the Find rows in the
  // keyword tables of the palette are not `fvfind.label` rows).
  const eagerSource = eagerFiles().map((f) => fs.readFileSync(asset(f), 'utf8')).join('\n');
  expect(holds(eagerSource, find.en['fvfind.label'])).toBe(true);
  for (const [lang, table] of Object.entries(LANGS)) expect(holds(eagerSource, table['fvfind.label']!), `${lang} rows are not eager`).toBe(false);
  // Each locale chunk is its language alone: no other language's Find row.
  for (const [lang, file] of Object.entries(chunks)) {
    const source = fs.readFileSync(asset(`assets/${file}`), 'utf8');
    for (const [other, table] of Object.entries(LANGS)) if (other !== lang) expect(holds(source, table['fvfind.label']!), `${lang} chunk holds ${other}`).toBe(false);
    expect(holds(source, find.en['fvfind.label']), `${lang} chunk holds English`).toBe(false);
  }
});

test.describe('window', () => {
  test.beforeEach(({ core }) => stripOnTop(core));

  test('lazy_locales_english_window_loads_no_locale_chunk_and_a_picked_language_loads_its_own', async ({ app, core }) => {
    const chunks = localeChunks();
    const asked = watchChunks(app, chunks);
    core.shell(core.project('demo'), 'alpha');
    await openWindow(app);
    expect([...asked], 'an English window asks for no other language').toEqual([]);
    await app.getByRole('button', { name: 'Settings', exact: true }).click();
    await app.getByRole('combobox', { name: /Language/ }).selectOption('ko');
    await expect(app.locator('html')).toHaveAttribute('lang', 'ko'); // <html lang> follows the language once its strings are in
    await expect(app.getByRole('status').filter({ hasText: common.ko['chrome.connected'] })).toBeVisible();
    expect([...asked]).toEqual(['ko']);
    await app.getByRole('combobox', { name: /언어/ }).selectOption('ja');
    await expect(app.locator('html')).toHaveAttribute('lang', 'ja');
    await expect(app.getByRole('status').filter({ hasText: common.ja['chrome.connected'] })).toBeVisible();
    expect([...asked].sort()).toEqual(['ja', 'ko']);
    await app.getByRole('combobox', { name: /言語|Language/ }).selectOption('en');
    await expect(app.locator('html')).toHaveAttribute('lang', 'en');
    await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
    expect([...asked].sort(), 'English again loads nothing new').toEqual(['ja', 'ko']);
  });

  test('lazy_locales_saved_language_is_loaded_before_the_first_draw', async ({ app, core }) => {
    const chunks = localeChunks();
    const asked = watchChunks(app, chunks);
    await app.addInitScript(
      ([key]) => {
        localStorage.setItem(key!, JSON.stringify({ language: 'ko' }));
        // The text of the window at its first draw: the catalogue must be in by then, or the window shows English first.
        (window as unknown as { firstDraw: string | null }).firstDraw = null;
        new MutationObserver(() => {
          const text = document.getElementById('root')?.textContent?.trim();
          const w = window as unknown as { firstDraw: string | null };
          if (text && w.firstDraw === null) w.firstDraw = text;
        }).observe(document, { childList: true, subtree: true });
      },
      [SETTINGS],
    );
    core.shell(core.project('demo'), 'alpha');
    await app.goto('/');
    await expect(app.getByRole('status').filter({ hasText: common.ko['chrome.connected'] })).toBeVisible();
    await expect(app.locator('html')).toHaveAttribute('lang', 'ko');
    const first = await app.evaluate(() => (window as unknown as { firstDraw: string | null }).firstDraw);
    expect(first, 'the window drew').toBeTruthy();
    expect(first, 'the first draw is already Korean').toMatch(/[가-힣]/);
    expect(first, 'no English chrome in the first draw').not.toMatch(/Connecting|Connected|Settings/);
    expect([...asked], 'only the saved language was fetched').toEqual(['ko']);
  });

  test.describe('system language', () => {
    test.use({ locale: 'ko-KR' });
    test('lazy_locales_system_choice_loads_the_browser_language_at_boot', async ({ app, core }) => {
      const asked = watchChunks(app, localeChunks());
      core.shell(core.project('demo'), 'alpha');
      await app.goto('/');
      await expect(app.getByRole('status').filter({ hasText: common.ko['chrome.connected'] })).toBeVisible();
      await expect(app.locator('html')).toHaveAttribute('lang', 'ko');
      expect([...asked]).toEqual(['ko']);
    });
  });
});
