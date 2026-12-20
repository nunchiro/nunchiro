// Ticket 203 (needs 80, 171, 172): the pairing dialog on the Mac window is answered only from the window. Esc is Deny
// (one answer, trusted key only), focus goes inside on open, Tab stays inside, focus returns when answered.
// Settings5: focus lands on the dialog itself, never on a button, so a stray Space or Enter pressed on arrival answers
// nothing; Tab then reaches Deny first, then Allow.
import { execFileSync } from 'node:child_process';
import type { BrowserStatus } from '../src/api';
import type { Page } from '@playwright/test';
import { expect, openWindow, ORIGIN, test, type Core } from './fixtures';

test.setTimeout(60_000);

// One `browser` frame on the window's own socket (the window token, the window's Origin), as `CoreClient.browserAccess` sends it.
const BROWSER_FRAME = `const [port, token, origin, browser] = process.argv.slice(1);
const ws = new WebSocket('ws://127.0.0.1:' + port + '/ws', { protocols: ['nunchiro.v1', 'nunchiro.token.' + token], headers: { Origin: origin } });
ws.onopen = () => ws.send(JSON.stringify({ id: 1, browser: JSON.parse(browser) }));
ws.onmessage = (e) => { const m = JSON.parse(String(e.data)); if (m.id !== 1) return; process.stdout.write(JSON.stringify(m.response)); ws.close(); };
ws.onerror = () => { process.stdout.write('{"Err":"window socket failed"}'); process.exit(); };`;

/** A web-access operation as the window sends it; the answer is the core's status after it. */
function browserOp(core: Core, op: { op: 'status' } | { op: 'set'; enabled: boolean; port: number }): BrowserStatus {
  const { port, token } = core.boot();
  const reply = JSON.parse(execFileSync(process.execPath, ['-e', BROWSER_FRAME, String(port), token, ORIGIN, JSON.stringify(op)], { encoding: 'utf8', timeout: 10_000 }));
  if (!reply.Ok) throw new Error(`browser ${op.op} refused: ${JSON.stringify(reply)}`);
  return reply.Ok.status as BrowserStatus;
}

/** Every pairing answer the window sends the core (its WebSocket `browser` frames). */
function answers(app: Page) {
  const sent: { allow: boolean }[] = [];
  app.on('websocket', (ws) =>
    ws.on('framesent', (f) => {
      if (typeof f.payload !== 'string') return;
      try {
        const b = (JSON.parse(f.payload) as { browser?: { op?: string; allow?: boolean } }).browser;
        if (b?.op === 'answer') sent.push({ allow: !!b.allow });
      } catch {
        // Not JSON: not an answer.
      }
    }),
  );
  return sent;
}

/** Ask the listener directly so the Mac sheet sees a real pending request. */
async function ask(app: Page, core: Core) {
  await openWindow(app);
  const status = browserOp(core, { op: 'set', enabled: true, port: 0 });
  expect(status.problem).toBeNull();
  const address = status.addresses.find((a) => a.startsWith('127.0.0.1:'));
  expect(address).toBeDefined();
  const origin = `http://${address}`;
  const before = app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' });
  await before.focus();
  await before.evaluate((e) => e.setAttribute('data-before-dialog', ''));
  const response = await app.request.post(`${origin}/pair`, { headers: { Origin: origin }, data: { name: 'Phone' } });
  expect(response.status()).toBe(200);
  const { code, id } = await response.json();
  expect(code).toMatch(/^\d{6}$/);
  const sheet = app.getByRole('dialog', { name: 'Browser pairing request' });
  await expect(sheet).toContainText(code);
  await expect(sheet).toContainText('From this Mac (same-computer request). An agent could have sent it.');
  // Event-driven (item 4): the dialog is visible a frame before its focus effect has run, and a key pressed in between
  // would reach the element that had focus before it. Wait for the focus itself, never a sleep.
  await expect(sheet).toBeFocused();
  const poll = async () => (await app.request.get(`${origin}/pair/${id}`)).json();
  return { sheet, poll };
}

test('pair_allow: the approved device receives a token only once', async ({ app, core }) => {
  const { sheet, poll } = await ask(app, core);
  await sheet.getByRole('button', { name: 'Allow' }).click();
  await expect(sheet).toHaveCount(0);
  expect(await poll()).toMatchObject({ state: 'allowed', token: expect.any(String) });
  expect(await poll()).toEqual({ state: 'refused' });
  expect(browserOp(core, { op: 'status' }).devices[0].peer).toContain('127.0.0.1');
});

test('pair_esc_denies_once: Esc inside the dialog sends one Deny', async ({ app, core }) => {
  const sent = answers(app);
  const { sheet, poll } = await ask(app, core);
  // The dialog holds focus on open: no button, so no Allow and no Deny by a stray key.
  await expect(sheet).toBeFocused();
  await app.keyboard.press('Escape');
  await app.keyboard.press('Escape'); // a second Esc while the first is in flight or answered adds nothing
  await expect(sheet).toHaveCount(0);
  await app.waitForTimeout(500);
  expect(sent).toEqual([{ allow: false }]);
  expect(await poll()).toEqual({ state: 'refused' });
  expect(browserOp(core, { op: 'status' }).devices).toEqual([]);
});

test('pair_untrusted_keydown_is_ignored: a script-made Esc never answers', async ({ app, core }) => {
  const sent = answers(app);
  const { sheet } = await ask(app, core);
  await sheet.evaluate((el) => {
    el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    document.activeElement?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  });
  await app.waitForTimeout(600);
  await expect(sheet).toBeVisible();
  expect(sent).toEqual([]);
  // The real key still works afterwards. A script-made Esc may move focus in the window behind the sheet; put it on the
  // dialog again, as the user's own click would.
  await sheet.focus();
  await app.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
  expect(sent).toEqual([{ allow: false }]);
});

test('pair_enter_never_allows: Enter on first focus is not an Allow', async ({ app, core }) => {
  const sent = answers(app);
  const { sheet } = await ask(app, core);
  // Settings5: Enter on arrival answers nothing (focus is the dialog); Tab reaches Deny, and Enter there is a Deny.
  await app.keyboard.press('Enter');
  await app.keyboard.press('Tab');
  await expect(sheet.getByRole('button', { name: 'Deny' })).toBeFocused();
  await app.keyboard.press('Enter');
  await expect(sheet).toHaveCount(0);
  await app.waitForTimeout(400);
  expect(sent.filter((s) => s.allow)).toEqual([]);
  expect(sent).toEqual([{ allow: false }]);
});

test('pair_arrival_focus_safe: Space and Enter on arrival answer nothing; Tab reaches Deny then Allow; Esc denies', async ({ app, core }) => {
  const sent = answers(app);
  const { sheet, poll } = await ask(app, core);
  const deny = sheet.getByRole('button', { name: 'Deny' });
  const allow = sheet.getByRole('button', { name: 'Allow' });
  await expect(sheet).toBeFocused();
  await expect(sheet).toHaveAttribute('tabindex', '-1');
  await app.keyboard.press('Space');
  await app.keyboard.press('Enter');
  // Still pending: the dialog is up, nothing was sent, and the phone still waits.
  await expect(sheet).toBeVisible();
  await expect(sheet).toBeFocused();
  expect(sent).toEqual([]);
  expect(await poll()).toEqual({ state: 'waiting' });
  // Tab reaches Deny, then Allow; Shift+Tab from Allow comes back to Deny.
  await app.keyboard.press('Tab');
  await expect(deny).toBeFocused();
  await app.keyboard.press('Tab');
  await expect(allow).toBeFocused();
  await app.keyboard.press('Shift+Tab');
  await expect(deny).toBeFocused();
  expect(sent).toEqual([]);
  await app.keyboard.press('Enter');
  await expect(sheet).toHaveCount(0);
  expect(sent).toEqual([{ allow: false }]);
});

test('pair_arrival_focus_safe: Esc on the dialog denies', async ({ app, core }) => {
  const sent = answers(app);
  const { sheet } = await ask(app, core);
  await expect(sheet).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
  expect(sent).toEqual([{ allow: false }]);
});

test('pair_focus_stays_inside_and_returns: Tab is trapped, focus goes back after the answer', async ({ app, core }) => {
  const sent = answers(app);
  const { sheet } = await ask(app, core);
  const inside = () => sheet.evaluate((el) => el.contains(document.activeElement));
  for (const key of ['Tab', 'Tab', 'Tab', 'Shift+Tab', 'Shift+Tab', 'Shift+Tab', 'Shift+Tab']) {
    await app.keyboard.press(key);
    expect(await inside(), `focus after ${key}`).toBe(true);
  }
  await sheet.getByRole('button', { name: 'Deny' }).click();
  await expect(sheet).toHaveCount(0);
  expect(sent).toEqual([{ allow: false }]);
  await expect(app.locator('[data-before-dialog]')).toBeFocused();
});
