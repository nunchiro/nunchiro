// The chain lives in the transcript. Replay chat pages with colliding cursors across agents.
import fs from 'node:fs';
import path from 'node:path';
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test } from './fixtures';

const start = (core: Core, kind: string) => core.cli('session', 'start', '--kind', kind, '--project', core.project('demo'), '--label', kind).session.id as string;
const at = new Date(2027, 0, 1, 12, 37).getTime();
const size = 60;

async function conversation(app: Page, core: Core, mode: 'one' | 'two' | 'return', count = 90) {
  for (const kind of ['claude', 'codex']) fs.copyFileSync(path.join(REPO, 'crates/nunchiro/tests/fixtures', kind + '-picker'), path.join(core.home, 'bin', kind));
  // A closed predecessor has no open tab of its own. Only the history reader can request it.
  const first = mode === 'return' ? start(core, 'claude') : 'earlier-claude';
  const second = start(core, 'codex');
  const current = mode === 'two' ? start(core, 'claude') : mode === 'return' ? first : second;
  const order = mode === 'two' ? [first, second, current] : [first, second];
  const transfers = mode === 'return' ? [...order, first] : order;
  const logs = new Map<string, { id: string; sender: string; at: number; content: string; status: string; submit: boolean }[]>();
  for (let i = 1; i < transfers.length; i++) {
    const id = transfers[i];
    const content = `Handoff from ${i === 1 ? 'Claude' : 'ACP agent'} (1 turns, session ${transfers[i - 1].slice(0, 8)})\nWork so far`;
    logs.set(id, [{ id: 'send-' + i, sender: 'user', at: at + (i - 1) * 60000, content, status: 'delivered', submit: true }]);
  }
  const reads: { id: string; before?: number }[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      const id = frame.chat;
      if (!order.includes(id)) return server.send(raw);
      reads.push({ id, before: frame.before });
      const n = order.indexOf(id);
      const total = n === 0 ? count : n === 1 && mode !== 'one' ? 4 : size;
      const end = frame.before ? frame.before - 1 : total;
      const start = Math.max(1, end - size + 1);
      const events = Array.from({ length: end - start + 1 }, (_, i) => {
        const cursor = start + i;
        const incoming = logs.get(id)?.[0];
        const marker = incoming && cursor === (n === 0 ? total - 2 : 1);
        const text = marker ? incoming.content : `Message ${n} / ${cursor}`;
        return { schema_version: 1, cursor, data: { kind: 'message', role: marker || cursor % 2 ? 'user' : 'assistant', text } };
      });
      const page = { schema_version: 1, generation: 1, events, end, before: start > 1 ? start : null, banner: null, skipped: 0 };
      ws.send(JSON.stringify({ id: frame.id, response: { Ok: { type: 'chat_page', session: id, page } } }));
    });
    server.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.event !== 'snapshot') return ws.send(raw);
      if (mode !== 'return' && frame.sessions.some((s: { id: string }) => s.id === second)) {
        const source = frame.sessions.find((s: { id: string }) => s.id === second);
        frame.sessions.push({ ...source, id: first, kind: 'claude', state: 'closed', label: 'Claude' });
      }
      for (const s of frame.sessions) {
        const n = order.indexOf(s.id);
        if (n < 0) continue;
        Object.assign(s, {
          conversation: 'chain-test', completion_seq: 1, send_log: logs.get(s.id) ?? [],
          started_at: at - 60000 + n * 60000, attention: { ...s.attention, last_activity: at + n * 60000 },
          model: n === 0 ? 'claude-opus-5-6' : n === 1 ? 'gemini-neon' : null,
          ...(n === 1 ? { kind: 'acp', acp_agent: 'antigravity', label: 'Antigravity' } : {}),
        });
      }
      ws.send(JSON.stringify(frame));
    });
  });
  await openWindow(app, {}, core);
  const tab = app.locator(`.tab[data-tab="${current}"]`);
  await tab.click();
  const chat = app.locator(`.chat[data-session="${current}"]:not([data-off])`);
  const scroll = chat.locator(':scope > .cscroll');
  await expect(scroll).toBeVisible();
  return { chat, scroll, reads, first, current };
}

for (const mode of ['one', 'two', 'return'] as const) {
  test(`one continuous chat after ${mode} hand-off`, async ({ app, core }) => {
    const { chat, scroll, reads, first } = await conversation(app, core, mode);
    const lines = scroll.locator('.conv-div');
    await expect(chat.locator('.cscroll')).toHaveCount(1);
    await expect(chat.locator('.conv-chain, .conv-earlier')).toHaveCount(0);
    await expect.poll(() => scroll.evaluate((el) => el.clientHeight / el.parentElement!.clientHeight)).toBeGreaterThan(0.85);
    const newest = mode === 'return' ? 'Message 0 / 90' : `Message ${mode === 'two' ? 2 : 1} / 60`;
    await expect(scroll.getByText(newest, { exact: true })).toBeInViewport();
    if (mode !== 'return') expect(reads.some((r) => r.id === first)).toBe(false);
    await scroll.hover();
    await app.mouse.wheel(0, mode === 'return' ? -240 : -10000);
    await expect(lines.last()).toBeVisible();
    const previous = mode === 'two' ? 'Message 0 / 89' : 'Message 0 / 87';
    await expect(scroll.getByText(previous, { exact: true })).toBeAttached();
    await expect(lines).toHaveCount(mode === 'one' ? 1 : 2);
    await expect(lines.first()).toHaveText(/Opus 5\.6.*→.*Gemini Neon.*12:37/);
    await expect(lines.first()).toHaveAttribute('title', /Claude.*Antigravity/);
    await expect(lines.first()).toHaveAccessibleName(/Claude.*Antigravity/);
    await expect(lines.first().locator('.agent-logo')).toHaveCount(2);
    if (mode !== 'one') await expect(lines.last()).toContainText(mode === 'return' ? 'Opus 5.6' : 'Claude');
    const earlier = scroll.locator('.crow').filter({ hasText: previous });
    await expect(earlier.getByRole('button', { name: /Edit|Rewind|Fork/ })).toHaveCount(0);
    await expect(earlier.locator('[data-copy]')).toHaveCount(1);
    await expect(scroll.locator('.conv-div', { hasText: 'ACP agent' })).toHaveCount(0);
    if (mode === 'one') {
      const result = await new AxeBuilder({ page: app }).include('.chat:not([data-off])').analyze();
      expect(result.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical').map((v) => v.id)).toEqual([]);
      await app.mouse.wheel(0, -10000);
      await expect.poll(() => reads.some((r) => r.id === first && !!r.before)).toBe(true);
    }
  });
}

test('long hand-off opening @shots', async ({ app, core }) => {
  const { current, scroll } = await conversation(app, core, 'one', 2000);
  const mark = 'nunchiro:chat-drawn ' + current;
  await expect.poll(() => app.evaluate((name) => performance.getEntriesByName(name).length, mark)).toBeGreaterThan(0);
  console.log('chat-drawn ms', await app.evaluate((name) => performance.getEntriesByName(name)[0].startTime, mark));
  await expect(scroll.getByText('Message 1 / 60', { exact: true })).toBeInViewport();
});

test('hand-off screen @shots', async ({ app, core }) => {
  const { scroll } = await conversation(app, core, 'one');
  await scroll.hover();
  await app.mouse.wheel(0, -10000);
  const line = scroll.locator('.conv-div');
  await expect(line).toBeVisible();
  fs.mkdirSync(path.join(REPO, '.scratch/shots'), { recursive: true });
  for (const colorScheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme });
    await expect(app.locator('html')).toHaveAttribute('data-theme', colorScheme);
    for (const width of [1440, 640]) {
      await app.setViewportSize({ width, height: 800 });
      await line.evaluate((el) => el.scrollIntoView({ block: 'center' }));
      await expect(line).toBeInViewport();
      await app.screenshot({ path: path.join(REPO, '.scratch/shots', `handoff-${colorScheme}-${width}.png`), animations: 'disabled' });
    }
  }
});
