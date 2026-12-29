// The message box fills the height that the user drags, in the chat column and in a zone of its own, and it has no bar along its
// bottom. Without a chosen height it still grows with its text.
import fs from 'node:fs';
import type { Locator, Page } from '@playwright/test';
import { layoutFile } from './d5b';
import { expect, openWindow, test, type Core } from './fixtures';
import { shot } from './side-chat';

const zone = (widgets: string[]) => `\n[[root.children]]\nid = "${widgets.join('-').replace(/[@_]/g, '-')}"\nwidgets = ${JSON.stringify(widgets)}\n`;
const layout = (...zones: string[][]) => `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n${zones.map(zone).join('')}`;

/** The chat in front, with the message box in the chat column, or in a zone above the chat: alone, stacked with the tray, or pinned. */
const PLACES = ['column', 'zone', 'stacked', 'pinned'] as const;
async function open(app: Page, core: Core, place: (typeof PLACES)[number]) {
  const id = core.agent(core.project('agents'), 'main', 'never-created').id;
  const above = { column: null, zone: ['composer'], stacked: ['needs_you', 'composer'], pinned: [`composer@${id}`] }[place];
  if (above) fs.writeFileSync(layoutFile(core), layout(above, ['terminal']));
  await app.setViewportSize({ width: 1000, height: 780 });
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${id}"]`).click();
  if (place === 'stacked') await app.locator('.ztabs').getByRole('tab', { name: 'Composer' }).click();
  const host = place === 'column' ? app.locator('.sview-composer') : app.locator('.layout .lz').filter({ has: app.locator('.composer') }).first();
  const box = host.locator('.cbox');
  const text = box.locator('textarea:not(.hoff-edit)');
  await expect(box.locator('.send')).toBeVisible();
  const gutter = place === 'column' ? app.locator('.composer-gutter') : app.locator('.layout .gutter[data-split="column"]:not(.composer-gutter)').first();
  return { host, box, text, gutter, grows: place === 'column' ? -1 : 1 };
}
const height = async (l: Locator) => (await l.boundingBox())!.height;
async function drag(app: Page, gutter: Locator, by: number) {
  const g = (await gutter.boundingBox())!;
  await app.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
  await app.mouse.down();
  await app.mouse.move(g.x + g.width / 2, g.y + g.height / 2 + by, { steps: 8 });
  await app.mouse.up();
}

for (const place of PLACES)
  test(`composer_fills_${place}: the box and its text field take the height that the user drags`, async ({ app, core }) => {
    const { host, box, text, gutter, grows } = await open(app, core, place);
    const before = { host: await height(host), box: await height(box), text: await height(text) };
    await drag(app, gutter, grows * 150);
    await shot(app, `fill-${place}`);
    expect((await height(host)) - before.host).toBeGreaterThan(130);
    // What the zone won goes to the box, and there to the text field: no empty space under the box.
    expect((await height(box)) - before.box).toBeGreaterThan(130);
    expect((await height(text)) - before.text).toBeGreaterThan(130);
    const [h, send, t] = await Promise.all([host, box.locator('.send'), text].map(async (l) => (await l.boundingBox())!));
    expect(send.y + send.height).toBeLessThanOrEqual(h.y + h.height + 1);
    expect(send.y).toBeGreaterThanOrEqual(t.y + t.height - 1);
    // A long text scrolls inside the field, down only.
    await text.fill(`${'line\n'.repeat(60)}${'x'.repeat(600)}`);
    expect(await text.evaluate((e) => ({ bar: getComputedStyle(e).overflowX, sideways: e.scrollWidth - e.clientWidth > 0, down: e.scrollHeight > e.clientHeight }))).toEqual({ bar: 'hidden', sideways: false, down: true });
    expect(Math.abs((await height(host)) - h.height)).toBeLessThanOrEqual(1);
  });

for (const place of ['column', 'zone'] as const)
  test(`composer_grows_${place}: without a chosen height the box grows with its text and shrinks again`, async ({ app, core }) => {
    const { box, text } = await open(app, core, place);
    const before = await height(box);
    await text.fill('one\ntwo\nthree\nfour\nfive\nsix');
    expect((await height(box)) - before).toBeGreaterThan(40);
    await text.fill('');
    await expect.poll(() => height(box)).toBeLessThanOrEqual(before + 1);
  });

test('composer_stacked_grows: a box behind another tab keeps its own height when its tab is chosen, and grows with its text', async ({ app, core }) => {
  const id = core.agent(core.project('agents'), 'main', 'never-created').id;
  fs.writeFileSync(layoutFile(core), layout(['files', 'composer'], ['terminal']));
  await app.setViewportSize({ width: 1000, height: 780 });
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${id}"]`).click();
  await app.locator('.ztabs').getByRole('tab', { name: 'Composer' }).click();
  const box = app.locator('.layout .lz .cbox').first();
  await expect(box.locator('.send')).toBeVisible();
  const before = await height(box);
  expect(before).toBeLessThan(200);
  await box.locator('textarea:not(.hoff-edit)').fill('one\ntwo\nthree\nfour\nfive\nsix');
  expect((await height(box)) - before).toBeGreaterThan(40);
});

test('composer_double_click: a double-click on the divider gives the automatic height back', async ({ app, core }) => {
  const { host, box, text, gutter } = await open(app, core, 'column');
  const before = await height(box);
  await drag(app, gutter, -150);
  await expect(host).toHaveAttribute('data-sized', '');
  const g = (await gutter.boundingBox())!; // it has no height of its own, so the pointer goes there by hand
  await app.mouse.dblclick(g.x + g.width / 2, g.y + g.height / 2);
  await expect(host).not.toHaveAttribute('data-sized', '');
  await expect.poll(() => height(box)).toBeLessThanOrEqual(before + 1);
  await text.fill('one\ntwo\nthree\nfour\nfive\nsix');
  expect((await height(box)) - before).toBeGreaterThan(40);
});
