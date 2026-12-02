// The Context widget's counts on the socket and the way to add it (context-widget.spec.ts, and the themes sweep).
import type { Page } from '@playwright/test';
import { expect } from './fixtures/chat/harness';
import type { Session } from '../src/types';

type Counts = { used: number; window: number; model?: string; breakdown?: unknown };
/** `after`: the breakdown the core reports once a refresh came in (Claude wrote its /context table). */
export async function fake(page: Page, counts: Counts, after?: unknown) {
  const overrides = new Map<string, Partial<Session> | ((s: Session) => Partial<Session>)>();
  const refreshes: string[] = [];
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
      if (frame?.request?.op === 'session_context') {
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
  return { refreshes, state: (id: string, patch: Partial<Session> | ((s: Session) => Partial<Session>)) => { overrides.set(id, patch); pushes.forEach((p) => p()); } };
}

/** Adds the Context widget from the widget list (Enter on its card puts its icon in the left bar), moves the icon to the
 *  right bar (Alt+Right, as a user does in Layout), then opens it there. */
export async function addWidget(page: Page) {
  await page.locator('nav[data-bar="right"] .lay').click();
  const card = page.locator('.lcard[data-card="context"]');
  await expect(card).toHaveAttribute('aria-label', /^Context widget/);
  await card.focus();
  await page.keyboard.press('Enter');
  await page.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Context', exact: true }).focus();
  await page.keyboard.press('Alt+ArrowRight');
  await page.getByRole('toolbar', { name: 'Layout edit' }).getByRole('button', { name: 'Done' }).click();
  const w = page.locator('.sbar[data-widget="context"] .ctxw');
  // The first click on an icon just moved in Layout is not taken (the bar's own behaviour, outside this ticket): click until it opens.
  await expect(async () => {
    if (!(await w.count())) await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Context', exact: true }).click();
    await expect(w).toBeVisible({ timeout: 500 });
  }).toPass();
  return w;
}
