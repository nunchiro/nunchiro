// The snapshot's `asks` (crates/nunchiro-core/src/queue/view.rs): every waiting ask, projected by the core for this
// device. One store any view reads without the props of App.tsx, as the owner items' store does (projectnotes).
import { useSyncExternalStore } from 'react';
import type { AskView } from '../types';

let asks: AskView[] = [];
const subs = new Set<() => void>();
export const setAsks = (list: AskView[]) => {
  if (list.length === 0 && asks.length === 0) return;
  asks = list;
  subs.forEach((f) => f());
};
/** The ask the core projected for item `id`, if any (read outside React, as `plan` does). */
export const askOf = (id: string): AskView | undefined => asks.find((v) => v.id === id);
export const useAsks = () => useSyncExternalStore((f) => (subs.add(f), () => void subs.delete(f)), () => asks);
/** A reply that takes the owner's own words (an item question): answered in the conversation, never by a yes. */
export const takesWords = (v: AskView) => v.shape === 'reply' && v.actions.some((a) => a.type === 'words');
