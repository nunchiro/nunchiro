// Shared steps for the web-access specs. Browser access is turned on over the window's own socket (Settings has
// no page for it) and the Mac window allows the pairing; a separate browser context plays the phone, served by the core's
// own browser listener.
import { execFileSync } from 'node:child_process';
import net from 'node:net';
import type { Browser, Page } from '@playwright/test';
import { expect, openWindow, ORIGIN, type Core } from './fixtures';
import type { BrowserStatus } from '../src/api';

export async function freePort(): Promise<number> {
  return new Promise((resolve) => {
    const s = net.createServer();
    s.listen(0, '127.0.0.1', () => {
      const port = (s.address() as net.AddressInfo).port;
      s.close(() => resolve(port));
    });
  });
}

// One `browser` frame on the window's own socket (the window token, the window's Origin), as `CoreClient.browserAccess` sends it.
const BROWSER_FRAME = `const [port, token, origin, browser] = process.argv.slice(1);
const ws = new WebSocket('ws://127.0.0.1:' + port + '/ws', { protocols: ['nunchiro.v1', 'nunchiro.token.' + token], headers: { Origin: origin } });
ws.onopen = () => ws.send(JSON.stringify({ id: 1, browser: JSON.parse(browser) }));
ws.onmessage = (e) => { const m = JSON.parse(String(e.data)); if (m.id !== 1) return; process.stdout.write(JSON.stringify(m.response)); ws.close(); };
ws.onerror = () => { process.stdout.write('{"Err":"window socket failed"}'); process.exit(); };`;

/** A web-access operation as the window sends it; the answer is the core's status after it. */
export function browserOp(core: Core, op: { op: 'status' } | { op: 'set'; enabled: boolean; port?: number } | { op: 'revoke'; device: string | null }): BrowserStatus {
  const { port, token } = core.boot();
  const reply = JSON.parse(execFileSync(process.execPath, ['-e', BROWSER_FRAME, String(port), token, ORIGIN, JSON.stringify(op)], { encoding: 'utf8', timeout: 10_000 }));
  if (!reply.Ok) throw new Error(`browser ${op.op} refused: ${JSON.stringify(reply)}`);
  return reply.Ok.status as BrowserStatus;
}

/** Opens the Mac window and turns browser access on at `port`. */
export async function enable(app: Page, core: Core, port: number) {
  await openWindow(app);
  const status = browserOp(core, { op: 'set', enabled: true, port });
  expect(status.problem).toBeNull();
  expect(status.addresses).toContain(`127.0.0.1:${port}`);
}

/** A fresh browser (its own storage, like another device) on the browser listener. */
export async function phone(browser: Browser, url: string) {
  const context = await browser.newContext();
  const page = await context.newPage();
  const errors: string[] = [];
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
  page.on('pageerror', (e) => errors.push(e.message));
  await page.goto(url);
  return { page, errors };
}

/** The whole approval: Pair on the phone, the same code on the Mac, Allow there; the phone then connects. */
export async function pair(app: Page, page: Page) {
  await page.getByRole('button', { name: 'Pair' }).click();
  const code = (await page.locator('[data-pair-code]').innerText()).trim();
  expect(code).toMatch(/^\d{6}$/);
  const sheet = app.getByRole('dialog', { name: 'Browser pairing request' });
  await expect(sheet).toContainText(code);
  await sheet.getByRole('button', { name: 'Allow' }).click();
  await expect(page.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible({ timeout: 10_000 });
  return code;
}
