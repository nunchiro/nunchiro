// Vite-only (the node test runner never loads this file): English is bundled with the window, every other language is its own chunk.
// Each `virtual:i18n/<lang>` is one flat table of that language's rows, merged by vite.config.ts `i18nLocales`.
import en from 'virtual:i18n/en';
export const enTable = en;
export const locales = {
  ko: () => import('virtual:i18n/ko'),
  ja: () => import('virtual:i18n/ja'),
  'zh-Hans': () => import('virtual:i18n/zh-Hans'),
  'zh-Hant': () => import('virtual:i18n/zh-Hant'),
  es: () => import('virtual:i18n/es'),
  fr: () => import('virtual:i18n/fr'),
  pt: () => import('virtual:i18n/pt'),
} as Record<string, () => Promise<{ default: Record<string, string> }>>;
