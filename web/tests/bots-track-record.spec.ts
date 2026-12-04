// Lead structure m5 F2 (owner decision 11-29; mockup docs/design/lead-structure-m5/, frame F2): a bot is its memory and
// history, not a job title. Its row and its page say how long it has worked with you and how its work went, counted by
// the core (team/track.rs); the one sentence it was made with is on no row and no page head, only in its SOUL.md. A real
// core; its team list gets a track record added on the way to the window, as the core sends one for a bot with tasks.
import type { Page } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { mates, repo, tokenClaude } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const JOB = 'Splits goals into tasks, staffs and reviews them.';
const RECORD = {
  since: Date.UTC(2026, 10, 12, 12),
  tasks: 23,
  places: 2,
  passed: 19,
  reviews: 12,
  found: 3,
  families: { claude: 19, codex: 4 },
  rows: [
    { kind: 'UI', family: 'claude', done: 11, passed: 10, dropped: 0, small: false },
    { kind: 'Tests', family: 'codex', done: 3, passed: 2, dropped: 0, small: true },
  ],
};

async function withRecord(app: Page) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const asked = new Set<number>();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op === 'team_list') asked.add(msg.id);
      server.send(m);
    });
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (!msg || !asked.has(msg.id) || !msg.response?.Ok) return ws.send(m);
      ws.send(JSON.stringify({ ...msg, response: { Ok: { ...msg.response.Ok, records: { 'bot-dalsu': RECORD } } } }));
    });
  });
}

test('bots_track_record (m5 F2): rows and the page say since when and how the work went; no job sentence; the record card counts by kind and family', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  mates(core, [
    { id: 'bot-dalsu', name: 'Dalsu', job: JOB, project, lead: true },
    { id: 'bot-bom', name: 'Bom', job: 'Writes release notes from what landed.' },
  ]);
  await withRecord(app);
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  const view = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots]');
  await expect(view).toBeVisible();
  // The rows: since when and how much, never the job sentence.
  await expect(view.locator('[data-bot="bot-dalsu"] [data-bot-since]')).toContainText('23 recent tasks in 2 projects');
  await expect(view.locator('[data-bot="bot-bom"] [data-bot-since]')).toHaveText('No task with you yet');
  await expect(view).not.toContainText(JOB);
  await expect(view).not.toContainText('Writes release notes from what landed.');
  // The page: the head says since when and which families it ran on; the card counts by kind and family.
  await view.locator('[data-bot="bot-dalsu"]').click();
  const page = app.locator('[data-bot-page="bot-dalsu"]');
  await expect(page.locator('.bot-head [data-bot-since]')).toContainText('23 recent tasks in 2 projects');
  await expect(page.locator('.bot-head')).toContainText('ran on Claude 19 times, on Codex 4');
  await expect(page.locator('.bot-head')).not.toContainText(JOB);
  const card = page.locator('[data-bot-track]');
  await expect(card).toContainText('counted by Nunchiro from the recent task list');
  await expect(card.locator('[data-track-row="UI:claude"]')).toContainText('10 of 11');
  await expect(card.locator('[data-track-row="UI:claude"]')).toContainText('91%');
  await expect(card.locator('[data-track-row="UI:claude"] [data-small]')).toHaveCount(0);
  await expect(card.locator('[data-track-row="Tests:codex"] [data-small]')).toHaveText('small sample');
});
