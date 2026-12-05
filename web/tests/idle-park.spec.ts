// Idle CPU: the page asks the app to park a blinking caret only after a quiet spell, and only for a safe opted-in caret
// (chrome/idlePark.ts), hints the app's tray reads (chrome/trayHint.ts), and schedules the board rail at its exact
// deadline (board/useBoardRail.ts). Rules and timers run node side; the park and reads are the app's
// (app/src-tauri/src/idle_park.rs, tray_watch.rs).
import { expect, test } from '@playwright/test';
import { createParkGuard, parkable, quietTimer, type Focus } from '../src/chrome/idlePark';
import { HINT_GAP_MS, trayHinter } from '../src/chrome/trayHint';
import { RAIL_EVERY, railScheduler } from '../src/board/useBoardRail';

const composer: Focus = {
  tag: 'TEXTAREA',
  type: '',
  editable: false,
  expanded: false,
  terminal: false,
  optedIn: true,
  pageFocused: true,
  visible: true,
  composing: false,
};

test('idle_park_only_for_opted_in_blinking_caret_never_terminal_or_settings', () => {
  expect(parkable(composer)).toBe(true);
  expect(parkable({ ...composer, tag: 'DIV', editable: true })).toBe(true); // opted-in contenteditable
  expect(parkable({ ...composer, tag: 'INPUT', type: 'search' })).toBe(true); // opted-in search
  expect(parkable({ ...composer, terminal: true })).toBe(false); // xterm helper textarea: blur would drop direct mode
  expect(parkable({ ...composer, optedIn: false })).toBe(false); // settings / draft fields never park
  expect(parkable({ ...composer, tag: 'INPUT', type: 'text', optedIn: false })).toBe(false);
  expect(parkable({ ...composer, tag: 'INPUT', type: 'checkbox' })).toBe(false); // no caret
  expect(parkable({ ...composer, tag: 'DIV' })).toBe(false); // the key sink of copy mode and the prefix
  expect(parkable({ ...composer, tag: 'BUTTON' })).toBe(false);
});

test('idle_park_never_breaks_a_composition_a_popup_or_a_background_window', () => {
  expect(parkable({ ...composer, composing: true })).toBe(false); // a blur would end the Hangul syllable
  expect(parkable({ ...composer, expanded: true })).toBe(false); // the composer menu closes on blur
  expect(parkable({ ...composer, pageFocused: false })).toBe(false); // already parked, or another window is key
  expect(parkable({ ...composer, visible: false })).toBe(false);
});

test('idle_park_guard_ignores_synthetic_blur_and_wake_focus_but_passes_real_blur', () => {
  const flush: (() => void)[] = [];
  const g = createParkGuard((fn) => flush.push(fn));
  expect(g.isParked()).toBe(false);
  expect(g.isParkEvent()).toBe(false);

  // Park starts: synthetic blur sees isParkEvent()=true and isParked()=true.
  g.beginPark();
  expect(g.isParked()).toBe(true);
  expect(g.isParkEvent()).toBe(true);

  // Confirmed parked (window blurred while still key): stays parked.
  g.confirmPark(true, false);
  expect(g.isParked()).toBe(true);
  expect(g.isParkEvent()).toBe(true);

  // User wakes page: capture focus runs first, clears parked, keeps isParkEvent()=true during synchronous focus dispatch.
  expect(g.onFocusCapture()).toBe(true);
  expect(g.isParked()).toBe(false);
  expect(g.isParkEvent()).toBe(true);
  while (flush.length) flush.shift()!();
  expect(g.isParkEvent()).toBe(false);

  // Declined park (e.g. VoiceOver on or mouse down) resets cleanly.
  g.beginPark();
  g.confirmPark(false, true);
  expect(g.isParked()).toBe(false);
  expect(g.isParkEvent()).toBe(false);

  // Window loses key status while parked: onWindowUnpark clears state so a real blur fires.
  g.beginPark();
  g.confirmPark(true, false);
  expect(g.onWindowUnpark()).toBe(true);
  expect(g.isParked()).toBe(false);
  expect(g.isParkEvent()).toBe(false);
  expect(g.onWindowUnpark()).toBe(false);

  // Stale wake timer and late confirmPark must not clear a later wake cycle.
  g.beginPark();
  expect(g.onFocusCapture()).toBe(true);
  const stale = flush.shift()!;
  g.confirmPark(true, true); // late invoke reply after immediate wake must not clear waking
  expect(g.isParkEvent()).toBe(true);
  g.beginPark();
  g.confirmPark(true, false);
  expect(g.onFocusCapture()).toBe(true);
  stale(); // stale timer from first wake must not clear second wake
  expect(g.isParkEvent()).toBe(true);
  while (flush.length) flush.shift()!();
  expect(g.isParkEvent()).toBe(false);
});

test('idle_park_guard_keeps_waking_true_for_non_capture_listeners_on_real_browser_focus', async ({ page }) => {
  await page.setContent(`
    <button id="outer">outer</button>
    <iframe id="inner" srcdoc="<button id='btn'>inner</button>" style="width:200px;height:100px"></iframe>
  `);
  const frame = page.frameLocator('#inner');
  await frame.locator('#btn').click();

  // Instantiate the real createParkGuard with its default scheduler inside the iframe's window.
  await page.evaluate((fnSrc) => {
    const win = (document.getElementById('inner') as HTMLIFrameElement).contentWindow!;
    const makeGuard = (win as unknown as { Function: typeof Function }).Function(`return (${fnSrc})`) as () => typeof createParkGuard;
    const g = makeGuard()();
    const seen: { which: string; parkEvent: boolean }[] = [];
    // Register a non-capture focus listener before the capture listener (matches App.tsx hook order:
    // notify/tree/useCoreLink mount before useIdlePark) and one after.
    win.addEventListener('focus', () => {
      seen.push({ which: 'before', parkEvent: g.isParkEvent() });
    });
    win.addEventListener(
      'focus',
      (e) => {
        if (e.target === win) g.onFocusCapture();
      },
      { capture: true, passive: true },
    );
    win.addEventListener('focus', () => {
      seen.push({ which: 'after', parkEvent: g.isParkEvent() });
    });
    (win as unknown as Record<string, unknown>).__parkTest = { g, seen };
  }, createParkGuard.toString());

  // Begin park, move focus to the outer document (real browser blur on iframe window), confirm park, then click back in.
  await page.evaluate(() => {
    const win = (document.getElementById('inner') as HTMLIFrameElement).contentWindow!;
    (win as unknown as { __parkTest: { g: ReturnType<typeof createParkGuard> } }).__parkTest.g.beginPark();
  });
  await page.locator('#outer').click();
  const afterBlur = await page.evaluate(() => {
    const win = (document.getElementById('inner') as HTMLIFrameElement).contentWindow!;
    const { g } = (win as unknown as { __parkTest: { g: ReturnType<typeof createParkGuard> } }).__parkTest;
    g.confirmPark(true, win.document.hasFocus());
    return { hasFocus: win.document.hasFocus(), parked: g.isParked() };
  });
  expect(afterBlur.hasFocus).toBe(false);
  expect(afterBlur.parked).toBe(true);

  // Native click into the iframe fires a real browser-dispatched window focus event (empty JS stack -> microtask
  // checkpoint after every listener). Both non-capture listeners must still see isParkEvent() === true.
  await frame.locator('#btn').click();
  const result = await page.evaluate(async () => {
    const win = (document.getElementById('inner') as HTMLIFrameElement).contentWindow!;
    const { g, seen } = (
      win as unknown as {
        __parkTest: {
          g: ReturnType<typeof createParkGuard>;
          seen: { which: string; parkEvent: boolean }[];
        };
      }
    ).__parkTest;
    await new Promise((r) => win.setTimeout(r, 20));
    return { seen, afterTaskParkEvent: g.isParkEvent(), afterTaskParked: g.isParked() };
  });

  expect(result.seen).toEqual([
    { which: 'before', parkEvent: true },
    { which: 'after', parkEvent: true },
  ]);
  expect(result.afterTaskParkEvent).toBe(false);
  expect(result.afterTaskParked).toBe(false);
});

test('idle_park_timer_fires_once_after_quiet_and_rearms_on_input', async () => {
  let fired = 0;
  const timer = quietTimer(80, () => fired++);
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
  timer.input();
  await wait(40);
  timer.input(); // input inside the spell moves the deadline
  await wait(60);
  expect(fired).toBe(0);
  await wait(60);
  expect(fired).toBe(1);
  await wait(150);
  expect(fired).toBe(1); // no timer runs between the park and the next input
  timer.input();
  await wait(150);
  expect(fired).toBe(2);
  timer.input();
  timer.stop();
  await wait(150);
  expect(fired).toBe(2);
});

test('tray_hint_sends_at_once_then_once_a_second_with_the_newest_link_state', async () => {
  const sent: boolean[] = [];
  const hint = trayHinter((l) => sent.push(l));
  const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
  hint(true);
  expect(sent).toEqual([true]); // a change is read at once
  hint(true);
  hint(false); // the link went down within the second: that is what the app hears next
  expect(sent).toEqual([true]);
  await wait(HINT_GAP_MS + 100);
  expect(sent).toEqual([true, false]);
  await wait(HINT_GAP_MS + 100);
  expect(sent).toEqual([true, false]); // nothing new, nothing sent
  hint(true);
  expect(sent).toEqual([true, false, true]);
});

test('board_rail_schedules_exact_deadline_without_1hz_polling', async () => {
  let clock = 10_000;
  let visible = true;
  let lastAct = 0;
  let asks = 0;
  const scheduled: { ms: number; fn: () => void; cleared: boolean }[] = [];
  const sched = railScheduler({
    every: RAIL_EVERY,
    visible: () => visible,
    lastActivity: () => lastAct,
    now: () => clock,
    setTimer: (fn, ms) => {
      const entry = { ms, fn, cleared: false };
      scheduled.push(entry);
      return entry as unknown as ReturnType<typeof setTimeout>;
    },
    clearTimer: (id) => {
      (id as unknown as { cleared: boolean }).cleared = true;
    },
    ask: async () => {
      asks++;
      lastAct = clock;
    },
  });

  // First start asks immediately and schedules a single timer for the exact RAIL_EVERY (4000 ms) deadline.
  sched.start();
  await Promise.resolve();
  await Promise.resolve();
  expect(asks).toBe(1);
  expect(scheduled.length).toBe(1);
  expect(scheduled[0].ms).toBe(RAIL_EVERY);

  // If the Board widget shared a snapshot 2500 ms later, firing at 4000 ms defers to the remaining 2500 ms without asking.
  clock += 2500;
  lastAct = clock;
  clock += 1500;
  scheduled[0].fn();
  expect(asks).toBe(1);
  expect(scheduled.length).toBe(2);
  expect(scheduled[1].ms).toBe(2500);

  // Hiding the page cancels the pending timer; becoming visible resumes at the exact remaining deadline.
  visible = false;
  sched.onVisibility();
  expect(scheduled[1].cleared).toBe(true);
  clock += 1000;
  visible = true;
  sched.onVisibility();
  expect(scheduled.length).toBe(3);
  expect(scheduled[2].ms).toBe(1500);

  sched.stop();
  expect(scheduled[2].cleared).toBe(true);
});
