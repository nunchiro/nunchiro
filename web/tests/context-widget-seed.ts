// The Context section's counts on the socket and the way to add it (context-widget.spec.ts, and the themes sweep).
import type { Page } from '@playwright/test';
import { expect } from './fixtures/chat/harness';
import type { Session } from '../src/types';

type Counts = { type?: 'unknown'; used?: number; window?: number; used_percentage?: number; model?: string; breakdown?: unknown };
/** `counts`: `{ type: 'unknown' }` is the core's answer when the agent reported no use. `older`: a session on a Mac whose
 *  Nunchiro is too old for the structured chat. `after`: the breakdown the core reports once a refresh came in (Claude wrote its /context table). */
export async function fake(page: Page, counts: Counts, after?: unknown) {
  const overrides = new Map<string, Partial<Session> | ((s: Session) => Partial<Session>)>();
  const refreshes: string[] = [];
  const older = new Set<string>();
  const reads: string[] = [];
  let sessions: Session[] = [];
  const pushes: (() => void)[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const patch = (s: Session) => {
      const o = overrides.get(s.id);
      return typeof o === 'function' ? o(s) : o;
    };
    const push = () => ws.send(JSON.stringify({ event: 'snapshot', sessions: sessions.map((s) => ({ ...s, ...patch(s) })) }));
    pushes.push(push);
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (older.has(frame?.chat)) return ws.send(JSON.stringify({ id: frame.id, response: { Err: 'unsupported_version: macbook runs an older Nunchiro without remote chat support' } }));
      if (frame?.request?.op === 'session_context') {
        reads.push(frame.request.id);
        if (frame.request.refresh) {
          refreshes.push(frame.request.id);
          if (after) counts.breakdown = after;
        }
        ws.send(JSON.stringify({ id: frame.id, response: { Ok: { type: 'session_context', ...counts } } }));
      }
      else server.send(m);
    });
    server.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (frame?.event === 'snapshot') { sessions = frame.sessions; push(); } else ws.send(m);
    });
  });
  return { refreshes, reads, older: (id: string) => void older.add(id), state: (id: string, patch: Partial<Session> | ((s: Session) => Partial<Session>)) => { overrides.set(id, patch); pushes.forEach((p) => p()); } };
}

/** Adds the Inspector from the widget list (Enter on its card puts its icon in the left bar), moves the icon to the right
 *  bar (Alt+Right, as a user does in Layout), opens it there and unfolds its Context section: the Context widget's view
 *  lives on as that section. */
export async function addWidget(page: Page) {
  await page.locator('nav[data-bar="right"] .lay').click();
  const card = page.locator('.lcard[data-card="inspector"]');
  await expect(card).toHaveAttribute('aria-label', /^Inspector widget/);
  await card.focus();
  await page.keyboard.press('Enter');
  await page.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Inspector', exact: true }).focus();
  await page.keyboard.press('Alt+ArrowRight');
  await page.getByRole('toolbar', { name: 'Layout edit' }).getByRole('button', { name: 'Done' }).click();
  const sec = page.locator('.sbar[data-widget="inspector"] [data-sec="context"]');
  // The first click on an icon just moved in Layout is not taken (the bar's own behaviour, outside this ticket): click until it opens.
  await expect(async () => {
    if (!(await sec.count())) await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Inspector', exact: true }).click();
    await expect(sec).toBeVisible({ timeout: 500 });
  }).toPass();
  const head = sec.locator('.insp-acc').first();
  if ((await head.getAttribute('aria-expanded')) !== 'true') await head.click();
  return sec.locator('.ctxw');
}
