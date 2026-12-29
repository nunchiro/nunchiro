// A chat with no message yet shows its headline in the middle of the text area. A question that the core asks in that chat
// stands there too, so the headline makes way for it. Real core; the waiting items are put into the snapshot frames.
import type { Page, WebSocketRoute } from '@playwright/test';
import type { AskView } from '../src/types';
import { chat, expect, openChat, test } from './fixtures/chat/harness';

type Waiting = { asks: AskView[]; pending: object[] };
async function waiting(page: Page, session: string, now: Partial<Waiting>) {
  const last = new Map<WebSocketRoute, string>(); // the window has more than one connection, and each gets the snapshots
  let items = now;
  const send = (socket: WebSocketRoute) => {
    const f = JSON.parse(last.get(socket)!);
    for (const s of f.sessions ?? []) if (s.id === session) s.pending = items.pending ?? [];
    socket.send(JSON.stringify({ ...f, asks: items.asks ?? [] }));
  };
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => (typeof m === 'string' && m.includes('"event":"snapshot"') ? (last.set(ws, m), send(ws)) : ws.send(m)));
  });
  return (next: Partial<Waiting>) => ((items = next), [...last.keys()].forEach(send));
}

const ASK = { v: 1, id: 'item-1', shape: 'reply', tier: 'tap', title: 'Which colour?', bound: 'b', actions: [{ type: 'choose', index: 0, label: 'Blue' }, { type: 'choose', index: 1, label: 'Green' }, { type: 'words' }], kind: 'item' };

test('a_question_in_an_empty_chat_can_be_answered_and_the_headline_comes_back_after_it', async ({ page, chatCore }) => {
  const s = chatCore.chat('question');
  const next = await waiting(page, s.id, {});
  await openChat(page, s.id);
  const view = chat(page, s.id);
  const headline = view.getByRole('heading', { name: 'What should we build in question?' });
  await expect(headline).toBeVisible();
  next({ asks: [{ ...ASK, who: { session: s.id } } as unknown as AskView] });
  const card = view.locator('[data-reply-ask]');
  await expect(card).toBeVisible();
  for (const name of ['Blue', 'Green']) await card.getByRole('button', { name }).click({ trial: true, timeout: 4000 });
  await card.getByRole('textbox').click({ timeout: 4000 });
  await expect(headline).toBeHidden();
  next({});
  await expect(card).toHaveCount(0);
  await expect(headline).toBeVisible();
});

const CARDS: [string, string, string, string[]][] = [
  ['question', 'question', 'Which colour?\n\n❯ 1. Blue\n  2. Green\n\nEnter to select · ↑/↓ to navigate · Esc to cancel', ['Blue', 'Green']],
  ['permission', 'permission', 'Bash command\n\n  pnpm test\n\nDo you want to proceed?\n❯ 1. Yes\n  2. No', ['Yes', 'No']],
  ['plan', 'permission', 'Ready to code?\n\nHere is the plan:\n\n  Paint it blue\n\nWould you like to proceed?\n❯ 1. Yes\n  2. No, keep planning', ['Yes', 'No, keep planning']],
];
// These stand above the message box: the headline points to them and ends where they start.
for (const [what, kind, text, labels] of CARDS)
  test(`a_card_above_the_message_box_is_not_covered_in_an_empty_chat: ${what}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('card');
    await waiting(page, s.id, { pending: [{ id: 'p1', session_id: s.id, scope: 'x', kind, text, choices: labels.map((label, i) => ({ label, keys: [String(i + 1)] })), sources: ['screen'], observed_at: Date.now(), actionable: true, reconciled: true, risky: false }] });
    await openChat(page, s.id);
    const card = page.locator('.composer > .dock .deccard.docked');
    await expect(card).toBeVisible();
    const buttons = card.locator('button:visible:enabled');
    expect(await buttons.count()).toBeGreaterThan(0);
    for (const b of await buttons.all()) await b.click({ trial: true, timeout: 4000 });
    const head = (await chat(page, s.id).locator('.empty .ehead').boundingBox())!;
    expect(head.y + head.height).toBeLessThanOrEqual((await card.boundingBox())!.y);
  });
