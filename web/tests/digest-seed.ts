// The Digest page is the core's; this adds one line to it on the socket, as a schedule run would write it
// (home-digest.spec.ts, and the themes sweep).
import type { Page } from '@playwright/test';

/** Returns a switch: once called, the pages the core sends next have no added line (the page's empty state). */
export async function digestLine(app: Page) {
  let on = true;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (on && msg?.response?.Ok?.type === 'daily') msg.response.Ok.digest.lines.push({ at: Date.now() - 60_000, group: 'schedules', text: 'Schedule ran: Release notes' });
      ws.send(msg ? JSON.stringify(msg) : m);
    });
    ws.onMessage((m) => server.send(m));
  });
  return () => void (on = false);
}
