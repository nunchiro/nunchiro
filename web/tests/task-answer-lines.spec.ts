// The user's answers to task questions: Decisions and the chat of the session that asked show the ones that still need the
// user's eye. Real core; the lines are put into the snapshot frames, as the core projects them.
import type { Page } from '@playwright/test';
import { chat, expect, openChat, test } from './fixtures/chat/harness';

const line = (id: string, bound: string, words?: string) => ({ v: 1, id: `answer:${id}:ask-1`, shape: 'receipt', tier: 'mac_only', title: id, says: 'Which colour?', bound, actions: [], kind: 'task_answer', ...(words && { body: [{ type: 'text', text: words }] }) });
const LINES = [line('t1', 'unknown', 'Blue,\nas on the old page'), line('t2', 'unsent', 'Green'), line('t3', 'waiting')];
const TEXTS = ['t1 · Which colour? — Not sure · may have arrived. It won’t be sent again.Blue,\nas on the old page', 't2 · Which colour? — Not sent · your answer stands on the task card.Green', 't3 · Which colour? — Saved · waiting for the agent to be ready'];

async function answered(page: Page, session: string) {
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m !== 'string' || !m.includes('"event":"snapshot"')) return ws.send(m);
      const f = JSON.parse(m);
      const place = f.sessions?.find((s: { id: string }) => s.id === session)?.project;
      ws.send(JSON.stringify({ ...f, asks: LINES.map((l) => ({ ...l, who: { session, place } })) }));
    });
  });
}

test('task_answer_lines: Decisions and the chat say where an answer is, and words to send by hand can be selected', async ({ page, chatCore }) => {
  const s = chatCore.chat('answers');
  await answered(page, s.id);
  await openChat(page, s.id);
  const gaps: number[][] = [];
  await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Decisions' }).click();
  for (const place of [chat(page, s.id), page.locator('[data-widget-body="decisions"]')]) {
    const lines = place.locator('.reply-ask[role="status"]');
    await expect(lines).toHaveCount(3);
    expect(await lines.allTextContents()).toEqual(TEXTS);
    const select = await lines.locator('.says').evaluateAll((all) => all.map((e) => getComputedStyle(e).getPropertyValue('-webkit-user-select')));
    expect(select).toEqual(['text', 'text']);
    const boxes = await lines.evaluateAll((all) => all.map((e) => e.getBoundingClientRect()).map((r) => ({ top: r.top, bottom: r.bottom })));
    gaps.push(boxes.slice(1).map((b, i) => Math.round(b.top - boxes[i].bottom)));
  }
  expect(gaps[1][0]).toBeGreaterThan(0);
  expect(gaps[0], 'the chat has the gap of Decisions').toEqual(gaps[1]);
  await expect(page.locator('[data-widget-body="decisions"]').getByText('Nothing waiting')).toHaveCount(0);
});
