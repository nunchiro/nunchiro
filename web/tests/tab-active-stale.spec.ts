// An ended bot seat stays readable while selected. Once the user leaves it, only the live seat remains.
import { expect, openWindow, test } from './fixtures';

test('tab_active_not_stale: a replacement keeps the selected seat readable until the user leaves it', async ({ app, core }) => {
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
  // A replacement must not take focus away from the conversation being read.
  const next = core.shell(dir, 'seat-new');
  await expect(tab(next.id)).toBeVisible();
  await expect(tab(old.id)).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('.tab[aria-selected="true"]')).toHaveCount(1);
  await expect(app.locator('.composer .why')).toHaveText('seat-old is closed: read only');
  await tab(a1.id).click();
  await expect(tab(old.id)).toHaveCount(0);
  await expect(tab(next.id)).toBeVisible();
  await expect(app.locator('.tab[aria-selected="true"]')).toHaveCount(1);
  await expect(tab(a1.id)).toHaveAttribute('aria-selected', 'true');
  await expect(app.getByText(/is closed: read only/)).toHaveCount(0);

  // Explicitly closing the selected tab still falls back to its neighbour.
  await tab(next.id).click();
  core.windowClose(next.id);
  await expect(app.locator('.composer .why')).toHaveText('seat-new is closed: read only');
  await app.keyboard.press('Meta+KeyW');
  await expect(tab(next.id)).toHaveCount(0);
  await expect(tab(a1.id)).toHaveAttribute('aria-selected', 'true');
  await expect(app.getByText(/is closed: read only/)).toHaveCount(0);
});
