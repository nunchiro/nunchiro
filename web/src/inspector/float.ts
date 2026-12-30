// The pin of the Inspector: its open side bar is drawn as a card beside the chat (inspector.css, `data-card`) while one chat
// stands alone in front with room for its text. Only the drawing changes: the element stays, and with it a draft, the focus
// and the scrolled place. The choice is stored; a window that is open already keeps its own until it loads again.
import { useLayoutEffect, useSyncExternalStore, type RefObject } from 'react';
import { defineSetting, useFeatureSetting } from '../settings/useFeatureSetting';

const INSPECTOR_FLOAT = defineSetting<boolean>('inspector.float', false, (v) => (typeof v === 'boolean' ? v : undefined));
export const useFloat = () => useFeatureSetting(INSPECTOR_FLOAT);

/** The margin that the card takes from the chat (inspector.css), and the least width of the chat: its text and its own padding. */
const MARGIN = 12;
const TEXT = 560 + 44;
/** The least width of the card; a wider side bar keeps its own. */
export const CARD_W = 320;

let room = false;
const subs = new Set<() => void>();
const put = (on: boolean) => {
  if (room === on) return;
  room = on;
  subs.forEach((f) => f());
};

/** The centre view says whether the chat in `view` stands alone in front; its width decides the rest. */
export function useCardRoom(view: RefObject<HTMLElement | null>, alone: boolean) {
  useLayoutEffect(() => {
    if (!alone) return;
    const el = view.current!;
    // What the card adds to its side bar counts before it is drawn too, so drawing it never takes its own room away.
    const measure = () => {
      const bar = document.querySelector<HTMLElement>('.sbar[data-widget="inspector"]');
      const adds = !bar || 'card' in bar.dataset ? 0 : MARGIN + Math.max(0, CARD_W - bar.offsetWidth);
      put(el.clientWidth - adds >= TEXT);
    };
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    measure();
    return () => (ro.disconnect(), put(false));
  }, [view, alone]);
}

/** Whether the Inspector's side bar is drawn as the card now. */
export function useCard(): boolean {
  const [on] = useFloat();
  return useSyncExternalStore((f) => (subs.add(f), () => void subs.delete(f)), () => room) && on;
}
