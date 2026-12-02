// Vite-only (the node test runner never loads this file): English is bundled with the window, every other language is its own chunk.
import en from 'virtual:i18n/en';
export const enFiles = en as unknown as Record<string, Record<string, string>>;
export const locales = {
  ko: () => import('virtual:i18n/ko'),
  ja: () => import('virtual:i18n/ja'),
  'zh-Hans': () => import('virtual:i18n/zh-Hans'),
  'zh-Hant': () => import('virtual:i18n/zh-Hant'),
  es: () => import('virtual:i18n/es'),
  fr: () => import('virtual:i18n/fr'),
  pt: () => import('virtual:i18n/pt'),
} as Record<string, () => Promise<{ default: Record<string, Record<string, string> | undefined> }>>;
