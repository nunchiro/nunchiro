// Ticket 1044: clipboard image names, the "!" shell cue, and /new in the slash menu.
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { give, helpers, type Spec } from './fixtures/images/helpers';

const PNG = (seed: number, name: string): Spec => ({ png: [40, 30, seed, name] });
const chips = (page: Page) => page.locator('.cbox .ichip');
const cbox = (page: Page) => page.locator('.cbox:visible').first();
const area = (page: Page) => cbox(page).locator('textarea:not(.hoff-edit)');

async function start(app: Page, core: { agent: (p: string, l: string, n: string) => { id: string }; project: (n: string) => string }) {
  await app.addInitScript(helpers);
  const a = core.agent(core.project('a'), 'x', 'alpha');
  await openWindow(app, {}, core as never);
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  await expect(area(app)).toBeEditable();
  await area(app).focus();
}

test('pasted clipboard images read Image #N; a real name stays', async ({ app, core }) => {
  await start(app, core as never);
  await give(app, [PNG(1, 'image.png'), PNG(2, 'image.png')]);
  await expect(chips(app)).toHaveCount(2);
  await expect(chips(app).nth(0)).toContainText('Image #1');
  await expect(chips(app).nth(1)).toContainText('Image #2');
  await app.getByRole('button', { name: 'Remove image Image #1' }).click();
  await expect(chips(app)).toHaveCount(1);
  await expect(chips(app).first()).toContainText('Image #1');
  await give(app, [PNG(3, 'photo.png')], 'drop');
  await expect(chips(app).nth(1)).toContainText('photo.png');
});

test('a leading ! marks the box; deleting it or sending clears it', async ({ app, core }) => {
  await start(app, core as never);
  await area(app).pressSequentially('!ls');
  await expect(cbox(app)).toHaveAttribute('data-shell', '');
  await area(app).press('ControlOrMeta+a');
  await area(app).press('Backspace');
  await expect(cbox(app)).toHaveAttribute('data-shell', ''); // the "!" left the text: the empty box stays in bash mode
  await area(app).press('Backspace'); // Backspace on the empty box leaves it
  await expect(cbox(app)).not.toHaveAttribute('data-shell', '');
  await area(app).pressSequentially('!ls');
  await expect(cbox(app)).toHaveAttribute('data-shell', '');
  await area(app).press('Enter');
  await expect(area(app)).toHaveValue('');
  await expect(cbox(app)).not.toHaveAttribute('data-shell', '');
});

test('/n offers /new in a Claude session', async ({ app, core }) => {
  await start(app, core as never);
  await area(app).pressSequentially('/n');
  await expect(app.getByRole('listbox', { name: 'Commands and skills' }).getByRole('option', { name: /^\/new/ })).toBeVisible();
});

const READ_ONLY = 'Read only link. Change it in Settings > Machines.';

test('a read-only linked Mac closes the composer, model menu, Stop and card buttons until changed', async ({ app, core }) => {
  const a = core.agent(core.project('a'), 'x', 'alpha');
  let access = 'read-only';
  let pending: Record<string, unknown>[] = [];
  let lastSnap: { sessions: Record<string, unknown>[] } | null = null;
  const sockets: (() => void)[] = []; // the window can open its socket again: each one gets the pushed snapshot
  const rewrite = (snap: { sessions: Record<string, unknown>[] }) => ({
    ...snap,
    sessions: snap.sessions.map((s) =>
      s.id === a.id
        ? {
            ...s,
            machine: 'macbook',
            attention: { ...(s.attention as Record<string, unknown>), working: true, waiting: false, failed: false, stale: false },
            pending,
          }
        : s,
    ),
  });
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    sockets.push(() => {
      if (lastSnap) ws.send(JSON.stringify(rewrite(lastSnap)));
    });
    ws.onMessage((raw) => {
      if (typeof raw !== 'string') return server.send(raw);
      const msg = JSON.parse(raw) as { id: number; request?: { op: string } };
      if (msg.request?.op === 'machine_status') {
        ws.send(JSON.stringify({
          id: msg.id,
          response: {
            Ok: {
              type: 'machines',
              machines: [{ machine: 'macbook', status: 'x', channel: { state: 'up', since_ms: 0, local_protocol: 2 }, access, projects: {} }],
            },
          },
        }));
      } else {
        server.send(raw);
      }
    });
    server.onMessage((raw) => {
      if (typeof raw !== 'string') return ws.send(raw);
      const msg = JSON.parse(raw) as { event?: string; sessions?: Record<string, unknown>[] };
      if (msg.event === 'snapshot' && Array.isArray(msg.sessions)) {
        lastSnap = msg as { sessions: Record<string, unknown>[] };
        ws.send(JSON.stringify(rewrite(lastSnap)));
      } else {
        ws.send(raw);
      }
    });
  });

  await openWindow(app, {}, core as never);
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  const box = cbox(app);
  const model = box.locator('[data-picker="model"]');
  const stop = box.getByRole('button', { name: 'Stop', exact: true });
  const refresh = () => app.evaluate(() => window.dispatchEvent(new Event('nunchiro:machines-changed')));

  // Phase 1: working remote session on a Read only link.
  await expect(box.locator('.why')).toHaveText(READ_ONLY);
  await expect(area(app)).toBeDisabled();
  await expect(area(app)).toHaveAttribute('aria-describedby', 'composer-why');
  await expect(model).toBeDisabled();
  await expect(model).toHaveAttribute('aria-disabled', 'true');
  await expect(model).toHaveAttribute('title', /Read only link\. Change it in Settings > Machines\./);
  await expect(stop).toHaveCount(0);

  // Changing the link opens the box, model menu and Stop.
  access = 'auto';
  await refresh();
  await expect(area(app)).toBeEnabled();
  await expect(box.locator('.why')).toHaveCount(0);
  await expect(model).toBeEnabled();
  await expect(model).toHaveAttribute('aria-disabled', 'false');
  await expect(stop).toBeVisible();

  // Phase 2: pending permission card on a Read only link shows the note and no buttons; changing the link opens them.
  access = 'read-only';
  pending = [{ id: 'd-ro', session_id: a.id, scope: 'hook', kind: 'permission', text: '{"command":"ls"}', choices: [], observed_at: 1, actionable: true, risky: false }];
  await refresh();
  for (const push of sockets) push();
  const item = app.locator('.deccard .dc-item[data-item="d-ro"]');
  await expect(item.locator('.dc-hint')).toContainText(READ_ONLY);
  await expect(item.locator('.dc-btns')).toHaveCount(0);
  await expect(area(app)).toBeDisabled();
  await expect(model).toBeDisabled();
  await expect(stop).toHaveCount(0);

  access = 'auto';
  await refresh();
  await expect(item.locator('.dc-btns [data-act="allow"]')).toBeEnabled();
  await expect(item.locator('.dc-btns [data-act="deny"]')).toBeEnabled();
  await expect(item).not.toContainText(READ_ONLY);
  await expect(area(app)).toBeEnabled();
  await expect(model).toBeEnabled();
});
