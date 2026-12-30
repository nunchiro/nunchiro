// The heads of the Board have one height, and the first card of a column stands directly under its head. The numbers are those
// of the Board before Done got the menu of its period; this file runs on that Board too.
import type { Page } from '@playwright/test';
import { barEnd, drag, endEdit, icon, sidebar, startEdit } from './d5b';
import { expect, openWindow, test, type Core } from './fixtures';
import { openBoard, seed } from './fixtures/board/coord';

function cards(core: Core) {
  seed(core, [
    { id: 'n', title: 'Asking card', column: 'needs-decision' },
    { id: 't', title: 'Open card', column: 'todo' },
    { id: 'd', title: 'Finished card', column: 'done', moved: 0 },
  ]);
}

/** Per column: from the head to its track, and from the top of the track to the first card. */
const distances = (app: Page, head: string, track: string, card: string, key: string) =>
  app.locator('.board').evaluate(
    (board, q) =>
      Object.fromEntries(
        [...board.querySelectorAll<HTMLElement>(q.head)].map((h) => {
          const id = h.closest<HTMLElement>(`[data-${q.key}]`)!.dataset[q.key]!;
          const track = board.querySelector(`${q.track}[data-${q.key}="${id}"]`)!;
          const top = track.getBoundingClientRect().top;
          const first = track.querySelector(q.card);
          const round = (n: number) => Math.round(n);
          return [id, { head: round(h.getBoundingClientRect().height), track: round(top - h.getBoundingClientRect().bottom), card: first && round(first.getBoundingClientRect().top - top) }];
        }),
      ),
    { head, track, card, key },
  );

for (const colorScheme of ['light', 'dark'] as const) {
  test(`board_heads_watch_${colorScheme}: each column of the watch view starts directly under its head`, async ({ app, core }) => {
    cards(core);
    await app.emulateMedia({ colorScheme });
    await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
    await openBoard(app, core);
    await expect(app.locator('.board .wcard')).toHaveCount(3);
    const all = await distances(app, '.wch', '.wcol', '.wcard', 'bucket');
    // The height itself, one line of text: heads that all grow together are equal too.
    const column = { head: 31, track: 10 };
    expect(all).toMatchObject({ attention: { ...column, card: 8 }, working: column, next: { ...column, card: 8 }, done: column });
  });

  test(`board_heads_columns_${colorScheme}: each column of the columns view starts directly under its head`, async ({ app, core }) => {
    cards(core);
    await app.emulateMedia({ colorScheme });
    await app.addInitScript(() => localStorage.setItem('nunchiro.board.view.centre', '{"lane":"none"}'));
    await openBoard(app, core);
    await expect(app.locator('.board .bcard')).toHaveCount(3);
    const all = await distances(app, '.bch', '.bcell', '.bcard', 'column');
    const column = { head: 29, track: 6 };
    expect(all).toMatchObject({ todo: { ...column, card: 8 }, working: column, 'needs-decision': { ...column, card: 8 }, review: column, done: column });
  });
}

test('board_heads_list: the first card of the narrow list stands at the top of the list', async ({ app, core }) => {
  cards(core);
  await app.addInitScript(() => localStorage.setItem('nunchiro.board.view.right', '{"filters":{"you":false}}'));
  await openWindow(app, {}, core);
  await startEdit(app);
  await drag(app, icon(app, 'right', 'Board'), await barEnd(app, 'right'));
  await endEdit(app);
  const list = sidebar(app, 'right').locator('.board .blist');
  await expect(list.locator('.bli')).toHaveCount(3);
  const inside = await list.evaluate((el) => Math.round(el.querySelector('.bli')!.getBoundingClientRect().top - el.getBoundingClientRect().top - parseFloat(getComputedStyle(el).paddingTop)));
  expect(inside).toBe(0);
});