// Settings > Keys > Hints keyboard drawing: a key shows its glyph and a dot per role (blue: hint letter, orange: kind key),
// the key's name is its accessible name, nothing reads under 11 px, and text and dots hold contrast in the dark and the light scheme.
import { contrast } from '../src/themes/derive';
import { expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';

const hex = (rgb: string) => `#${rgb.match(/\d+/g)!.slice(0, 3).map((v) => Number(v).toString(16).padStart(2, '0')).join('')}`;

test('hints-drawing-legend: a key shows glyph + dots, names in its label, no text under 11 px, contrast in both schemes', async ({ app, core }) => {
  core.shell(core.project('demo'), 'one');
  await openWindow(app);
  await app.keyboard.press('Meta+Comma');
  await goPage(app, 'Keyboard');
  await app.getByRole('button', { name: 'Options ↓' }).click(); // hints are the Keyboard page's last part, reached from the Options link
  // Exact: the page's other groups carry longer names.
  const board = app.locator('.spage > .sbody').getByRole('group', { name: 'Keyboard', exact: true });
  await expect(board).toBeVisible();

  // The legend says what the two colours mean, over the preview and over the drawing.
  await expect(app.locator('.hints-set .leg').filter({ hasText: 'Blue = hint letter' })).toHaveCount(2);
  await expect(app.locator('.hints-set .leg').filter({ hasText: 'Orange = kind key' })).toHaveCount(2);

  // A key face is its glyph only: names live in the key's label.
  await expect(board.locator('[data-code="Digit1"]')).toHaveText('1');
  await expect(board.locator('[data-code="Backquote"]')).toHaveText('`');
  await expect(board.locator('[data-code="Backslash"]')).toHaveText('\\');
  // The prefix keys are kind keys and not label keys: one orange dot, no blue one.
  await expect(board.locator('[data-code="KeyP"]')).toHaveText('p');
  await expect(board.locator('[data-code="KeyP"] .dot')).toHaveCount(1);
  await expect(board.locator('[data-code="KeyP"]')).toHaveAttribute('aria-label', /^p: kind key for Projects$/);
  // w is a Shift filter and a label key: its name says both, and it carries both dots.
  await expect(board.locator('[data-code="KeyW"]')).toHaveAttribute('aria-label', /^w: hint letter, kind key for Panes and splits$/);
  await expect(board.locator('[data-code="KeyW"] .dot')).toHaveCount(2);
  await expect(board.locator('[data-code="Digit1"] .dot[data-type="index"]')).toHaveCount(1);
  await expect(board.locator('.dot[data-type="kind"]')).toHaveCount(2);
  await expect(board.locator('.dot[data-type="filter"]')).toHaveCount(8);

  const small = await board.evaluate((b) =>
    [...b.querySelectorAll('*')].filter((e) => [...e.childNodes].some((n) => n.nodeType === 3 && n.textContent!.trim()) && parseFloat(getComputedStyle(e).fontSize) < 11).map((e) => e.outerHTML),
  );
  expect(small).toEqual([]);

  const low: string[] = [];
  // The window as it paints in each scheme (no motion, so no colour is caught mid-fade).
  for (const scheme of ['dark', 'light'] as const) {
    await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    await expect(app.locator('html')).toHaveAttribute('data-theme', scheme);
    const m = await board.evaluate((b) => {
      // The surface behind an element: its nearest ancestor with an opaque background (as contrast.spec.ts).
      const behind = (e: Element | null): string => {
        for (; e; e = e.parentElement) {
          const c = getComputedStyle(e).backgroundColor;
          if (!/rgba\(.*, 0\)$|transparent/.test(c)) return c;
        }
        return getComputedStyle(document.body).backgroundColor;
      };
      const dots = (scope: Element, bg: string) =>
        [...scope.querySelectorAll('.dot')].map((d) => ({ part: `${(d as HTMLElement).dataset.type ?? 'legend'} dot`, fg: getComputedStyle(d).backgroundColor, bg, min: 3 }));
      const keys = [...b.querySelectorAll('.key')].flatMap((k) => {
        const bg = behind(k);
        return [{ part: 'glyph', fg: getComputedStyle(k.querySelector('.g')!).color, bg, min: 4.5 }, ...dots(k, bg)];
      });
      const legend = [...document.querySelectorAll('.hints-set .leg')].flatMap((leg) => {
        const bg = behind(leg);
        return [{ part: 'legend text', fg: getComputedStyle(leg).color, bg, min: 4.5 }, ...dots(leg, bg)];
      });
      return [...keys, ...legend];
    });
    for (const p of m) {
      const ratio = contrast(hex(p.fg), hex(p.bg));
      if (ratio < p.min) low.push(`${scheme} ${p.part}: ${hex(p.fg)} on ${hex(p.bg)} = ${ratio.toFixed(2)}:1`);
    }
  }
  expect([...new Set(low)]).toEqual([]);
});
