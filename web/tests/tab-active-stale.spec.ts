// A shown session whose tab leaves the strip by a path that does not move the shown tab (here a teammate's ended seat,
// dropped once a new seat of the same teammate has a tab) must not stay shown: the strip then had no selected tab while
// the centre still drew the closed seat read only. The tab before it shows, as a close does. The core has no teammate
// seat for a plain shell, so the window's socket is proxied and the two seats are marked by label.
import { expect, openWindow, test } from './fixtures';

test('tab_active_not_stale: the shown seat dropped from the strip hands the shown tab to its strip neighbour', async ({ app, core }) => {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((raw) => {
      if (typeof raw !== 'string' || JSON.parse(raw).event !== 'snapshot') return ws.send(raw);
      const msg = JSON.parse(raw);
      for (const s of msg.sessions ?? []) if (s.label === 'seat-old' || s.label === 'seat-new') s.teammate = 'mate-stale';
      ws.send(JSON.stringify(msg));
    });
  });
  const dir = core.project('stale');
  const a1 = core.shell(dir, 'a1');
  const old = core.shell(dir, 'seat-old');
  await openWindow(app, {}, core);
  const tab = (id: string) => app.locator(`.tab[data-tab="${id}"]`);
  await tab(old.id).click();
  await expect(tab(old.id)).toHaveAttribute('aria-selected', 'true');
  // The seat ends (the window's Close session keeps its done tab) and stays shown, read only.
  core.windowClose(old.id);
  await expect(tab(old.id).locator('.tdot')).toHaveAttribute('data-s', 'done');
  await expect(tab(old.id)).toHaveAttribute('aria-selected', 'true');
  // A new seat of the same teammate opens as a tab; the ended seat's tab goes (useTabs, one tab per seat).
  const next = core.shell(dir, 'seat-new');
  await expect(tab(next.id)).toBeVisible();
  await expect(tab(old.id)).toHaveCount(0);
  await expect(app.locator('.tab[aria-selected="true"]')).toHaveCount(1);
  await expect(tab(a1.id)).toHaveAttribute('aria-selected', 'true');
  await expect(app.getByText(/is closed: read only/)).toHaveCount(0);
});
