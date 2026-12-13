// Main reds 11-10, PRODUCT BUG 3: a project head's chevron, name and colour bars take the pointer over 24x24 px
// (WCAG 2.5.8) while their glyphs stay put; where two colours' hit boxes meet, a bar's own box wins over its neighbour's.
// Ticket 401: the layout's resize edges no longer reach into the sidebar (sidebar-edge-hit.spec.ts), so the chevron's box
// answers all 24px (the --hit token) at every sidebar width. The head's bars (HeadBars.tsx) keep the 24px rule.
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, test } from './fixtures';

test('head_targets_take_24px: chevron, name and the colour bar answer the pointer 24px wide, a bar never loses its own glyph', async ({ app, core }) => {
  const p = core.project('nunchiro');
  core.agent(p, 'agent-a', 'go-a');
  core.agent(p, 'agent-b', 'go-b');
  await openWindow(app);
  fs.writeFileSync(path.join(p, 'go-a'), '');
  fs.writeFileSync(path.join(p, 'go-b'), '');
  const head = app.locator('.grp[data-project="nunchiro"] .row.head');
  await expect(head.locator(':scope > .hbars > .hb[data-tone="need"]')).toHaveAttribute('data-n', '2', { timeout: 10_000 });
  await expect(head.locator(':scope > .hbars')).toHaveAttribute('data-dim', 'true'); // the open head's faded bars
  const hits = await head.evaluate((h) => {
    const at = (x: number, y: number) => {
      const b = document.elementFromPoint(x, y)?.closest('button');
      return b ? `${b.className}${b.dataset.tone ? ` ${b.dataset.tone}` : ''}` : '';
    };
    const r = (e: Element) => e.getBoundingClientRect();
    const row = r(h);
    const chev = r(h.querySelector(':scope > .chev svg')!);
    const name = r(h.querySelector(':scope > .n')!);
    const bar = h.querySelector(':scope > .hbars > .hb[data-tone="need"]')!;
    const [glyph, box] = [r(bar.querySelector('i')!), r(bar)];
    const cy = chev.top + chev.height / 2;
    const by = box.top + box.height / 2;
    // Every whole pixel across a 24px span centred on the bar, at its middle row, answers as the bar.
    const mid = box.left + box.width / 2;
    const across = Array.from({ length: 24 }, (_, i) => at(Math.round(mid - 12) + i, by)).filter((c) => c === 'hb need').length;
    return {
      chev: [at(chev.left - 7, cy), at(chev.right + 5, cy), at(chev.left + 5, chev.top - 6), at(chev.left + 5, chev.bottom + 6)],
      name: [at(name.left + name.width / 2, row.top + 1), at(name.left + name.width / 2, row.bottom - 1)],
      bar: [at(glyph.left + 1, glyph.top + 1), at(glyph.right - 1, glyph.bottom - 1), at(mid, box.top - 3), at(mid, box.bottom + 2)],
      across,
    };
  });
  expect(hits).toEqual({ chev: Array(4).fill('chev'), name: ['n', 'n'], bar: Array(4).fill('hb need'), across: 24 });
});

test('chevron_takes_24px: the head chevron answers 24px wide at three sidebar widths', async ({ app, core }) => {
  const ps = ['a1', 'a2', 'a3', 'a4', 'a5', 'a6', 'a7', 'a8', 'a9', 'b1'].map((n) => core.project(n));
  for (const p of ps) core.agent(p, `${path.basename(p)}-ag`, 'go');
  await openWindow(app);
  const head = app.locator('.tree .row.head').first();
  await expect(head).toBeVisible();
  const edge = app.getByRole('separator', { name: 'Resize the left sidebar' });
  const widths: number[] = [];
  for (const dx of [0, -40, 200]) {
    if (dx) {
      const e = (await edge.boundingBox())!;
      await app.mouse.move(e.x + e.width / 2, e.y + 100);
      await app.mouse.down();
      await app.mouse.move(e.x + e.width / 2 + dx, e.y + 100, { steps: 6 });
      await app.mouse.up();
    }
    widths.push(Number(await edge.getAttribute('aria-valuenow')));
    // Every whole pixel across the chevron's box, at its middle row, answers as the chevron; the pixel before it does not.
    const got = await head.evaluate((h) => {
      const c = h.querySelector(':scope > .chev')!.getBoundingClientRect();
      const cy = c.top + c.height / 2;
      const on = (x: number) => !!document.elementFromPoint(x, cy)?.closest('.row.head > .chev');
      const xs = Array.from({ length: Math.round(c.width) }, (_, i) => Math.round(c.left) + i);
      return { w: Math.round(c.width), h: Math.round(c.height), free: xs.filter(on).length, before: on(Math.round(c.left) - 1) };
    });
    expect(got).toEqual({ w: 24, h: 24, free: 24, before: false });
  }
  expect(new Set(widths).size).toBe(3);
});

// Ticket 991 A7: a lone bare bar (one waiting agent) answers the pointer across 24px, not only its glyph.
test('A7 lone_bar_takes_24px', async ({ app, core }) => {
  const p = core.project('solo');
  core.agent(p, 'agent-a', 'go-a');
  await openWindow(app);
  fs.writeFileSync(path.join(p, 'go-a'), '');
  const g = app.locator('.grp[data-project="solo"] .row.head > .hbars > .hb[data-tone="need"]');
  await expect(g).toHaveAttribute('data-n', '1', { timeout: 10_000 });
  const wide = await g.evaluate((b) => {
    const r = b.getBoundingClientRect();
    const y = r.bottom - 2;
    return Array.from({ length: 60 }, (_, i) => Math.round(r.right) + 10 - i).filter((x) => document.elementFromPoint(x, y)?.closest('button') === b).length;
  });
  expect(wide).toBeGreaterThanOrEqual(24);
});
