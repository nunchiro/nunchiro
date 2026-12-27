// Ticket 257 (G13): the prompt-cache countdown in the tooltip of a Claude session's tree row. The first three run the real window on a
// real core with the fake Claude (its turns from the agent hooks); the rest read the store node side, on a set clock.
import { expect, test as base } from '@playwright/test';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { defaultBars } from '../src/layout/bars';
import { openWindow, test, type Core } from './fixtures';
import { CacheTimer, cacheClockRunning, FIVE_MIN, ONE_HOUR, trackCache } from '../src/tree/CacheTimer';
import type { Session } from '../src/types';
import { makeT } from './i18n-tables';
import type { Page } from '@playwright/test';

const timer = (app: Page, id: string) => app.locator(`.row.wt2[data-hint-session="${id}"] .cache`);
async function idle(app: Page, core: Core, ttl?: number) {
  if (ttl) await app.addInitScript((v) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ features: { 'tree.cache_ttl': v } })), ttl);
  const s = core.agent(core.project('p'), 'alpha', 'x', true); // a worktree's: the countdown is in a row's tooltip
  await openWindow(app, {}, core);
  core.hook(s.id, 'UserPromptSubmit');
  // The countdown starts at a stop the window saw after a turn it saw: wait for the row to read working first.
  await expect(app.locator(`.row.wt2[data-hint-session="${s.id}"]`)).toHaveAttribute('data-kind', 'work');
  await expect(timer(app, s.id)).toHaveCount(0); // working: nothing yet
  core.hook(s.id, 'Stop');
  return s.id;
}

test('cache_timer_starts_when_claude_session_goes_idle: a turn that ends starts 5:00 in the row\'s tooltip, counting down', async ({ app, core }) => {
  const id = await idle(app, core);
  await expect(timer(app, id)).toHaveText(/in (5:00|4:5\d)$/);
  const first = await timer(app, id).textContent();
  await expect(timer(app, id)).not.toHaveText(first!, { timeout: 3000 }); // it ticks
});

test('cache_timer_clears_when_session_works_again: a new turn takes the countdown away', async ({ app, core }) => {
  const id = await idle(app, core);
  await expect(timer(app, id)).toHaveText(/in (5:00|4:5\d)$/);
  core.hook(id, 'UserPromptSubmit');
  await expect(timer(app, id)).toHaveCount(0);
});

test('cache_timer_one_hour_setting_and_off_switch: 1 h counts from 60:00; Settings > Providers turns it off', async ({ app, core }) => {
  const id = await idle(app, core, ONE_HOUR);
  await expect(timer(app, id)).toHaveText(/in (60:00|59:5\d)$/);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click();
  await app.getByRole('searchbox', { name: 'Search settings' }).fill('Cache timer');
  await app.getByRole('list', { name: 'Matching settings' }).getByRole('button', { name: 'Cache timer · Providers' }).click();
  const sw = app.getByRole('switch', { name: 'Cache timer' });
  await expect(sw).toBeFocused();
  await expect(app.getByRole('radio', { name: '1 hour' })).toBeChecked();
  await sw.uncheck();
  await expect.poll(() => app.evaluate(() => JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}').features)).toMatchObject({ 'tree.cache_ttl': ONE_HOUR, 'tree.cache_timer': false });
  await expect(timer(app, id)).toHaveCount(0);
});

test('cache_timer_tracks_every_project_with_a_scoped_files_view: a Files view nested under p takes nothing from q', async ({ app, core }) => {
  // The tracking is the window's (App.tsx): a widget scoped to one project once pruned every other project's sessions.
  const p = core.project('p');
  const a = core.agent(p, 'alpha', 'x', true);
  const b = core.agent(core.project('q'), 'beta', 'x', true);
  const bars = { ...defaultBars(), nest: { [p]: ['files'] }, open: { [`${p}::files`]: true } };
  await app.addInitScript((v) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ bars: v })), bars);
  await openWindow(app, {}, core);
  for (const s of [a, b]) core.hook(s.id, 'UserPromptSubmit');
  await expect(app.locator(`.row.wt2[data-hint-session="${b.id}"]`)).toBeVisible();
  for (const s of [a, b]) core.hook(s.id, 'Stop');
  await expect(timer(app, b.id)).toHaveText(/in (5:00|4:5\d)$/);
});

// Node side: the store on a clock the test sets, and the one interval it starts, captured.
const t = makeT('en', 'en');
const T0 = 50_000_000;
const sess = (id: string, kind: Session['kind'], working: boolean, more: { state?: string; waiting?: boolean; stale?: boolean; seq?: number } = {}): Session =>
  ({ id, kind, project: '/p', cwd: '/p', label: id, state: more.state ?? 'running', agent_version: null, untested: false, pid: 1, pending: [], completion_seq: more.seq ?? 0, attention: { working, waiting: !!more.waiting, stale: !!more.stale, failed: false, last_activity: 0 } }) as Session;
const html = (...ids: string[]) => renderToStaticMarkup(createElement(CacheTimer, { ids, t }));
/** Runs `body` with Date.now at `clock.at` and setInterval recorded (its callbacks run when the test says). */
function clocked(body: (clock: { at: number; ticks: (() => void)[]; live: () => number }) => void) {
  const real = { now: Date.now, set: globalThis.setInterval, clear: globalThis.clearInterval };
  const clock = { at: T0, ticks: [] as (() => void)[], live: () => 0 };
  const alive = new Set<number>();
  clock.live = () => alive.size;
  Date.now = () => clock.at;
  globalThis.setInterval = ((fn: () => void) => (clock.ticks.push(fn), alive.add(clock.ticks.length), clock.ticks.length)) as unknown as typeof setInterval;
  globalThis.clearInterval = ((h: number) => void alive.delete(h)) as unknown as typeof clearInterval;
  try {
    body(clock);
  } finally {
    trackCache([], true, FIVE_MIN); // nothing left live for the next test
    Object.assign(Date, { now: real.now });
    Object.assign(globalThis, { setInterval: real.set, clearInterval: real.clear });
  }
}

base('cache_timer_says_expired_at_zero: 0:01 before the expiry, "expired" at it, and it stays', () =>
  clocked((clock) => {
    trackCache([sess('a', 'claude', true)], true, FIVE_MIN);
    trackCache([sess('a', 'claude', false)], true, FIVE_MIN);
    expect(html('a')).toContain('expires in 5:00<');
    clock.at = T0 + FIVE_MIN - 1000;
    clock.ticks[0]();
    expect(html('a')).toContain('expires in 0:01<');
    clock.at = T0 + FIVE_MIN;
    clock.ticks[0]();
    expect(html('a')).toContain('The prompt cache has expired');
    expect(html('a')).toContain('data-cache="cold"');
    clock.at = T0 + 2 * FIVE_MIN;
    trackCache([sess('a', 'claude', false)], true, FIVE_MIN); // a later snapshot of the same idle session
    expect(html('a')).toContain('The prompt cache has expired');
  }),
);

base('cache_timer_starts_on_a_turn_the_window_never_saw_working: a finished-turn count that grows starts 5:00; a session first seen idle shows nothing', () =>
  clocked(() => {
    // A turn shorter than one window update: the window sees the session idle before and after, with one more finished turn.
    trackCache([sess('a', 'claude', false), sess('b', 'claude', false, { seq: 3 })], true, FIVE_MIN);
    expect(html('a')).toBe('');
    expect(html('b')).toBe(''); // finished before this window saw it: no known stop
    trackCache([sess('a', 'claude', false, { seq: 1 }), sess('b', 'claude', false, { seq: 3 })], true, FIVE_MIN);
    expect(html('a')).toContain('expires in 5:00<');
    expect(html('b')).toBe('');
  }),
);

base('cache_timer_not_shown_for_codex_or_shell: Codex, shell and ACP sessions that stop working draw nothing', () =>
  clocked(() => {
    const kinds = ['codex', 'shell', 'acp'] as const;
    trackCache(kinds.map((k) => sess(k, k, true)), true, FIVE_MIN);
    trackCache(kinds.map((k) => sess(k, k, false)), true, FIVE_MIN);
    for (const k of kinds) expect(html(k)).toBe('');
    expect(cacheClockRunning()).toBe(false);
  }),
);

base('cache_timer_single_interval_stops_when_none_live: three idle rows share one interval; it stops when the last expires, off stops it too', () =>
  clocked((clock) => {
    const ids = ['x', 'y', 'z'];
    trackCache(ids.map((id) => sess(id, 'claude', true)), true, FIVE_MIN);
    expect(cacheClockRunning()).toBe(false); // all working: no clock
    trackCache(ids.map((id) => sess(id, 'claude', false)), true, FIVE_MIN);
    clock.at = T0 + 60_000;
    trackCache([sess('x', 'claude', false), sess('y', 'claude', false), sess('z', 'claude', true)], true, FIVE_MIN); // z works again
    trackCache(ids.map((id) => sess(id, 'claude', false)), true, FIVE_MIN); // z stops later: its own 5 min
    expect(clock.ticks).toHaveLength(1);
    expect(clock.live()).toBe(1);
    clock.at = T0 + FIVE_MIN;
    clock.ticks[0]();
    expect(clock.live()).toBe(1); // z has a minute left
    expect(html('x')).toContain('The prompt cache has expired');
    expect(html('z')).toContain('expires in 1:00<');
    clock.at = T0 + 60_000 + FIVE_MIN;
    clock.ticks[0]();
    expect(clock.live()).toBe(0);
    expect(cacheClockRunning()).toBe(false);
    // Turned off with a countdown live: the clock stops and the rows draw nothing.
    trackCache(ids.map((id) => sess(id, 'claude', true)), true, FIVE_MIN);
    trackCache(ids.map((id) => sess(id, 'claude', false)), true, FIVE_MIN);
    expect(clock.live()).toBe(1);
    trackCache(ids.map((id) => sess(id, 'claude', false)), false, FIVE_MIN);
    expect(clock.live()).toBe(0);
    expect(html('x')).toBe('');
  }),
);

base('cache_timer_starts_on_done_and_waiting_not_on_stale_or_closed: three starts from the ticket, two non-starts', () =>
  clocked((clock) => {
    const ids = ['done', 'wait', 'stale', 'closed'];
    trackCache(ids.map((id) => sess(id, 'claude', true)), true, FIVE_MIN);
    trackCache([sess('done', 'claude', false, { state: 'exited' }), sess('wait', 'claude', true, { waiting: true }), sess('stale', 'claude', true, { stale: true }), sess('closed', 'claude', false, { state: 'closed' })], true, FIVE_MIN);
    expect(html('done')).toContain('expires in 5:00<'); // exited (resumable): a resume within the TTL still reads the cache
    expect(html('wait')).toContain('expires in 5:00<');
    expect(html('stale')).toBe(''); // a stale turn is still in progress: its cache was last read 20 min ago, not now
    expect(html('closed')).toBe('');
    // A row with several sessions shows the live one closest to expiry; cold only when none is live.
    clock.at = T0 + 60_000;
    trackCache([sess('done', 'claude', false, { state: 'exited' }), sess('wait', 'claude', true), sess('stale', 'claude', true, { stale: true })], true, FIVE_MIN);
    trackCache([sess('done', 'claude', false, { state: 'exited' }), sess('wait', 'claude', false), sess('stale', 'claude', true, { stale: true })], true, FIVE_MIN);
    expect(html('stale', 'wait', 'done')).toContain('expires in 4:00<');
    clock.at = T0 + FIVE_MIN;
    clock.ticks[0]();
    expect(html('done', 'wait')).toContain('expires in 1:00<'); // done is cold, wait has a minute
    clock.at = T0 + 60_000 + FIVE_MIN;
    clock.ticks[0]();
    expect(html('done', 'wait')).toContain('The prompt cache has expired');
  }),
);
