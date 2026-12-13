// Ticket 1041 lane 4, then the row grammar (docs/design/tree-and-permissions.md): a row's state is its left bar and the
// static `[time] [mark]` slot; there is no dot, no state word and no animation. Nothing the row said before is lost: the
// age, the tooltip words and the counts stay, and the tree's floating layers are glass.
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { patchSnapshots } from './tree-mock-states';

const row = (app: Page, name: string) => app.locator('.tree .row.wt2', { hasText: name });
const blockOf = (r: Locator) => r.locator('xpath=ancestor::div[contains(concat(" ", @class, " "), " sess ")][1]');
const pseudo = (l: Locator, which: '::before' | '::after') =>
  l.evaluate((e, w) => {
    const s = getComputedStyle(e, w);
    return { content: s.content, bg: s.backgroundColor, anim: s.animationName, border: s.borderTopWidth };
  }, which);

async function seed(app: Page, core: Core) {
  const dir = core.project('demo');
  for (const l of ['asks', 'works', 'broke', 'limited', 'rests', 'quick']) core.shell(dir, l);
  const set = await patchSnapshots(app);
  const states = { asks: { waiting: true, wt: true, ask: 'permission' as const }, works: { working: true, wt: true }, broke: { failed: true, wt: true }, limited: { limited: true, wt: true }, rests: { wt: true } };
  set(states);
  await openWindow(app);
  await expect(row(app, 'quick')).toBeVisible();
  set({ ...states, quick: { exited: true } });
  await expect(app.locator('.tree .row.wt2.just', { hasText: 'quick' })).toBeVisible();
}

test('state_light_and_word: each state has its bar and slot mark; the label and the tip keep the words', async ({ app, core }) => {
  await seed(app, core);
  const want: [string, string][] = [
    ['asks', 'need'],
    ['broke', 'fail'],
    ['limited', 'need'],
    ['works', 'work'],
    ['rests', 'idle'],
  ];
  for (const [name, mark] of want) {
    const r = row(app, name);
    await expect(r, name).toHaveAttribute('data-mark', mark);
    await expect(r.locator(':scope > .rslot'), name).toHaveAttribute('data-mark', mark);
    expect(await r.evaluate((e) => [...e.classList].some((c) => c.startsWith('light-'))), `${name}: no light class`).toBe(false);
    await expect(r.locator('.sdot, .sw, .ic'), name).toHaveCount(0);
    expect((await pseudo(r, '::before')).content, `${name}: the left bar`).not.toBe('none');
    // The tooltip and the label keep the whole words.
    await expect(r).toHaveAttribute('aria-label', new RegExp(`^${name}, .+`));
  }
  // Your turn shows its waiting time in the slot; the words stay in the tip.
  await expect(row(app, 'asks').locator('.rslot-t')).not.toHaveText('');
  await expect(row(app, 'asks').locator('.tip')).toContainText(/min/);
  // The your-turn block has the wash and no edge of its own.
  const block = blockOf(row(app, 'asks'));
  await expect(block.locator('.q')).toBeVisible();
  expect((await pseudo(block, '::before')).content, 'no edge on the block').toBe('none');
});

test('finished_is_a_faint_filled_bar: the head bar and the just-finished bar are filled; count and popover stay; glass layers', async ({ app, core }) => {
  const dir = core.project('demo');
  const ids = ['d-1', 'd-2', 'd-3'].map((l) => core.shell(dir, l, '/usr/bin/true').id);
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as { id: string; state: string }[]).filter((s) => ids.includes(s.id) && s.state === 'exited').length).toBe(3);
  await seed(app, core);
  const bars = app.locator('.grp[data-project="demo"] > .row.head .hbars > .hb[data-tone="done"]');
  await expect(bars).toHaveAttribute('data-n', '3');
  await expect(bars.locator('.hbn')).toHaveText('3');
  // Finished is the green light (--light-done), filled, on the head and on the just-finished row.
  const fill = await bars.locator('i').evaluate((e) => getComputedStyle(e).backgroundColor);
  expect(fill).not.toBe('rgba(0, 0, 0, 0)');
  expect(await app.locator('.tree .row.wt2.just').first().evaluate((e) => getComputedStyle(e, '::before').backgroundColor)).toBe(fill);
  await bars.click();
  const pop = app.locator('.hpop');
  await expect(pop).toBeVisible();
  await expect(pop.locator('.hpop-row')).toHaveCount(3);
  const glass = await pop.evaluate((e) => ({ blur: getComputedStyle(e).backdropFilter || getComputedStyle(e).getPropertyValue('-webkit-backdrop-filter') }));
  expect(glass.blur).toContain('blur');
  // The row tip is glass too.
  await expect(row(app, 'broke').locator('.tip')).toHaveClass(/glass/);
});

// The design book (tree rows): row 34, a 14 px slot mark, the working streamline, no your-turn edge.
test('rows_measure_as_the_design_book: row 34, mark 14 px, the working streamline, no your-turn edge', async ({ app, core }) => {
  await seed(app, core);
  const got = {
    row: await row(app, 'works').evaluate((e) => e.getBoundingClientRect().height),
    mark: await row(app, 'works').locator('.rslot .smark').evaluate((e) => e.getBoundingClientRect().width),
    line: await row(app, 'works').evaluate((e) => getComputedStyle(e, '::after').content !== 'none'),
    edge: await blockOf(row(app, 'asks')).evaluate((e) => getComputedStyle(e, '::before').content),
  };
  expect(got).toEqual({ row: 34, mark: 14, line: true, edge: 'none' });
});
