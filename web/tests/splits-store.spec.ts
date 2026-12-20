// SPLITS review SHOULDs (ticket 94): windows on one origin keep their own splits, and 📌 puts the widget in the zone the split was in.
import type { Page } from '@playwright/test';
import { parse } from '../src/split/store';
import { expect, openWindow, test, type Core } from './fixtures';
import { drag, icon, readLayout, zone } from './d5b';

const STORE = 'nunchiro.splits.v1';
const agent = (core: Core, label: string) => core.agent(core.project(label), label, 'never-created');
const host = (page: Page) => page.locator('[data-split-host]');
const splits = (page: Page) => page.locator('[data-split-id]');
const stored = (page: Page) => page.evaluate((k) => JSON.parse(localStorage.getItem(k) ?? '{}'), STORE);
const open = async (page: Page, id: string) => {
  await page.locator(`.grp:has(.row.head [data-menu-session="${id}"]) .row.head .n b`).click(); // ticket 570: each session here is the only one of its project, so its head opens it
  await expect(page.locator(`.chat[data-session="${id}"]`)).toBeVisible();
};
async function splitRight(page: Page, widget = 'Diff') {
  const b = (await host(page).boundingBox())!;
  await drag(page, icon(page, 'right', widget), { x: b.x + b.width - 30, y: b.y + b.height / 2 });
}
/** A second window of the same origin and storage, bound to the same core. */
async function secondWindow(page: Page, core: Core) {
  const w = await page.context().newPage();
  await w.addInitScript((boot) => {
    window.__NUNCHIRO__ = boot;
  }, core.boot());
  return w;
}

test('two_windows_keep_their_own_splits', async ({ app, core }) => {
  const a = agent(core, 'a');
  const b = agent(core, 'b');
  const other = await secondWindow(app, core);
  await openWindow(app, {}, core);
  await openWindow(other, {}, core);
  await open(app, a.id);
  await open(other, b.id);
  await splitRight(app);
  await expect(splits(app)).toHaveCount(1);
  await splitRight(other);
  await expect(splits(other)).toHaveCount(1);
  // The second window's write did not drop the first window's split.
  expect(Object.keys(await stored(app)).sort()).toEqual([a.id, b.id].sort());
  await app.reload();
  await open(app, a.id);
  await expect(splits(app)).toHaveCount(1);
  await other.reload();
  await open(other, b.id);
  await expect(splits(other)).toHaveCount(1);
  // Closing one window's split removes nothing from the other's.
  await splits(other).getByRole('button', { name: 'Close split' }).click();
  await expect(splits(other)).toHaveCount(0);
  expect(Object.keys(await stored(app))).toEqual([a.id]);
});

test('old_split_store_still_loads', async ({ app, core }) => {
  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  // The merged format: session id -> [{ id, side, what }].
  await app.evaluate(([k, s]) => localStorage.setItem(k, JSON.stringify({ [s]: [{ id: 'old-1', side: 'down', what: 'diff' }] })), [STORE, a.id]);
  await app.reload();
  await open(app, a.id);
  await expect(splits(app)).toHaveCount(1);
  await expect(splits(app)).toHaveAttribute('data-side', 'down');
  await expect(splits(app).getByRole('button', { name: 'Keep in layout' })).toBeVisible();
});

test('pin_lands_where_the_split_was', async ({ app, core }) => {
  const a = agent(core, 'a');
  // A terminal pinned to another session sits first in the layout; the session view is still the `terminal` zone.
  await openWindow(app, {}, core);
  core.cli('layout', 'edge', 'left', 'terminal', '--pin', 'elsewhere');
  await expect(zone(app, 'terminal-2')).toBeVisible();
  await open(app, a.id);
  await splitRight(app);
  await splits(app).getByRole('button', { name: 'Keep in layout' }).click();
  await expect.poll(() => readLayout(core)).toMatch(/"diff"/);
  const diff = (await zone(app, 'diff').boundingBox())!;
  const main = (await zone(app, 'terminal').boundingBox())!;
  const first = (await zone(app, 'terminal-2').boundingBox())!;
  // Right of the session view, touching it; not beside the pinned terminal on the far left.
  expect(Math.abs(diff.x - (main.x + main.width))).toBeLessThan(2);
  expect(diff.x).toBeGreaterThan(first.x + first.width);
});

test('bad_split_entry_drops_only_itself', async ({ app, core }) => {
  // Pure parse(): bad shape, non-array session, self-session, duplicate split id and duplicate session: drop only the bad entry.
  expect(
    parse({
      badList: 'not-an-array',
      s1: [
        { id: 'ok-1', side: 'right', what: 'diff' },
        { id: 123, side: 'left', what: 'board' },
        { id: 'bad-what', side: 'down', what: 'not-a-widget' },
        { id: 'self', side: 'up', what: 'session:s1' },
        { id: 'dup-id', side: 'left', what: 'files' },
        { id: 'sess-1', side: 'down', what: 'session:child-1' },
      ],
      s2: [
        { id: 'dup-id', side: 'right', what: 'board' },
        { id: 'dup-sess', side: 'right', what: 'session:child-1' },
        { id: 'ok-2', side: 'left', what: 'browser' },
      ],
    }),
  ).toEqual({
    s1: [
      { id: 'ok-1', side: 'right', what: 'diff' },
      { id: 'dup-id', side: 'left', what: 'files' },
      { id: 'sess-1', side: 'down', what: 'session:child-1' },
    ],
    s2: [{ id: 'ok-2', side: 'left', what: 'browser' }],
  });

  // End-to-end reload: a bad entry in storage does not wipe valid splits.
  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  await app.evaluate(
    ([k, s]) =>
      localStorage.setItem(
        k,
        JSON.stringify({
          [s]: [
            { id: 'keep-1', side: 'right', what: 'diff' },
            { id: 'drop-1', side: 'left', what: 'bogus-kind' },
          ],
        }),
      ),
    [STORE, a.id],
  );
  await app.reload();
  await open(app, a.id);
  await expect(splits(app)).toHaveCount(1);
  await expect(splits(app)).toHaveAttribute('data-split-id', 'keep-1');
});

test('other_window_splits_survive_a_bad_entry', async ({ app, core }) => {
  const a = agent(core, 'a');
  const b = agent(core, 'b');
  const other = await secondWindow(app, core);
  await openWindow(app, {}, core);
  await openWindow(other, {}, core);
  await open(app, a.id);
  await open(other, b.id);
  await splitRight(other, 'Diff');
  await expect(splits(other)).toHaveCount(1);

  // Inject a bad entry into storage alongside window 2's valid split (and a duplicate-id collision).
  await app.evaluate(
    ([k, sb]) => {
      const cur = JSON.parse(localStorage.getItem(k) ?? '{}') as Record<string, unknown[]>;
      cur[sb] = [...(cur[sb] ?? []), { id: 'bad-entry', side: 'left', what: 'not-a-kind' }];
      cur['corrupt-session'] = [{ id: 99, side: 'right', what: 'diff' }];
      localStorage.setItem(k, JSON.stringify(cur));
    },
    [STORE, b.id],
  );

  // Window 1 adds its own split: cross-window merge keeps window 2's valid split and drops only the bad entries.
  await splitRight(app, 'Board');
  await expect(splits(app)).toHaveCount(1);
  const now = (await stored(app)) as Record<string, { id: string; what: string }[]>;
  expect(Object.keys(now).sort()).toEqual([a.id, b.id].sort());
  expect(now[b.id].map((x) => x.what)).toEqual(['diff']);
  expect(now[a.id].map((x) => x.what)).toEqual(['board']);

  await other.reload();
  await open(other, b.id);
  await expect(splits(other)).toHaveCount(1);
});

test('stored_terminal_split_reads_as_pty', async ({ app, core }) => {
  expect(parse({ s1: [{ id: 'old-term', side: 'right', what: 'terminal' }] })).toEqual({
    s1: [{ id: 'old-term', side: 'right', what: 'pty' }],
  });

  const a = agent(core, 'a');
  await openWindow(app, {}, core);
  await app.evaluate(
    ([k, s]) => localStorage.setItem(k, JSON.stringify({ [s]: [{ id: 'old-term', side: 'right', what: 'terminal' }] })),
    [STORE, a.id],
  );
  await app.reload();
  await open(app, a.id);
  await expect(splits(app)).toHaveCount(1);
  await expect(splits(app).locator(`.term[data-session="${a.id}"]`)).toBeVisible();
  await expect(splits(app).getByRole('button', { name: 'Keep in layout' })).toHaveCount(0);
  await app.keyboard.press('Meta+KeyJ');
  await expect(app.locator('[data-side-pane] .empty')).toContainText('in a split');
});
