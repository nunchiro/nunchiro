// Restored launch: the window opens its core link before its first draw, so the first snapshot is on its way while the
// window draws; the link is taken over, not opened twice, and the snapshot it brought shows as before.
import { expect, openWindow, test } from './fixtures';

test('core_preconnect: one core link, opened before the first draw, brings the sessions', async ({ app, core }) => {
  const p = core.project('demo');
  const [a, b] = ['one', 'two'].map((l) => core.shell(p, l).id);
  await app.addInitScript(() => {
    const Real = window.WebSocket;
    const seen: { url: string; drawn: number }[] = [];
    (window as unknown as { coreLinks: typeof seen }).coreLinks = seen;
    window.WebSocket = class extends Real {
      constructor(url: string | URL, protocols?: string | string[]) {
        super(url, protocols);
        if (String(url).endsWith('/ws')) seen.push({ url: String(url), drawn: document.getElementById('root')?.childElementCount ?? -1 });
      }
    } as typeof WebSocket;
  });
  await openWindow(app, {}, core);
  await expect(app.locator(`.tab[data-tab="${a}"]`)).toBeVisible();
  await expect(app.locator(`.tab[data-tab="${b}"]`)).toBeVisible();
  const links = await app.evaluate(() => (window as unknown as { coreLinks: { drawn: number }[] }).coreLinks);
  expect(links).toEqual([{ url: expect.stringMatching(/\/ws$/), drawn: 0 }]);
});
