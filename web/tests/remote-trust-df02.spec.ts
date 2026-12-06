// DF-02: remote folder-trust error mappings and i18n coverage across all 8 languages.
import { expect, test } from '@playwright/test';
import { explainError } from '../src/errors';
import { makeT, mergeAreas, type Lang } from '../src/i18n';
import * as errors from '../src/i18n/areas/errors';
import * as machinesAccess from '../src/i18n/areas/machines-access';

const ALL_LANGS: Lang[] = ['en', 'ko', 'ja', 'zh-Hans', 'zh-Hant', 'es', 'fr', 'pt'];
const TABLES = mergeAreas(
  { en: {}, ko: {}, ja: {}, 'zh-Hans': {}, 'zh-Hant': {}, es: {}, fr: {}, pt: {} },
  { errors, machinesAccess },
);
const words = (lang: Lang) => makeT<string>(lang, lang, TABLES as never) as Parameters<typeof explainError>[0];

test('df02_remote_trust_errors_map_cleanly_in_all_languages', () => {
  const cases = [
    {
      raw: 'update Nunchiro on remote-mac to approve folder trust from here',
      en: 'Update Nunchiro on remote-mac to approve folder trust from here, or answer it in this session\u2019s terminal.',
      alias: 'remote-mac',
    },
    {
      raw: "remote-mac refused the remote folder-trust approval; check that SSH on remote-mac runs the same Nunchiro binary, or answer it in this session's terminal",
      en: 'remote-mac refused the remote folder-trust approval. Check that SSH on remote-mac runs the same Nunchiro binary, or answer it in this session\u2019s terminal.',
      alias: 'remote-mac',
    },
    {
      raw: 'trust this folder in the Nunchiro window',
      en: 'Trust this folder in the Nunchiro window on the Mac.',
      alias: '',
    },
  ];

  for (const c of cases) {
    const en = explainError(words('en'), new Error(c.raw));
    expect(en).toEqual({ what: c.en, todo: '', details: '', known: true });
    for (const lang of ALL_LANGS) {
      const res = explainError(words(lang), new Error(c.raw));
      expect(res.known, `${lang} ${c.raw}`).toBe(true);
      expect(res.details, `${lang} ${c.raw}`).toBe('');
      expect(res.what, `${lang} ${c.raw}`).not.toContain('{');
      if (c.alias) expect(res.what, `${lang} ${c.raw}`).toContain(c.alias);
      if (lang !== 'en') expect(res.what, `${lang} ${c.raw}`).not.toBe(c.en);
    }
  }
});
