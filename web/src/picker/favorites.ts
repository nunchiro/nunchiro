// Starred models, per window, kept across restarts. One entry is "<agent>:<model value>"; the agent's own default has an
// empty value.
import { useSyncExternalStore } from 'react';

const KEY = 'nunchiro.models.favorites.v1';

const stored = (): string[] => {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(KEY) ?? '[]');
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : [];
  } catch {
    return []; // blocked storage or a broken value
  }
};
let starred: string[] | undefined;
const read = () => (starred ??= stored());
const listeners = new Set<() => void>();
const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));

export function toggleFavorite(key: string) {
  starred = read().includes(key) ? read().filter((k) => k !== key) : [...read(), key];
  try {
    localStorage.setItem(KEY, JSON.stringify(starred));
  } catch {
    // kept for this run only
  }
  listeners.forEach((l) => l());
}

export const useFavorites = () => useSyncExternalStore(subscribe, read);
