// The main bot's role title, the user's own word for it: "Chief" unless they chose another. It is this window's choice,
// kept in browser storage (a store that throws keeps it for this run only). Empty is the default, in the window's
// language, so an untouched title follows a change of language.
import { useSyncExternalStore } from 'react';
import type { T } from '../i18n';

export const TITLE_MAX = 24;
const KEY = 'nunchiro.chiefTitle';
const EVENT = 'nunchiro:chief-title';
let kept = '';

const read = () => {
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
export const useChiefTitle = (t: T) => useSyncExternalStore(watch, read) || t('bots.seat.chief');

/** Keeps `title`; empty, or the default word itself, goes back to the default. */
export function setChiefTitle(t: T, title: string) {
  const next = title.trim().slice(0, TITLE_MAX).trim();
  kept = next === t('bots.seat.chief') ? '' : next;
  try {
    if (kept) localStorage.setItem(KEY, kept);
    else localStorage.removeItem(KEY);
  } catch {
    /* this run only */
  }
  window.dispatchEvent(new Event(EVENT));
}
