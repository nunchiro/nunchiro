// Mirrors macOS Accessibility > Display > Reduce Transparency onto `<html data-reduce-transparency>`,
// since WebKit does not evaluate `@media (prefers-reduced-transparency: reduce)`.
import { useEffect } from 'react';

export const REDUCE_TRANSPARENCY_EVENT = 'nunchiro:reduce-transparency';

export function applyReduceTransparency(on: boolean, root: HTMLElement = document.documentElement) {
  root.toggleAttribute('data-reduce-transparency', on);
}

export function useReduceTransparency() {
  useEffect(() => {
    let alive = true;
    let sawEvent = false;
    const onChange = (e: Event) => {
      const detail = (e as CustomEvent<unknown>).detail;
      if (typeof detail === 'boolean') {
        sawEvent = true;
        applyReduceTransparency(detail);
      }
    };
    window.addEventListener(REDUCE_TRANSPARENCY_EVENT, onChange);
    if ('__TAURI_INTERNALS__' in window) {
      void import('@tauri-apps/api/core')
        .then(({ invoke }) => invoke<boolean>('reduce_transparency'))
        .then((on) => {
          if (alive && !sawEvent && typeof on === 'boolean') applyReduceTransparency(on);
        })
        .catch(() => {});
    }
    return () => {
      alive = false;
      window.removeEventListener(REDUCE_TRANSPARENCY_EVENT, onChange);
    };
  }, []);
}
