// Focus in a modal: aria-modal alone does not stop Tab from reaching the page behind, moves no focus in and gives none back.
import { useEffect, useRef, type KeyboardEvent as ReactKeyboardEvent } from 'react';

const FOCUSABLE = 'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), details > summary, [tabindex]:not([tabindex="-1"])';

/** Tab moves one control on inside `box` and around at both ends. The step is made here, never left to the browser:
 *  WebKit's plain Tab skips buttons, so its own step can leave from a control that is not the last one. */
export function trapTab(box: HTMLElement | null, e: Pick<KeyboardEvent, 'key' | 'shiftKey' | 'defaultPrevented' | 'preventDefault'>) {
  if (!box || e.key !== 'Tab' || e.defaultPrevented) return; // an inner control already took it
  e.preventDefault();
  // Only the checked radio of a group takes Tab.
  const skipped = (x: HTMLElement) => x instanceof HTMLInputElement && x.type === 'radio' && !x.checked && !!x.name && !!box.querySelector(`input[type='radio'][name='${CSS.escape(x.name)}']:checked:not(:disabled)`);
  // One control here that refuses focus() would hold Tab for good, since the step is ours: hidden, inert or disabled
  // (a tabindex brings a disabled control past the selector).
  const all = [...box.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(
    (x) => x.tabIndex >= 0 && x.checkVisibility({ visibilityProperty: true }) && !x.closest('[inert]') && !x.matches(':disabled') && !skipped(x),
  );
  const at = document.activeElement ?? document.body;
  const side = e.shiftKey ? Node.DOCUMENT_POSITION_PRECEDING : Node.DOCUMENT_POSITION_FOLLOWING;
  const ahead = all.filter((x) => x !== at && at.compareDocumentPosition(x) & side);
  (e.shiftKey ? (ahead.at(-1) ?? all.at(-1)) : (ahead[0] ?? all[0]))?.focus();
}

/** For a dialog that is mounted only while open: put `ref` and `onKeyDown` on its box, with `tabIndex={-1}` where no
 *  control inside takes the focus itself. Closing gives the focus back to what had it before. */
export function useTrap<E extends HTMLElement = HTMLDivElement>() {
  const ref = useRef<E>(null);
  const back = useRef<Element | null>(document.activeElement);
  useEffect(() => {
    const prev = back.current as HTMLElement | null;
    if (!ref.current?.contains(document.activeElement)) ref.current?.focus();
    // A key pressed with the focus on no element reaches the window only.
    const stray = (e: KeyboardEvent) => document.activeElement === document.body && trapTab(ref.current, e);
    window.addEventListener('keydown', stray);
    return () => {
      window.removeEventListener('keydown', stray);
      // Focus that something else took while the dialog closed stays there.
      if ((!document.activeElement || document.activeElement === document.body) && prev?.isConnected) prev.focus();
    };
  }, []);
  // A view that replaced the focused control leaves the focus nowhere, and the dialog's own Escape would not hear.
  useEffect(() => {
    if (document.activeElement === document.body) ref.current?.focus();
  });
  return { ref, onKeyDown: (e: ReactKeyboardEvent) => trapTab(ref.current, e) };
}
