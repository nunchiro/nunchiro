// Design book, tree rows and the five states, in the row grammar (docs/design/tree-and-permissions.md): rows are 34 high
// (compact 24), radius 7; the state is the line under the icon and the static `[time] [mark]` slot, with no dot, no word and no
// animation. Tabs carry the state dot; the open tab is the reading surface joined to the sheet. A face that needs you
// wears the warm outline and glow.
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { patchSnapshots } from './tree-mock-states';

const row = (app: Page, name: string) => app.locator('.tree .row.wt2', { hasText: name });
const css = (l: Locator, ...props: string[]) => l.evaluate((e, p) => Object.fromEntries(p.map((k) => [k, getComputedStyle(e).getPropertyValue(k)])), props);
const token = (app: Page, name: string) =>
  app.evaluate((n) => {
    const probe = document.createElement('i');
    probe.style.color = `var(${n})`;
    document.body.append(probe);
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  }, name);

async function seed(app: Page, core: Core, density?: 'compact') {
  if (density) await app.addInitScript((d) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ density: d, densityPicked: true })), density);
  const dir = core.project('demo');
  for (const l of ['asks', 'works', 'broke', 'limited', 'rests', 'quick']) core.wtShell(dir, l);
  const set = await patchSnapshots(app);
  const states = { asks: { waiting: true, wt: true }, works: { working: true, wt: true }, broke: { failed: true, wt: true }, limited: { limited: true, wt: true }, rests: { wt: true } };
  set(states);
  await openWindow(app);
  await expect(row(app, 'quick')).toBeVisible();
  set({ ...states, quick: { exited: true } });
  await expect(app.locator('.tree .row.wt2.just', { hasText: 'quick' })).toBeVisible();
}

test('row_size_and_dot_per_state: 34 high, radius 7; one line and one slot mark per state, no dot, no word, nothing moves', async ({ app, core }) => {
  await seed(app, core);
  for (const name of ['asks', 'works', 'broke', 'rests', 'quick']) {
    const r = row(app, name);
    expect(await css(r, 'height', 'border-top-left-radius'), name).toEqual({ height: '34px', 'border-top-left-radius': '7px' });
  }
  // Every row ends with its slot: the time (or count) and a 14 px static mark. The seed's working turn has no start time.
  const want: [string, string, RegExp][] = [
    ['asks', 'need', /^(<1m|\d+[mhd]|\d+h \d+m)$/],
    ['works', 'work', /^(\d+:\d\d)?$/],
    ['broke', 'fail', /^(<1m|\d+[mhd]|\d+h \d+m)?$/],
    ['limited', 'need', /^(<1m|\d+[mhd]|\d+h \d+m)?$/],
    ['rests', 'idle', /^(<1m|\d+[mhd]|\d+h \d+m)$/],
    ['quick', 'done', /^(<1m|\d+m)?$/],
  ];
  for (const [name, mark, time] of want) {
    const slot = row(app, name).locator(':scope > .rslot');
    await expect(slot, name).toHaveAttribute('data-mark', mark);
    await expect(slot.locator('.rslot-t'), name).toHaveText(time);
    expect(await slot.locator('.smark').evaluate((e) => (e as HTMLElement).getBoundingClientRect().width), `${name}: a 14 px mark`).toBe(14);
    await expect(row(app, name).locator('.sdot, .sw, .ic'), name).toHaveCount(0);
  }
  // The wash is on the row, or on its block when its decision line shows under it.
  expect(await row(app, 'asks').evaluate((e) => getComputedStyle(e.closest('.sess:has(> .q)') ?? e).backgroundImage)).toContain('linear-gradient');
  // The state colours: the lines take the light tokens.
  expect(await row(app, 'asks').evaluate((e) => getComputedStyle(e.querySelector('.ricon')!, '::after').backgroundColor)).toBe(await token(app, '--light-you'));
  expect(await row(app, 'broke').evaluate((e) => getComputedStyle(e.querySelector('.ricon')!, '::after').backgroundColor)).toBe(await token(app, '--light-bad'));
  // Nothing on a row animates.
  for (const name of ['asks', 'works', 'broke', 'limited', 'rests', 'quick'])
    expect(await row(app, name).evaluate((e) => [e, ...e.querySelectorAll('*')].flatMap((x) => [getComputedStyle(x).animationName, getComputedStyle(x, '::before').animationName]).filter((n) => n !== 'none')), name).toEqual([]);
});

test('compact_rows_are_24', async ({ app, core }) => {
  await seed(app, core, 'compact');
  for (const name of ['asks', 'works', 'broke']) expect((await css(row(app, name), 'height')).height, name).toBe('24px');
});

test('tabs_join_the_sheet: 30 high, radius 8 8 0 0, the open tab on the reading surface, the same dots', async ({ app, core }) => {
  await seed(app, core);
  const shown = app.locator('.tabw:has(> .tab[aria-selected="true"])');
  const other = app.locator('.tabw:has(> .tab[aria-selected="false"])').first();
  for (const t of [shown, other]) expect(await css(t, 'height', 'border-top-left-radius', 'border-bottom-left-radius')).toEqual({ height: '30px', 'border-top-left-radius': '8px', 'border-bottom-left-radius': '0px' });
  // A session tab is its 12 px agent mark, its dot and its name; the open tab always shows its close button (18, radius 5).
  await expect(app.locator('.tabw:has(> .tab[data-tab]) .ticon')).toHaveCount(6);
  expect(await css(shown.locator('.ticon svg'), 'width', 'height')).toEqual({ width: '12px', height: '12px' });
  await expect(app.locator('.tabw:has(> .rtab) .ticon')).toHaveCount(0);
  await app.mouse.move(5, 600);
  const close = shown.locator('> .x');
  await expect(close.locator('svg')).toBeVisible();
  await expect(other.locator('> .x svg')).toBeHidden();
  // The book draws it 18; the window's 24 px hit-target floor (the book's "never under 24") keeps it 24.
  expect(await css(close, 'width', 'height', 'border-top-left-radius')).toEqual({ width: '24px', height: '24px', 'border-top-left-radius': '5px' });
  await expect(other.locator('> .x')).toBeHidden();
  expect(await css(shown, 'padding-left', 'padding-right', 'column-gap')).toEqual({ 'padding-left': '10px', 'padding-right': '6px', 'column-gap': '8px' });
  const bg = (n: string) =>
    app.evaluate((v) => {
      const probe = document.createElement('i');
      probe.style.background = `var(${v})`;
      document.body.append(probe);
      const c = getComputedStyle(probe).backgroundColor;
      probe.remove();
      return c;
    }, n);
  expect((await css(shown, 'background-color'))['background-color']).toBe(await bg('--panel'));
  expect((await css(app.locator('.tabs'), 'background-color'))['background-color']).not.toBe((await css(shown, 'background-color'))['background-color']);
  const dot = (name: string) => app.locator('.tabw', { hasText: name }).locator('.tdot');
  await expect(dot('asks').locator('svg')).toHaveCount(0);
  expect((await css(dot('asks'), 'box-shadow'))['box-shadow']).toContain('10px 2px');
  expect((await css(dot('works'), 'animation-name'))['animation-name']).toBe('breathe');
  expect(await dot('works').evaluate((e) => [(e as HTMLElement).offsetWidth, (e as HTMLElement).offsetHeight])).toEqual([8, 8]);
});

test('face_needs_you_frame: warm outline 1.5 at offset 2 and the glow; no frame otherwise', async ({ app, core }) => {
  await seed(app, core);
  const frame = (you: boolean) =>
    app.evaluate((y) => {
      const f = document.createElement('span');
      f.className = 'face';
      if (y) f.dataset.you = '';
      f.style.setProperty('--s', '16px');
      document.body.append(f);
      const s = getComputedStyle(f);
      const out = { style: s.outlineStyle, width: s.outlineWidth, offset: s.outlineOffset, glow: s.boxShadow };
      f.remove();
      return out;
    }, you);
  const you = await frame(true);
  // A 1 dppx screen draws the 1.5 outline at 1 px; the rule says 1.5.
  expect([you.style, you.offset]).toEqual(['solid', '2px']);
  expect(['1px', '1.5px']).toContain(you.width);
  expect(you.glow).toContain('14px 2px');
  const rest = await frame(false);
  expect([rest.style, rest.glow]).toEqual(['none', 'none']);
});
