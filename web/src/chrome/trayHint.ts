// Idle CPU: the app reads the core for its menu bar count, Dock badge and closed-window alert every second only while
// no linked page can tell it of a change (app/src-tauri/src/tray_watch.rs). This page hears every snapshot that changed,
// so it hints: at once, then at most once a second (the app's own pace). The newest link state is the one sent.

/** The least time between two hints, the app's fastest read. */
export const HINT_GAP_MS = 1000;

/** A hinter that calls `send` at once, then at most once per HINT_GAP_MS, with the last link state it was given. */
export function trayHinter(send: (linked: boolean) => void, now = () => Date.now()) {
  let at = -Infinity;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let next: boolean | undefined;
  const fire = () => {
    timer = undefined;
    if (next === undefined) return;
    const linked = next;
    next = undefined;
    at = now();
    send(linked);
  };
  return (linked: boolean) => {
    next = linked;
    if (timer) return;
    const wait = at + HINT_GAP_MS - now();
    if (wait <= 0) fire();
    else timer = setTimeout(fire, wait);
  };
}

/** The page's hinter: a snapshot came (`true`) or the link went up or down. Outside the app it does nothing. */
export const hintTray = trayHinter((linked) => {
  if (!('__TAURI_INTERNALS__' in window)) return;
  void import('@tauri-apps/api/core').then(({ invoke }) => invoke('core_changed', { linked })).catch(() => {});
});
