// The in-window driver's timing (interact_window.js makeProbe) on a fake clock: frames every 16 ms, the posted task
// 2 ms after its frame. Run: node --test scripts/measure/interact_window.test.mjs
import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';

const makeProbe = vm.runInNewContext(`${fs.readFileSync(new URL('./interact_window.js', import.meta.url), 'utf8')}; makeProbe`, {});

function rig(shownAt) {
  let clock = 1000, frames = [], tasks = [], timers = [];
  const env = {
    now: () => clock,
    raf: (f) => frames.push(f),
    post: (f) => tasks.push(f),
    after: (ms, f) => { const t = { at: clock + ms, f }; timers.push(t); return () => { timers = timers.filter((x) => x !== t); }; },
    holds: () => clock >= shownAt,
  };
  const step = () => {
    clock += 16;
    const run = frames; frames = [];
    run.forEach((f) => f(clock));
    clock += 2;
    const posted = tasks; tasks = [];
    posted.forEach((f) => f());
    const due = timers.filter((t) => t.at <= clock); timers = timers.filter((t) => t.at > clock);
    due.forEach((t) => t.f());
  };
  return { env, step, at: () => clock };
}

test('time runs from the press to the end of the first frame that shows the result', async () => {
  const r = rig(1050); // shown from clock 1050: the frame at 1052 is the first that holds
  const p = makeProbe(r.env);
  const done = p.arm({});
  p.start(999); // the press: its event stamp, just before now()
  for (let i = 0; i < 5; i++) r.step();
  // frames at 1016, 1034, 1052 (holds); its task at 1054
  assert.equal(await done, 1054 - 999);
});

test('a result already on screen before the press does not stop the clock until the press', async () => {
  const r = rig(0);
  const p = makeProbe(r.env);
  const done = p.arm({});
  r.step(); r.step(); // shown, but no press yet
  p.start(r.at());
  const t0 = r.at();
  r.step();
  assert.equal(await done, 18);
  assert.equal(t0 + 18, r.at());
});

test('only the first press counts; a stamp from another clock falls back to now(); a miss is null', async () => {
  const r = rig(Infinity);
  const p = makeProbe({ ...r.env, miss: 100 });
  const done = p.arm({});
  p.start(Date.now() * 10); // not on the performance clock
  const t0 = r.at();
  p.start(t0 + 5);
  assert.equal(p.t0, t0);
  for (let i = 0; i < 10; i++) r.step();
  assert.equal(await done, null);
  assert.equal(p.armed, false);
});

const markAfter = vm.runInNewContext(`${fs.readFileSync(new URL('./interact_window.js', import.meta.url), 'utf8')}; markAfter`, {});

test('the chat-drawn mark paired with a press is the first one of that chat at or after the press', () => {
  const name = 'nunchiro:chat-drawn s1';
  const marks = [{ name, startTime: 100 }, { name: 'nunchiro:chat-drawn s2', startTime: 210 }, { name, startTime: 250 }, { name, startTime: 400 }];
  assert.equal(markAfter(marks, name, 200), 250); // the earlier open's mark and another chat's are not this press's
  assert.equal(markAfter(marks, name, 250), 250);
  assert.equal(markAfter(marks, name, 500), null); // no mark yet: a miss
});

const DRIVER_SRC = fs.readFileSync(new URL('./interact_window.js', import.meta.url), 'utf8');

/** Minimal fake WKWebView + sink harness to drive the real interact_window.js IIFE on a virtual clock. */
async function runDriver({
  only = ['chat-open-mark'],
  repeats = 1,
  hidden = false,
  visibilityState = hidden ? 'hidden' : 'visible',
  rafPaused = false,
  onPress = null,
  done = [],
  started = false,
} = {}) {
  let clock = 1000;
  let nextTimerId = 1;
  const timers = new Map();
  let rafQueue = [];
  const marks = [];
  const sent = [];
  const pressed = [];
  const openTabs = new Set();
  let activeTab = null;
  let wsInstance = null;
  const storage = new Map();
  if (done.length || started) {
    storage.set('nunchiro.q4w', JSON.stringify({ done: [...done], cold: [], started }));
  }

  const docListeners = new Map();
  const winListeners = new Map();

  class FakeEvent {
    constructor(type, init = {}) {
      this.type = type;
      Object.assign(this, init);
      this.timeStamp = clock;
    }
  }

  const makeEl = ({ tagName = 'DIV', className = '', textContent = '', dataset = {}, onDispatch = null }) => ({
    tagName,
    className,
    textContent,
    dataset,
    getBoundingClientRect: () => ({ left: 10, top: 10, width: 80, height: 24 }),
    scrollIntoView: () => {},
    closest: () => null,
    contains: (x) => x === this,
    focus: () => {},
    getAttribute: () => null,
    dispatchEvent(ev) {
      if (winListeners.has(ev.type)) {
        for (const fn of winListeners.get(ev.type)) fn(ev);
      }
      if (onDispatch) onDispatch(ev);
      return true;
    },
  });

  const termLabels = { t0: 'shop-t0' };
  const treeEls = new Map();
  for (const id of ['t0', 'ca', 'ch']) {
    treeEls.set(id, makeEl({
      className: 'row wt2',
      dataset: { menuSession: id },
      onDispatch: (ev) => {
        if (ev.type !== 'click') return;
        pressed.push({ kind: 'tree', id, button: ev.button });
        openTabs.add(id);
        activeTab = id;
        if (onPress) onPress({ kind: 'tree', id, state: ctrl });
        if (id === 'ch') {
          sandbox.requestAnimationFrame(() => {
            marks.push({ name: 'nunchiro:chat-drawn ch', startTime: clock });
          });
        }
      },
    }));
  }

  const makeTabEl = (id) => makeEl({
    className: 'tab',
    dataset: { tab: id },
    onDispatch: (ev) => {
      if (ev.type === 'auxclick' && ev.button === 1) {
        pressed.push({ kind: 'tab-close', id, button: ev.button });
        openTabs.delete(id);
        if (activeTab === id) activeTab = null;
      } else if (ev.type === 'click' && ev.button === 0) {
        pressed.push({ kind: 'tab', id, button: ev.button });
        activeTab = id;
        if (onPress) onPress({ kind: 'tab', id, state: ctrl });
      }
    },
  });

  const statusEl = makeEl({ textContent: 'Connected' });
  const treeRoot = makeEl({ className: 'tree' });

  const document = {
    hidden,
    visibilityState,
    activeElement: null,
    body: makeEl({ tagName: 'BODY' }),
    addEventListener(type, fn) {
      if (!docListeners.has(type)) docListeners.set(type, []);
      docListeners.get(type).push(fn);
    },
    execCommand: () => true,
    elementFromPoint: () => null,
    querySelector(sel) {
      if (sel === '.tree') return treeRoot;
      return this.querySelectorAll(sel)[0] ?? null;
    },
    querySelectorAll(sel) {
      if (sel === '[role="status"]') return [statusEl];
      if (sel === '.tree .row' || sel === '.tree .row.wt2' || sel === '[data-menu-session]') return [...treeEls.values()];
      let m;
      if ((m = sel.match(/^\.tree \.row\.wt2\[data-menu-session="([^"]+)"\]$/))) {
        return treeEls.has(m[1]) ? [treeEls.get(m[1])] : [];
      }
      if ((m = sel.match(/^\.tab\[data-tab="([^"]+)"\]$/))) {
        return openTabs.has(m[1]) ? [makeTabEl(m[1])] : [];
      }
      if ((m = sel.match(/^\.term\[data-session="([^"]+)"\]:not\(\[hidden\]\) \.xterm-rows$/))) {
        return activeTab === m[1] ? [makeEl({ textContent: `FIXTURE_READY ${termLabels[m[1]] ?? m[1]}` })] : [];
      }
      if ((m = sel.match(/^\.chat\[data-session="([^"]+)"\] \.clist\[aria-busy="false"\] \.crow$/))) {
        return activeTab === m[1] ? [makeEl({ textContent: 'hello' })] : [];
      }
      return [];
    },
  };

  const ctrl = {
    hide() {
      document.hidden = true;
      document.visibilityState = 'hidden';
      ctrl.rafPaused = true;
      for (const fn of docListeners.get('visibilitychange') ?? []) fn(new FakeEvent('visibilitychange'));
    },
    rafPaused,
  };

  class FakeWebSocket {
    constructor() {
      wsInstance = this;
      sandbox.setTimeout(() => {
        if (this.onopen) this.onopen();
        if (this.onmessage) {
          this.onmessage({
            data: JSON.stringify({
              terms: { 'shop-t0': 't0' },
              chats: { 'chat-a': 'ca', history: 'ch' },
              lead: null,
              long_events: 5000,
              repeats,
              composer_n: 0,
              keys: [],
              card_title: 'Q4 card',
              only,
            }),
          });
        }
      }, 0);
    }
    send(raw) {
      const msg = JSON.parse(raw);
      sent.push(msg);
      if (msg.shot) {
        sandbox.setTimeout(() => {
          if (this.onmessage) this.onmessage({ data: 'k' });
        }, 0);
      }
    }
  }

  class FakeMessageChannel {
    constructor() {
      this.port1 = { onmessage: null };
      this.port2 = {
        postMessage: () => {
          sandbox.setTimeout(() => {
            if (this.port1.onmessage) this.port1.onmessage();
          }, 2);
        },
      };
    }
  }

  const sandbox = {
    document,
    innerWidth: 1440,
    innerHeight: 900,
    location: { reload: () => {} },
    sessionStorage: {
      getItem: (k) => (storage.has(k) ? storage.get(k) : null),
      setItem: (k, v) => { storage.set(k, String(v)); },
    },
    performance: {
      now: () => clock,
      getEntriesByType: (t) => (t === 'mark' ? [...marks] : []),
    },
    WebSocket: FakeWebSocket,
    MessageChannel: FakeMessageChannel,
    PointerEvent: FakeEvent,
    MouseEvent: FakeEvent,
    KeyboardEvent: FakeEvent,
    WheelEvent: FakeEvent,
    addEventListener(type, fn) {
      if (!winListeners.has(type)) winListeners.set(type, []);
      winListeners.get(type).push(fn);
    },
    requestAnimationFrame(fn) {
      rafQueue.push(fn);
      return rafQueue.length;
    },
    setTimeout(fn, ms = 0) {
      const id = nextTimerId++;
      timers.set(id, { at: clock + Math.max(0, ms), fn });
      return id;
    },
    clearTimeout(id) {
      timers.delete(id);
    },
  };
  sandbox.window = sandbox;
  sandbox.__Q4W_SINK__ = 12345;

  vm.runInNewContext(DRIVER_SRC, sandbox);

  const flushMicrotasks = async () => {
    for (let i = 0; i < 20; i++) await Promise.resolve();
  };

  let steps = 0;
  while (steps++ < 5000 && !sent.some((m) => m.done || m.fatal)) {
    await flushMicrotasks();
    if (sent.some((m) => m.done || m.fatal)) break;
    let nextAt = Infinity;
    for (const t of timers.values()) {
      if (t.at < nextAt) nextAt = t.at;
    }
    const nextRafAt = !ctrl.rafPaused && rafQueue.length ? clock + 16 : Infinity;
    const target = Math.min(nextAt, nextRafAt);
    if (!Number.isFinite(target) || target > 60000) break;
    clock = target;
    if (!ctrl.rafPaused && rafQueue.length && nextRafAt <= nextAt) {
      const q = rafQueue;
      rafQueue = [];
      for (const fn of q) fn(clock);
    }
    const due = [...timers.entries()].filter(([, t]) => t.at <= clock);
    for (const [id] of due) timers.delete(id);
    for (const [, t] of due) t.fn();
  }
  await flushMicrotasks();

  return { sent, pressed, elapsedMs: clock - 1000, wsInstance };
}

test('only=[chat-open-mark] skips strip() and finishes cleanly without touching chat-a', async () => {
  const res = await runDriver({ only: ['chat-open-mark'], repeats: 1 });
  assert.equal(res.sent.some((m) => m.fatal), false, `unexpected fatal: ${JSON.stringify(res.sent)}`);
  assert.equal(res.sent.some((m) => m.done === true), true, 'driver should emit {done: true}');
  const chatRow = res.sent.find((m) => m.row === 'chat-open-mark');
  assert.ok(chatRow, 'driver should emit chat-open-mark row');
  assert.equal(chatRow.error, undefined);
  assert.equal(chatRow.opens.length, 1);
  assert.notEqual(chatRow.opens[0][1], null);
  assert.equal(
    res.pressed.some((p) => p.id === 'ca'),
    false,
    `strip() must not run for only=['chat-open-mark'], but pressed: ${JSON.stringify(res.pressed)}`,
  );
});

test('window covered (document.hidden=true) fails fast with "not run: window covered"', async () => {
  const res = await runDriver({ only: ['chat-open-mark'], repeats: 1, hidden: true, rafPaused: true });
  const fatal = res.sent.find((m) => m.fatal);
  assert.ok(fatal, `expected fatal occlusion message, got: ${JSON.stringify(res.sent)}`);
  assert.equal(fatal.fatal, 'not run: window covered');
  assert.equal(res.sent.some((m) => m.row), false, 'must not record bogus rows when window is covered');
  assert.ok(res.elapsedMs < 1000, `expected fast exit, took ${res.elapsedMs} ms`);
});

test('window covered (requestAnimationFrame paused) fails fast with "not run: window covered"', async () => {
  const res = await runDriver({ only: ['chat-open-mark'], repeats: 1, hidden: false, rafPaused: true });
  const fatal = res.sent.find((m) => m.fatal);
  assert.ok(fatal, `expected fatal occlusion message, got: ${JSON.stringify(res.sent)}`);
  assert.equal(fatal.fatal, 'not run: window covered');
  assert.equal(res.sent.some((m) => m.row), false, 'must not record bogus rows when rAF is paused');
  assert.ok(res.elapsedMs < 2000, `expected fast exit under 2 s, took ${res.elapsedMs} ms`);
});

test('window covered mid-run during chat-open-mark aborts with "not run: window covered"', async () => {
  let chPresses = 0;
  const res = await runDriver({
    only: ['chat-open-mark'],
    repeats: 1,
    onPress: ({ kind, id, state }) => {
      if (kind === 'tree' && id === 'ch') {
        chPresses++;
        if (chPresses === 2) state.hide(); // second press is the timed open (first is inside closeFromTree)
      }
    },
  });
  const fatal = res.sent.find((m) => m.fatal);
  assert.ok(fatal, `expected fatal occlusion message, got: ${JSON.stringify(res.sent)}`);
  assert.equal(fatal.fatal, 'not run: window covered');
  assert.equal(res.sent.some((m) => m.row === 'chat-open-mark'), false, 'must not emit a bogus timeout row');
  assert.ok(res.elapsedMs < 3000, `expected fast abort instead of 5 s miss, took ${res.elapsedMs} ms`);
});

test('switch rows still invoke strip() when requested and not yet done', async () => {
  const res = await runDriver({ only: ['switch-chat-to-long-chat'], repeats: 1 });
  assert.equal(res.sent.some((m) => m.done === true), true, 'driver should emit {done: true}');
  assert.equal(res.pressed.some((p) => p.kind === 'tree' && p.id === 'ca'), true, 'strip() should open chat-a for switch rows');
  const sw = res.sent.find((m) => m.row === 'switch-chat-to-long-chat');
  assert.ok(sw, 'driver should emit switch-chat-to-long-chat row');
  assert.equal(sw.error, undefined);
});

