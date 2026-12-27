import { expect, test } from '@playwright/test';
import { LANGUAGES, resolveLanguage, type Key } from '../src/i18n';
import { EN, TABLES, htmlLang, makeT } from './i18n-tables';
import { scanKoreanEnglish } from './fixtures/ui-scan';

const placeholders = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

// English-first: non-English tables hold no key English lacks, and every key they do define is non-empty with English's
// placeholders. Keys absent from a non-English table fall back to English until translated.
test('all_keys_all_languages: no orphan keys outside English, no empty lines, placeholders match', () => {
  const keys = Object.keys(EN).sort() as Key[];
  for (const { id } of LANGUAGES) {
    if (id === 'system') continue;
    const table = TABLES[id] ?? {};
    expect(Object.keys(table).filter((k) => !(k in EN)), id).toEqual([]);
    // One expect per language, not two per key: 56 000 expects held a CI shard for 7 to 10 minutes.
    const have = keys.filter((k) => k in table);
    expect(have.filter((key) => !table[key]?.trim()), `${id}: empty lines`).toEqual([]);
    expect(have.filter((key) => placeholders(table[key]!).join() !== placeholders(EN[key]).join()), `${id}: placeholders unlike English`).toEqual([]);
    expect(htmlLang(id, 'en')).toBe(id);
  }
});

for (const [tag, want] of [
  ['zh-Hans', 'zh-Hans'], ['zh-CN', 'zh-Hans'], ['zh-SG', 'zh-Hans'],
  ['zh-Hant', 'zh-Hant'], ['zh-TW', 'zh-Hant'], ['zh-HK', 'zh-Hant'], ['zh-MO', 'zh-Hant'],
]) {
  test(`chinese_detection: ${tag} → ${want}`, () => {
    expect(resolveLanguage('system', tag)).toBe(want);
    expect(resolveLanguage('system', tag.toUpperCase())).toBe(want);
  });
}

for (const [tag, want] of [
  ['en-US', 'en'], ['ko-KR', 'ko'], ['ja-JP', 'ja'],
  ['es-419', 'es'], ['es-MX', 'es'], ['es-ES', 'es'],
  ['fr-FR', 'fr'], ['fr-CA', 'fr'],
  ['pt-BR', 'pt'], ['pt-PT', 'pt'],
  ['de-DE', 'en'],
]) {
  test(`regional_tag_resolution: ${tag} → ${want}`, () => {
    expect(resolveLanguage('system', tag)).toBe(want);
    expect(resolveLanguage('system', tag.toUpperCase())).toBe(want);
  });
}

test('translated_messages: arguments stay data and a partial catalogue still falls back', () => {
  expect(makeT('ko', 'en')('composer.label', { name: 'Claude' })).toBe('Claude에게 메시지 보내기');
  expect(makeT('ja', 'en')('composer.send')).toBe('送信');
  const t = makeT('fr', 'en', { en: { hello: 'Hello {name}', bye: 'Bye' }, fr: { bye: 'Au revoir' } });
  expect(t('hello', { name: 'Codex' })).toBe('Hello Codex');
  expect(t('bye')).toBe('Au revoir');
});

test('locale_plural_rules: zero uses French and Portuguese singular; many uses other', () => {
  const fr = makeT('fr', 'en');
  expect(fr('tree.projects.other', { n: 0 })).toBe('0 projet');
  expect(fr('tree.projects.other', { n: 1 })).toBe('1 projet');
  expect(fr('tree.projects.one', { n: 2 })).toBe('2 projets');
  expect(fr('tree.projects.other', { n: 1_000_000 })).toBe('1000000 projets');
  expect(makeT('pt', 'en')('tree.projects.other', { n: 0 })).toBe('0 projeto');
  expect(makeT('es', 'en')('tree.projects.other', { n: 0 })).toBe('0 proyectos');
  // Some old singular entries spell out 1 and deliberately have no {n} placeholder.
  expect(fr('settings.accounts.loss.other', { n: 0 })).toContain('0');
});

test('permission_refusal_wording: commands that spawn children are refused', () => {
  expect(makeT('zh-Hans', 'en')('approval.spawnAfter')).toBe('创建子进程的命令将被拒绝。');
  expect(makeT('zh-Hant', 'en')('approval.spawnAfter')).toBe('建立子處理程序的指令將被拒絕。') // Q5 11-20: Microsoft zh-TW 處理程序 for process;
});

test('texts_name_the_page_of_a_moved_rule: the account and the other reviewer of a project are set on the Projects page', () => {
  for (const { id } of LANGUAGES) {
    if (id === 'system') continue;
    const table = TABLES[id] as Record<string, string>;
    for (const key of ['accountSwitch.foot', 'library.independent']) {
      expect(table[key], `${id} ${key}`).toContain(`> ${table['settings.page.projects']}`);
      expect(table[key], `${id} ${key}`).not.toContain(table['team.title']);
    }
    expect(table['library.independent'], id).toContain(table['lead.rules.family']);
    // The command of the Model routing page names that page only: how a project works is on the page of the project.
    expect(table['coh.cmd.teamPage'], id).not.toMatch(/[,、，]/);
  }
});

// The page `team` was called Team, then Staffing. The old names stay search words of the page (settings-search.spec.ts).
const OLD_NAMES = /Staffing|설정 > 배정|배정 (페이지|방식)|割り当て(ページ|方針)|設定 > 割り当て|设置 > 分配|分配(页面|方式)|設定 > 分派|分派(頁面|方式)|asignación|affectation|(página|modo de|configurações >) alocação/i;
test('model_routing_name: the page has one name in every language, and no text of the window still says the old one', () => {
  expect(TABLES.en!['team.title']).toBe('Model routing');
  expect(TABLES.ko!['team.title']).toBe('Model routing');
  for (const { id } of LANGUAGES) {
    if (id === 'system') continue;
    const table = TABLES[id] as Record<string, string>;
    expect(table['coh.cmd.teamPage'], id).toContain(table['team.title']);
    expect(table['autoUse.offRefusal'], id).toContain(`> ${table['team.title']}`);
    // A bot's fixed level is set in the Bots view, not on this page.
    expect(table['level.pinned'], id).toContain(table['bots.title']);
    expect(Object.entries(table).filter(([k, v]) => !/^(searchWords|palette\.kw)\./.test(k) && OLD_NAMES.test(v)), id).toEqual([]);
  }
});

// While the model table is off, Nunchiro does not choose a model by the kind of work: no text may promise it.
test('model_routing_promises_nothing: the page says what it does today', () => {
  expect(TABLES.en!['team.desc']).toBe('The accounts that Auto may use, and the style that Auto follows.');
});

// Ticket 500 & docs/i18n-terms.md: Chinese UI text uses full-width punctuation; Japanese UI text uses full-width colons and
// no ASCII ?/! beside Japanese characters. Commands, paths and {x} lists stay ASCII.
test('cjk_punctuation: no ASCII comma, colon, semicolon, question mark or parentheses beside Chinese; no ASCII :/?/! after Japanese', () => {
  const cjk = '[\\u3040-\\u30ff\\u3400-\\u9fff\\uff00-\\uffef]';
  const zh = new RegExp(`${cjk}[,;?!]|[,;] ?${cjk}|${cjk}:|:${cjk}|\\((?=[^)]*${cjk})[^)]*\\)`);
  const ja = new RegExp(`${cjk}[:?!]`);
  const bad: string[] = [];
  for (const [id, re] of [['zh-Hans', zh], ['zh-Hant', zh], ['ja', ja]] as const) {
    for (const [key, text] of Object.entries(TABLES[id] ?? {})) {
      // searchWords.* (ticket 516) is never shown: settings search matches it as a substring, so its comma is no UI text (ticket 531).
      if (!key.startsWith('searchWords.') && re.test(text as string)) bad.push(`${id} ${key}: ${text}`);
    }
  }
  expect(bad).toEqual([]);
});

test('english_fallback_exemption: fixed English-only lines are exempt, placeholder templates still scan captured text, raw keys stay flagged', () => {
  const en = {
    'settings.fixed': 'New English feature',
    'settings.onlyPlaceholder': '{name}',
    'settings.twoPlaceholders': '{n} {state}',
    'settings.mixed': 'Open {name} now',
    'settings.translated': 'Check for update',
  };
  const locale = {
    'settings.translated': '업데이트 확인',
  };
  const scan = (text: string) => scanKoreanEnglish([{ text, from: text }], { en, locale });

  // 1) A fixed English-only line is exempt.
  expect(scan('New English feature')).toEqual([]);
  // 2) Placeholder-only English-only keys ({name}, {n} {state}) do NOT exempt arbitrary English text.
  expect(scan('Check for update')).toEqual([
    'Check (Check for update)',
    'for (Check for update)',
    'update (Check for update)',
  ]);
  expect(
    scanKoreanEnglish([{ text: 'Check for update', from: 'Check for update' }], {
      en: { 'settings.pair': '{n} {state}' },
      locale: {},
    }),
  ).toEqual(['Check (Check for update)', 'for (Check for update)', 'update (Check for update)']);
  // Mixed fixed + placeholder exempts the fixed English words while still scanning captured placeholder text.
  expect(scan('Open Check for update now')).toEqual([
    'Check (Open Check for update now)',
    'for (Open Check for update now)',
    'update (Open Check for update now)',
  ]);
  expect(scan('Open Claude now')).toEqual([]);
  // 3) A raw key is still flagged.
  expect(scan('settings.foo.bar')).toEqual(['settings.foo.bar (settings.foo.bar)']);
});
