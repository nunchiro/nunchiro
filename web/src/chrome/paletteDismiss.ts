// How the command palette closes without acting: shared by the palette and the field that stands in while it loads.
import { useLayoutEffect, useRef, type RefObject } from 'react';
import { pageFocus } from '../pane/browser/view/bridge';

/** Esc, or a press outside `box`, calls `onClose`. An Esc that ends an IME composition is the IME's own. */
export function usePaletteDismiss(box: RefObject<Element | null>, onClose: () => void) {
  // Registered once, for as long as the caller is mounted: the window passes a new `onClose` on every render, and with it
  // as a dependency the listeners went and came back on each snapshot's render, so an Esc could find none (about one in
  // two right after ⌘K). The listeners read the latest `onClose` through the ref.
  const close = useRef(onClose);
  close.current = onClose;
  useLayoutEffect(() => {
    // Ticket 535: Esc closes without acting, so a page the palette was opened from gets its keys back.
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && !e.isComposing && (e.stopPropagation(), pageFocus(true), close.current());
    const away = (e: PointerEvent) => !box.current?.contains(e.target as Node) && close.current();
    window.addEventListener('keydown', esc, true);
    document.addEventListener('pointerdown', away, true);
    return () => (window.removeEventListener('keydown', esc, true), document.removeEventListener('pointerdown', away, true));
  }, [box]);
}
