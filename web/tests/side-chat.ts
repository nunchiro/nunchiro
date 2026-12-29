// What the side chat specs share: a side chat in a split beside or above the main chat. Real core, fake agents; the asks are put
// into the snapshot frames, and every answer is recorded and acknowledged here, never sent on.
import fs from 'node:fs';
import path from 'node:path';
import type { Page, WebSocketRoute } from '@playwright/test';
import { expect, openWindow, REPO, type Core } from './fixtures';

export const shot = (app: Page, name: string) => {
  const dir = path.join(REPO, '.scratch/shots');
  fs.mkdirSync(dir, { recursive: true });
  return app.screenshot({ path: path.join(dir, `side-chat-${name}.png`) });
};

type Answer = { item: string; answer: { type: string; index?: number } };
export const OPTIONS = ['Use the first', 'Use the second', 'Stop here'];

async function wire(page: Page) {
  const st = { items: {} as Record<string, unknown[]>, owner: [] as unknown[], answers: [] as Answer[], confirmed: [] as unknown[], sent: [] as { id: string; text: string }[], labels: {} as Record<string, string>, kinds: {} as Record<string, object>, refuse: null as null | Promise<void>, push: () => {} };
  const sockets = new Set<WebSocketRoute>();
  let last = '';
  const patch = (raw: string) => {
    const msg = JSON.parse(raw);
    for (const s of msg.sessions ?? []) {
      if (st.items[s.id]) s.pending = st.items[s.id];
      if (st.labels[s.id]) s.label = st.labels[s.id];
      Object.assign(s, st.kinds[s.id]);
    }
    if (st.owner.length) msg.owner_decisions = [...(msg.owner_decisions ?? []), ...st.owner];
    return JSON.stringify(msg);
  };
  await page.routeWebSocket(/\/ws$/, (ws) => {
    sockets.add(ws);
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      const r = f?.request;
      if (r?.op === 'send_text' || r?.op === 'steer_now') st.sent.push({ id: r.id, text: r.text });
      if (r?.op !== 'answer') return server.send(m);
      st.answers.push({ item: r.item, answer: r.answer });
      st.confirmed.push(r.confirmed);
      if (st.refuse) return void st.refuse.then(() => ws.send(JSON.stringify({ id: f.id, response: { Err: 'the other Mac refused it' } })));
      ws.send(JSON.stringify({ id: f.id, response: { Ok: 'Ack' } }));
    });
    server.onMessage((m) => (typeof m === 'string' && m.includes('"event":"snapshot"') ? ws.send(patch((last = m))) : ws.send(m)));
    ws.onClose(() => sockets.delete(ws));
  });
  st.push = () => {
    if (last) for (const ws of sockets) ws.send(patch(last));
  };
  return st;
}

export const ask = (session: string, id: string, kind: string, text: string, labels: string[], extra = {}) => ({
  id,
  session_id: session,
  scope: 'x',
  kind,
  text,
  choices: labels.map((label, i) => ({ label, keys: [String(i + 1)] })),
  sources: ['screen'],
  observed_at: Date.now(),
  actionable: true,
  reconciled: true,
  ...extra,
});
export const question = (s: string, id: string, title: string, options = OPTIONS) =>
  ask(s, id, 'question', `${title}\n\n${options.map((o, i) => `${i ? '  ' : '❯ '}${i + 1}. ${o}`).join('\n')}\n\nEnter to select · ↑/↓ to navigate · Esc to cancel`, options);
export const permission = (s: string, id: string) => ask(s, id, 'permission', 'Bash command\n\n  ls build\n\nDo you want to proceed?\n❯ 1. Yes\n  2. No', ['Yes', 'No'], { risky: false });

/** The main chat in front, with a side chat in a split beside or above it. */
export async function setup(app: Page, core: Core, width = 1000, at: 'left' | 'right' | 'up' = 'right') {
  const project = core.project('agents');
  const main = core.agent(project, 'main', 'never-created').id;
  const side = core.agent(project, 'Side chat', 'never-created').id;
  const st = await wire(app);
  await app.setViewportSize({ width, height: 800 });
  await openWindow(app, {}, core);
  await app.evaluate(
    ([m, s, at]) => {
      localStorage.setItem('nunchiro.side-chat.v1', JSON.stringify([s]));
      localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [m]: [{ id: 'sp-r', side: at, what: `session:${s}` }] }));
    },
    [main, side, at],
  );
  await app.reload();
  await expect(app.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await app.locator(`.tab[data-tab="${main}"]`).click();
  const split = app.locator('[data-split-id="sp-r"]');
  await expect(split.locator('.composer textarea')).toBeVisible();
  return { main, side, st, split, sview: app.locator('.sview') };
}

/** The layout with the tray of what waits above the message box. */
export const TRAY = 'version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal"]\n\n[[root.children]]\nid = "needs-you"\nwidgets = ["needs_you"]\n\n[[root.children]]\nid = "composer"\nwidgets = ["composer"]\n';
