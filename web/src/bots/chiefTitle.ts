// The main bot's role title, the user's own word for it: "Chief" unless they chose another. It is this window's choice,
// kept in browser storage (a title the store refuses is kept for this run only). Empty is the default, in the window's
// language, so an untouched title follows a change of language.
import { useSyncExternalStore } from 'react';
import type { T } from '../i18n';

export const TITLE_MAX = 24;
const KEY = 'nunchiro.chiefTitle';
const EVENT = 'nunchiro:chief-title';
let kept = '';
// The store refused the last write (full or blocked) and may still read the older title: `kept` wins until a write lands,
// here or in another window.
let unsaved = false;
if (typeof window !== 'undefined') window.addEventListener('storage', (e) => (e.key === KEY || e.key === null) && (unsaved = false));

const read = () => {
  if (unsaved) return kept;
  try {
    return (localStorage.getItem(KEY) ?? '').trim().slice(0, TITLE_MAX);
  } catch {
    return kept;
  }
};
const watch = (f: () => void) => {
  window.addEventListener(EVENT, f);
  window.addEventListener('storage', f); // another window's change
  return () => (window.removeEventListener(EVENT, f), window.removeEventListener('storage', f));
};

export const chiefTitle = (t: T) => read() || t('bots.seat.chief');
export const useChiefTitle = (t: T) => useSyncExternalStore(watch, read, () => '') || t('bots.seat.chief');

/** Keeps `title`; empty, or the default word itself, goes back to the default. */
export function setChiefTitle(t: T, title: string) {
  const next = title.trim().slice(0, TITLE_MAX).trim();
  kept = next === t('bots.seat.chief') ? '' : next;
  try {
    if (kept) localStorage.setItem(KEY, kept);
    else localStorage.removeItem(KEY);
    unsaved = false;
  } catch {
    unsaved = true;
  }
  window.dispatchEvent(new Event(EVENT));
}
