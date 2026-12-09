import { expect, test } from '@playwright/test';
import { LANGUAGES, resolveLanguage, type Key } from '../src/i18n';
import { EN, TABLES, htmlLang, makeT } from './i18n-tables';

const placeholders = (s: string) => [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();

// IN2: every language has every English key (a missing line would show English), holds no key English lacks, and the
// lines it has are whole with English's placeholders. A new English key fails here until all seven languages have it.
test('all_keys_all_languages: every key in every language, none outside English, placeholders match', () => {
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
    if (id === 'en') continue;
    expect(keys.filter((k) => !(k in table)), `${id}: missing keys`).toEqual([]);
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
