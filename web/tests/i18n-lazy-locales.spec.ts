// Phase 4 p15 (web bundle): English is bundled with the window, every other language is its own chunk that loads on demand
// (vite.config.ts `i18nLocales`, i18n/index.ts `loadLocale`). The build graph (every key of every language, and no other
// language's rows anywhere), the saved language at boot (no English first paint), a language picked in Settings, a chunk
// that fails to load, and a paired browser's boot are checked here against the page this run built (fixtures.ts DIST).
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, stripOnTop, test, DIST } from './fixtures';
import { TABLES } from './i18n-tables';
import * as common from '../src/i18n/areas/common';
import * as paletteWords from '../src/i18n/areas/palette-words';
import * as settingsArea from '../src/i18n/areas/settings';

type Table = Record<string, string>;
const LANGS = ['ko', 'ja', 'zh-Hans', 'zh-Hant', 'es', 'fr', 'pt'] as const;
const SETTINGS = 'nunchiro.settings.v1';
/** The catalogue the product itself merges (i18n-tables.ts: every area file, by `mergeAreas`): what each built file must equal. */
const expected = (lang: string) => (TABLES as unknown as Record<string, Table>)[lang]!;
/** One language's rows of an area file, found as `mergeAreas` finds them (`zhHans` for `zh-Hans`). */
const rowsOf = (area: object, lang: string): Table => {
  const mod = area as Record<string, Table | undefined>;
  return mod[lang] ?? mod[lang.replace('-', '')] ?? {};
};
const asset = (file: string) => path.join(DIST, file.replace(/^\//, ''));

/** The tables a built file carries: each `JSON.parse('{...}')` string literal (vite.config.ts emits a catalogue that way; the minifier
 *  quotes it with ', " or `), decoded. A literal that is not a plain table of strings (the app's own JSON.parse calls) is skipped. */
function tablesIn(source: string): Table[] {
  const out: Table[] = [];
  for (const m of source.matchAll(/JSON\.parse\((['"`])/g)) {
    const start = m.index! + m[0].length - 1;
    let end = start + 1;
    while (end < source.length && source[end] !== m[1]) end += source[end] === '\\' ? 2 : 1;
    try {
      const value: unknown = JSON.parse(new Function(`return ${source.slice(start, end + 1)}`)() as string);
      if (value && typeof value === 'object' && Object.values(value).every((v) => typeof v === 'string')) out.push(value as Table);
    } catch {
      /* not a catalogue */
    }
  }
  return out;
}

/** The chunks index.html loads before the window draws: its `<script>` and every `modulepreload`. */
function eagerFiles(): string[] {
  const html = fs.readFileSync(path.join(DIST, 'index.html'), 'utf8');
  const scripts = [...html.matchAll(/<script[^>]+\ssrc="([^"]+)"/g)].map((m) => m[1]!);
  const preloads = [...html.matchAll(/<link[^>]+rel="modulepreload"[^>]*>/g)].map((m) => /href="([^"]+)"/.exec(m[0])![1]!);
  return [...new Set([...scripts, ...preloads])];
}
const eagerSource = () => eagerFiles().map((f) => fs.readFileSync(asset(f), 'utf8')).join('\n');
/** Each non-English language's chunk (file name under `/assets/`, and its tables), found by the Find panel's row it holds. */
function localeChunks() {
  const found = new Map<string, { file: string; source: string; tables: Table[] }[]>(LANGS.map((l) => [l, []]));
  for (const file of fs.readdirSync(path.join(DIST, 'assets')).filter((f) => f.endsWith('.js'))) {
    const source = fs.readFileSync(path.join(DIST, 'assets', file), 'utf8');
    if (!source.includes('fvfind.label')) continue;
    const tables = tablesIn(source);
    for (const lang of LANGS) if (tables.some((t) => t['fvfind.label'] === expected(lang)['fvfind.label'])) found.get(lang)!.push({ file, source, tables });
  }
  return Object.fromEntries(
    LANGS.map((lang) => {
      expect(found.get(lang), `${lang}: exactly one built file holds its catalogue`).toHaveLength(1);
      return [lang, found.get(lang)![0]!];
    }),
  );
}
const names = (chunks: ReturnType<typeof localeChunks>) => Object.fromEntries(Object.entries(chunks).map(([l, c]) => [l, c.file]));
/** The locale chunks a page asks for, in order, by language (an aborted request counts: it was asked). */
function watchChunks(page: Page, chunks: Record<string, string>) {
  const asked: string[] = [];
  page.on('request', (r) => {
    const lang = Object.entries(chunks).find(([, f]) => new URL(r.url()).pathname.endsWith(`/${f}`))?.[0];
    if (lang) asked.push(lang);
  });
  return asked;
}
/** The app's own code outside the catalogues (src/**.ts, .tsx): a French "Machines SSH" is also an English literal there, so it proves nothing. */
let code: string | undefined;
const codeText = () => {
  if (code !== undefined) return code;
  const walk = (dir: string): string[] =>
    fs.readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? (e.name === 'areas' ? [] : walk(path.join(dir, e.name))) : /\.tsx?$/.test(e.name) ? [fs.readFileSync(path.join(dir, e.name), 'utf8')] : []));
  return (code = walk(path.resolve(import.meta.dirname, '../src')).join('\n'));
};
/** Rows of an area file that another language than `lang` owns: plain text of some length, not also part of this language's catalogue or
 *  English's (a word two languages share, or an English line that holds it) or of the app's code. English is the eager catalogue, so every
 *  other language is foreign to it. */
const owned = new Map<string, string>();
const foreign = (lang: string, area: object) => {
  if (!owned.has(lang)) owned.set(lang, [codeText(), ...new Set([...Object.values(expected(lang)), ...Object.values(expected('en'))])].join('\n'));
  const own = owned.get(lang)!;
  return LANGS.filter((o) => o !== lang).flatMap((other) => Object.values(rowsOf(area, other)).filter((v) => v.length >= 8 && !/["'`\\\n]/.test(v) && !own.includes(v)));
};

test('lazy_locales_build_keeps_the_seven_catalogues_out_of_the_eager_graph', () => {
  const chunks = localeChunks();
  expect(Object.keys(chunks).sort()).toEqual([...LANGS].sort());
  expect(new Set(Object.values(names(chunks))).size, 'one chunk per language').toBe(7);
  const eager = eagerFiles().map((f) => path.basename(f));
  expect(eager.length).toBeGreaterThan(0);
  for (const [lang, { file }] of Object.entries(chunks)) expect(eager, `${lang} chunk ${file} is not loaded by index.html`).not.toContain(file);
});

test('lazy_locales_every_built_catalogue_has_every_key_of_its_language_and_nothing_else', () => {
  const chunks = localeChunks();
  // English is the one catalogue in the eager graph: every key and text of it, and no table of another language.
  const eagerTables = tablesIn(eagerSource()).filter((t) => Object.keys(t).length > 50);
  expect(eagerTables, 'one catalogue in the eager graph').toHaveLength(1);
  expect(Object.keys(expected('en')).length).toBeGreaterThan(5000);
  expect(eagerTables[0], 'the eager catalogue is English, whole').toEqual(expected('en'));
  // Each lazy chunk holds its language's table whole (the zh rows of an area that does not `export const` them too) and no other table.
  for (const [lang, { tables }] of Object.entries(chunks)) {
    const big = tables.filter((t) => Object.keys(t).length > 50);
    expect(big, `${lang}: one catalogue in its chunk`).toHaveLength(1);
    expect(Object.keys(expected(lang)).length, `${lang} has strings to check`).toBeGreaterThan(1000);
    expect(Object.keys(big[0]!).sort(), `${lang}: the chunk holds every key of the language`).toEqual(Object.keys(expected(lang)).sort());
    expect(big[0], `${lang}: the chunk holds its own text`).toEqual(expected(lang));
  }
  // project-clone.ts exports its zh tables as 'zh-Hans' / 'zh-Hant' (not `export const`): both zh chunks still have its rows.
  for (const lang of ['zh-Hans', 'zh-Hant']) expect(chunks[lang]!.tables.some((t) => 'projects.clone.title' in t), `${lang} has projects.clone.title`).toBe(true);
});

test('lazy_locales_no_built_file_carries_another_languages_settings_or_palette_rows', () => {
  const chunks = localeChunks();
  expect(rowsOf(settingsArea, 'en')['field.chatWidth']).toBeTruthy();
  for (const lang of LANGS) {
    expect(rowsOf(settingsArea, lang)['field.chatWidth'], `${lang} has a chat width row`).toBeTruthy();
    expect(Object.keys(rowsOf(paletteWords, lang)).length, `${lang} has palette words`).toBeGreaterThan(100);
  }
  // Read as text, not through the table decoder above: a foreign row would show in any of the built files.
  const sources = { en: eagerSource(), ...Object.fromEntries(Object.entries(chunks).map(([lang, c]) => [lang, c.source])) };
  for (const [where, source] of Object.entries(sources))
    for (const [name, area] of Object.entries({ settings: settingsArea, 'palette-words': paletteWords }))
      expect(
        foreign(where, area).filter((v) => source.includes(v)),
        `${where === 'en' ? 'the eager graph' : `the ${where} chunk`} holds no other language's ${name} rows`,
      ).toEqual([]);
  // And through the table: another language's text for a key is never the text a chunk has for it.
  for (const [lang, { tables }] of Object.entries(chunks)) {
    const table = tables.find((t) => Object.keys(t).length > 50)!;
    for (const other of LANGS.filter((o) => o !== lang))
      for (const area of [settingsArea, paletteWords])
        for (const [key, text] of Object.entries(rowsOf(area, other))) if (text !== rowsOf(area, lang)[key]) expect(table[key], `${lang} chunk, ${key}`).not.toBe(text);
  }
});

test.describe('window', () => {
  test.beforeEach(({ core }) => stripOnTop(core));

  test('lazy_locales_english_window_loads_no_locale_chunk_and_a_picked_language_loads_its_own', async ({ app, core }) => {
    const chunks = names(localeChunks());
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
    const chunks = names(localeChunks());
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
      const asked = watchChunks(app, names(localeChunks()));
      core.shell(core.project('demo'), 'alpha');
      await app.goto('/');
      await expect(app.getByRole('status').filter({ hasText: common.ko['chrome.connected'] })).toBeVisible();
      await expect(app.locator('html')).toHaveAttribute('lang', 'ko');
      expect([...asked]).toEqual(['ko']);
    });
  });
  test('lazy_locales_failed_chunk_shows_english_without_hanging_and_loads_on_the_next_try', async ({ app, core }) => {
    const chunks = names(localeChunks());
    const asked = watchChunks(app, chunks);
    await app.addInitScript(([key]) => localStorage.setItem(key!, JSON.stringify({ language: 'ko' })), [SETTINGS]);
    let failing = true;
    await app.route(`**/assets/${chunks.ko}`, (route) => (failing ? route.abort() : route.continue()));
    core.shell(core.project('demo'), 'alpha');
    await app.goto('/');
    // The saved Korean chunk fails: the window still draws (English), it does not hang on the boot or show the crash screen.
    await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
    await expect(app.locator('html')).toHaveAttribute('lang', 'en');
    // Asked for at boot, and again when Settings loads the saved language (a failed load is not remembered): all of it Korean, all refused.
    expect(asked.length, 'the Korean chunk was asked for and refused').toBeGreaterThan(0);
    expect(new Set(asked)).toEqual(new Set(['ko']));
    const refused = asked.length;
    await app.getByRole('button', { name: 'Settings', exact: true }).click();
    await expect(app.getByRole('combobox', { name: /Language/ })).toBeVisible(); // the window answers
    // The network is back: another language loads, and picking Korean again asks for its chunk again (a failure is not remembered).
    failing = false;
    await app.getByRole('combobox', { name: /Language/ }).selectOption('ja');
    await expect(app.locator('html')).toHaveAttribute('lang', 'ja');
    await app.getByRole('combobox', { name: /言語|Language/ }).selectOption('ko');
    await expect(app.locator('html')).toHaveAttribute('lang', 'ko');
    await expect(app.getByRole('status').filter({ hasText: common.ko['chrome.connected'] })).toBeVisible();
    expect(asked.slice(refused), 'after the network is back: Japanese, then Korean again').toEqual(['ja', 'ko']);
  });

  test('lazy_locales_paired_browser_boots_in_its_own_language_not_the_windows', async ({ browser }) => {
    const chunks = names(localeChunks());
    const ctx = await browser.newContext({ locale: 'ko-KR' });
    const phone = await ctx.newPage();
    // The window's saved choice (Japanese) lives in the window's storage: a paired browser never reads it (main.tsx isBrowserRole).
    await phone.addInitScript(
      ([key]) => {
        localStorage.setItem(key!, JSON.stringify({ language: 'ja' }));
        (window as unknown as { firstTitle: string | null }).firstTitle = null;
        new MutationObserver(() => {
          const w = window as unknown as { firstTitle: string | null };
          const title = document.getElementById('pair-title')?.textContent;
          if (title && w.firstTitle === null) w.firstTitle = title;
        }).observe(document, { childList: true, subtree: true });
      },
      [SETTINGS],
    );
    const asked = watchChunks(phone, chunks);
    // The page the core's browser listener serves carries this mark (pairing/boot.ts isBrowserRole).
    await phone.route('**/', async (r) => {
      const res = await r.fetch();
      await r.fulfill({ response: res, body: (await res.text()).replace('<head>', '<head><meta name="nunchiro-browser">') });
    });
    await phone.goto(new URL('/', test.info().project.use.baseURL).href);
    const title = expected('ko')['rest.pf.pair.title']!;
    expect(title).toMatch(/[가-힣]/);
    await expect(phone.getByRole('heading', { name: title })).toBeVisible();
    await expect(phone.locator('html')).toHaveAttribute('lang', 'ko');
    expect(await phone.evaluate(() => (window as unknown as { firstTitle: string | null }).firstTitle), 'the first draw is already Korean').toBe(title);
    expect(asked, "only the browser's own language was fetched").toEqual(['ko']);
    await ctx.close();
  });
});
