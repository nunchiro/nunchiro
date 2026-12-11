// A session question (Claude's AskUserQuestion) with its "Type something." row is a reply that takes words in the core's
// projection, the same shape as an owner item question. The chat must show it once: the composer's docked card answers it
// with that card's guards, and the inline reply is only for owner item questions. Real core, fake agent; the pending item
// and its projected ask are put into the snapshot frames here, never sent on.
import type { Page, WebSocketRoute } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';

async function wire(page: Page) {
  const st = { items: {} as Record<string, unknown[]>, asks: [] as unknown[], push: () => {} };
  const sockets: WebSocketRoute[] = [];
  let last = '';
  const patch = (raw: string) => {
    const msg = JSON.parse(raw);
    for (const s of msg.sessions ?? []) if (st.items[s.id]) s.pending = st.items[s.id];
    if (msg.event === 'snapshot' || msg.sessions) msg.asks = st.asks;
    return JSON.stringify(msg);
  };
  await page.routeWebSocket(/\/ws$/, (ws) => {
    sockets.push(ws);
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => (typeof m === 'string' && m.includes('"event":"snapshot"') ? ws.send(patch((last = m))) : ws.send(m)));
  });
  st.push = () => {
    if (last) for (const ws of sockets) ws.send(patch(last));
  };
  return st;
}

const OPTIONS = ['Red', 'Blue', 'Type something.', 'Chat about this'];
const TEXT = `Colour\n\nWhich colour?\n\n${OPTIONS.map((o, i) => `${i ? '  ' : '❯ '}${i + 1}. ${o}`).join('\n')}\n\nEnter to select · ↑/↓ to navigate · Esc to cancel`;

test('session_question_with_words_row_shows_one_answer_surface', async ({ app, core }) => {
  const a = core.agent(core.project('agents'), 'a', 'never-created');
  const st = await wire(app);
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  await expect(app.locator(`.chat[data-session="${a.id}"]`)).toBeVisible();
  st.items[a.id] = [
    {
      id: 'q1',
      session_id: a.id,
      scope: 'x',
      kind: 'question',
      text: TEXT,
      choices: OPTIONS.map((label, i) => ({ label, keys: [String(i + 1)] })),
      sources: ['screen'],
      observed_at: Date.now(),
      actionable: true,
      reconciled: true,
    },
  ];
  st.asks = [
    {
      v: 1,
      id: 'q1',
      shape: 'reply',
      tier: 'tap',
      title: 'Which colour?',
      says: TEXT,
      bound: 'b1',
      actions: [
        { type: 'choose', index: 0, label: 'Red' },
        { type: 'choose', index: 1, label: 'Blue' },
        { type: 'words', index: 2 },
        { type: 'choose', index: 3, label: 'Chat about this' },
      ],
      blocks: a.id,
      who: { session: a.id },
      kind: 'question',
    },
  ];
  st.push();
  await expect(app.locator('.composer .deccard.docked .dc-item[data-item="q1"]')).toHaveCount(1);
  // One answer surface for q1: the docked card, never an inline reply beside it.
  await expect(app.locator('[data-reply-ask][data-item="q1"]')).toHaveCount(0);
  // The tree's row for it is a link to the chat, not an answer surface.
  await expect(app.locator('.chat [data-item="q1"], .composer [data-item="q1"]')).toHaveCount(1);
});
