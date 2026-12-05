// Idle CPU with the window in front: WebKit fades a focused field's caret at the display rate, and each frame repaints
// and commits (about 3% CPU while nobody types). This WebKit has no `caret-animation`; a transparent caret or a layer of
// its own costs the same. After PARK_AFTER_MS with no input, the app parks the page (app/src-tauri/src/idle_park.rs):
// the window keeps key status, the page reads as a background window's, and the focused element and selection stay. The
// first key, click, scroll or mouse move gives the focus back before the event is delivered, IME keys included.
import { useEffect } from 'react';

export const PARK_AFTER_MS = 10_000;

/** What the rule reads of the focused element and the page. */
export type Focus = {
  tag: string;
  type: string;
  editable: boolean;
  expanded: boolean;
  terminal: boolean;
  optedIn: boolean;
  pageFocused: boolean;
  visible: boolean;
  composing: boolean;
};

/** The input types that draw a caret. */
const CARET_INPUTS = new Set(['text', 'search', 'email', 'url', 'tel', 'password', 'number']);

/**
 * Park only for a safe blinking caret: the message box (`.cbox textarea:not(.hoff-edit)`) or an explicit
 * `data-idle-park` field in a focused, visible page. Never the xterm helper textarea (blur would drop direct mode),
 * never settings draft inputs (blur resets or saves drafts), never while an IME composition or popup menu is open.
 */
export const parkable = (f: Focus) =>
  f.pageFocused &&
  f.visible &&
  !f.composing &&
  !f.expanded &&
  !f.terminal &&
  f.optedIn &&
  (f.editable || f.tag === 'TEXTAREA' || (f.tag === 'INPUT' && CARET_INPUTS.has(f.type)));

/**
 * Tracks synthetic blur/focus events caused by idle-parking so window listeners (notification clear, sidebar blur,
 * unread seen rule, PR front heartbeat) ignore park/wake transitions while real window focus changes still fire.
 *
 * Clears `waking` in a macrotask rather than `queueMicrotask`: on a native browser `focus` event, the event loop runs
 * a microtask checkpoint after each listener, so a microtask queued by the capture listener would clear `waking`
 * before non-capture `focus` listeners run.
 */
export function createParkGuard(scheduleClear: (fn: () => void) => void = (fn) => void setTimeout(fn, 0)) {
  let parked = false;
  let waking = false;
  let gen = 0;
  return {
    beginPark() {
      gen++;
      parked = true;
      waking = false;
    },
    confirmPark(ok: boolean, focusedNow: boolean) {
      if (!parked) return;
      if (!ok || focusedNow) {
        gen++;
        parked = false;
        waking = false;
      }
    },
    onFocusCapture() {
      if (!parked) return false;
      parked = false;
      waking = true;
      const myGen = ++gen;
      scheduleClear(() => {
        if (gen === myGen) waking = false;
      });
      return true;
    },
    onWindowUnpark() {
      gen++;
      const was = parked;
      parked = false;
      waking = false;
      return was;
    },
    isParked() {
      return parked;
    },
    isParkEvent() {
      return parked || waking;
    },
  };
}

const guard = createParkGuard();

/** True while the page is parked in a still-key window. */
export const isIdleParked = () => guard.isParked();

/** True during a park-induced blur or wake-induced focus event dispatch. */
export const isIdleParkEvent = () => guard.isParkEvent();

/** Whether the Nunchiro window is focused (includes parked-in-front state where the macOS window is still key). */
export const windowFocused = () => (typeof document === 'undefined' ? true : document.hasFocus()) || guard.isParked();

/** Calls `fire` once input has been quiet for `after` ms, then waits for the next `input`. At most one timer runs. */
export function quietTimer(after: number, fire: () => void, now = () => Date.now()) {
  let last = now();
  let timer: ReturnType<typeof setTimeout> | undefined;
  const check = () => {
    const left = last + after - now();
    timer = left > 0 ? setTimeout(check, left) : (fire(), undefined);
  };
  return {
    input() {
      last = now();
      timer ??= setTimeout(check, after);
    },
    stop() {
      clearTimeout(timer);
      timer = undefined;
    },
  };
}

/** The events that count as input. `focus` (captured) also re-arms after the app gives the focus back. */
const INPUTS = ['keydown', 'pointerdown', 'pointerup', 'pointermove', 'wheel', 'input', 'compositionstart', 'compositionend', 'focus'] as const;

export function isParkOptedIn(el: HTMLElement): boolean {
  if (el.hasAttribute('data-idle-park')) return true;
  return el.tagName === 'TEXTAREA' && !el.classList.contains('hoff-edit') && el.closest('.cbox') !== null;
}

export function useIdlePark() {
  useEffect(() => {
    if (!('__TAURI_INTERNALS__' in window)) return;
    let composing = false;
    const park = () => {
      const el = document.activeElement;
      if (!(el instanceof HTMLElement)) return;
      const focus: Focus = {
        tag: el.tagName,
        type: el instanceof HTMLInputElement ? el.type : '',
        editable: el.isContentEditable,
        expanded: el.getAttribute('aria-expanded') === 'true',
        terminal: el.classList.contains('xterm-helper-textarea'),
        optedIn: isParkOptedIn(el),
        pageFocused: document.hasFocus(),
        visible: document.visibilityState === 'visible',
        composing,
      };
      if (!parkable(focus)) return;
      guard.beginPark();
      void import('@tauri-apps/api/core')
        .then(({ invoke }) => invoke<boolean>('park_focus'))
        .then(
          (ok) => guard.confirmPark(ok === true, document.hasFocus()),
          () => guard.confirmPark(false, document.hasFocus()),
        );
    };
    const timer = quietTimer(PARK_AFTER_MS, park);
    const input = (e: Event) => {
      if ((e.type === 'focus' && e.target === window) || (e.type !== 'focus' && guard.isParked() && document.hasFocus())) {
        guard.onFocusCapture();
      }
      if (e.type === 'compositionstart' || e.type === 'compositionend') composing = e.type === 'compositionstart';
      timer.input();
    };
    // Sent by the app when the window loses key status while parked: clear park state and emit a real window blur.
    const onUnpark = () => {
      if (guard.onWindowUnpark()) window.dispatchEvent(new FocusEvent('blur'));
    };
    for (const k of INPUTS) window.addEventListener(k, input, { capture: true, passive: true });
    window.addEventListener('nunchiro:idle-unpark', onUnpark);
    timer.input();
    return () => {
      for (const k of INPUTS) window.removeEventListener(k, input, { capture: true });
      window.removeEventListener('nunchiro:idle-unpark', onUnpark);
      guard.onWindowUnpark();
      timer.stop();
    };
  }, []);
}
