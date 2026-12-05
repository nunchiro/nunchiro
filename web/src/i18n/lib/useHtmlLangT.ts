// The catalogue for <html lang>, for a surface that takes no `t` prop (Search, the model picker).
import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { localeVersion, makeT, onLocale, type Lang, type T } from '../index';

/** App sets <html lang> from the language setting (useAppSettings); the returned `t` is redone when it or the loaded locale changes. */
export function useHtmlLangT(): T {
  const [lang, setLang] = useState(() => document.documentElement.lang);
  const loaded = useSyncExternalStore(onLocale, localeVersion);
  useEffect(() => {
    const ob = new MutationObserver(() => setLang(document.documentElement.lang));
    ob.observe(document.documentElement, { attributes: true, attributeFilter: ['lang'] });
    // Ticket 790: an effect of the same component (App's useAppSettings) can set <html lang> before this observer exists.
    setLang(document.documentElement.lang);
    return () => ob.disconnect();
  }, []);
  return useMemo(() => makeT((lang || 'en') as Lang, navigator.language), [lang, loaded]);
}
