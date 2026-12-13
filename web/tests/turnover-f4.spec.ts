// Coordinator turnover (team/turnover.rs; approved lead-structure mockup, frame F4). The core's turnover state is stood in
// for on a fake Claude seat's snapshot row, and team_turnover is answered and counted here; the check itself, the fresh
// session and the note in its first prompt are covered in crates/nunchiro-core/src/team/tests/turnover.rs.
// Shots go to .scratch/shots (turnover-f4-<scheme>.png).
import type { Page } from '@playwright/test';
import { append, chat, expect, openChat, rec, test } from './fixtures/chat/harness';
import type { Session, Turnover } from '../src/types';

const FAILED: Turnover = {
  state: 'failed',
  turn: 150,
  asked: Date.now() - 4 * 60_000,
  at: new Date(2026, 10, 29, 5, 58).getTime(),
  written: Date.now() - 2 * 60_000,
  missing: ['Japanese and Korean', 'the 100 ms check'],
  note: '# Handoff\n- Keyboard map merged into the working branch',
};

async function fake(page: Page, project: string) {
  let turnover: Turnover | null = FAILED;
  let sessions: Session[] = [];
  const pushes: (() => void)[] = [];
  const asked: string[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const push = () => ws.send(JSON.stringify({ event: 'snapshot', sessions: sessions.map((s) => (s.project === project ? { ...s, teammate: 'lead-p', ...(turnover ? { turnover } : {}) } : s)) }));
    pushes.push(push);
    ws.onMessage((m) => {
      const r = typeof m === 'string' ? JSON.parse(m) : null;
      if (r?.request?.op === 'team_list') return ws.send(JSON.stringify({ id: r.id, response: { Ok: { type: 'team', teammates: [{ id: 'lead-p', name: 'Settings search', job: 'lead', kind: 'claude', project, lead: true }], bots: [], home: '' } } }));
      if (r?.request?.op === 'team_turnover') {
        asked.push(`${r.request.how} ${r.request.session}`);
        return ws.send(JSON.stringify({ id: r.id, response: { Ok: { type: 'ack' } } }));
      }
      server.send(m);
    });
    server.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (frame?.event === 'snapshot') ((sessions = frame.sessions), push());
      else ws.send(m);
    });
  });
  return { asked, set: (t: Turnover | null) => ((turnover = t), pushes.forEach((p) => p())) };
}

test('turnover_failed_card: the check rows, the waiting sentence, the three buttons; the row needs you; ⌘↩ and Start anyway ask the core', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  append(s.file, rec.user('Translations next.'), rec.assistant('Translations are in for 5 of 7 languages. Japanese and Korean are with Search index.'), rec.end());
  const { asked } = await fake(page, s.cwd);
  await openChat(page, s.id);
  const card = chat(page, s.id).locator('[data-turnover="failed"] .to-card');
  await expect(card.locator('.to-hd')).toHaveText(/Handoff check failed\s*turn budget reached at 150 · \d\d:\d\d/);
  await expect(card.locator('[data-check="notes"]')).toHaveText(/Notes written\s*handoff\.md · 2 min ago/);
  await expect(card.locator('[data-check="tasks"]')).toHaveText(/Task list: 2 open tasks are not in the notes\s*Japanese and Korean, the 100 ms check/);
  await expect(card.locator('.to-fine')).toHaveText('The old session is still open and waits. Nothing new starts until you pick.');
  await expect(card.getByRole('button')).toHaveText(['Show note', 'Start anyway', 'Ask it to finish the note ⌘↩']);
  // The tree row reads as your turn.
  await expect(page.locator(`.tree button.row.wt2[data-hint-session="${s.id}"] .rslot`)).toHaveAttribute('data-mark', 'need'); // a Lead row: its slot
  // Show note opens the note in place.
  await card.getByRole('button', { name: 'Show note' }).click();
  await expect(card.locator('.to-note')).toContainText('Keyboard map merged');
  // ⌘↩ with an empty composer asks it to finish the note; Start anyway starts the fresh session.
  await page.locator('#composer').focus();
  await page.keyboard.press('Meta+Enter');
  await expect.poll(() => asked).toEqual([`finish ${s.id}`]);
  await card.getByRole('button', { name: 'Start anyway' }).click();
  await expect.poll(() => asked).toEqual([`finish ${s.id}`, `anyway ${s.id}`]);
});

test('turnover_took_over_line: the fresh session shows the quiet line; Show note opens the note', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  append(s.file, rec.user('Take over.'), rec.assistant('Taking over from the note.'), rec.end());
  const f = await fake(page, s.cwd);
  f.set({ state: 'took_over', turn: 150, anyway: false, note: '- Japanese and Korean: with Search index' });
  await openChat(page, s.id);
  const line = chat(page, s.id).locator('[data-turnover="took_over"]');
  await expect(line.locator('.to-quiet')).toHaveText('Turn 150: a fresh session took over · handoff checked: notes, task listShow note');
  await line.getByRole('button', { name: 'Show note' }).click();
  await expect(line.locator('.to-note')).toHaveText('- Japanese and Korean: with Search index');
  await expect(chat(page, s.id).locator('[data-turnover="failed"]')).toHaveCount(0);
});

test('turnover_held_line: a fresh start held by memory pressure says so on the old session\'s line', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  const f = await fake(page, s.cwd);
  f.set({ state: 'held', turn: 150, asked: Date.now() });
  await openChat(page, s.id);
  await expect(chat(page, s.id).locator('[data-turnover="held"] .to-quiet')).toHaveText('Turn 150: handoff checked · Waiting: memory pressure');
  await expect(chat(page, s.id).locator('.to-card')).toHaveCount(0);
});

test('turnover_start_failed_card: a fresh start that failed says why and offers Retry and Keep this session', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  const f = await fake(page, s.cwd);
  f.set({ state: 'start_failed', turn: 150, asked: Date.now(), at: Date.now(), reason: 'claude is not installed', anyway: false });
  await openChat(page, s.id);
  const card = chat(page, s.id).locator('[data-turnover="start_failed"] .to-card');
  await expect(card.locator('.to-hd')).toHaveText('Handoff checked, but the fresh session could not start: claude is not installed');
  await expect(card.locator('.to-fine')).toHaveText('This session keeps coordinating. Nothing is asked again until you pick.');
  await expect(card.getByRole('button')).toHaveText(['Keep this session', 'Retry']);
  await card.getByRole('button', { name: 'Retry' }).click();
  await card.getByRole('button', { name: 'Keep this session' }).click();
  await expect.poll(() => f.asked).toEqual([`retry ${s.id}`, `keep ${s.id}`]);
});

test('turnover_past_line: a session named past its budget says so, and Keep it asks the core', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  const f = await fake(page, s.cwd);
  f.set({ state: 'past', turn: 180, budget: 150 });
  await openChat(page, s.id);
  const line = chat(page, s.id).locator('[data-turnover="past"] .to-quiet');
  await expect(line).toHaveText('nunchiro is past its turn budget (150): it hands over at its next pauseKeep it');
  await line.getByRole('button', { name: 'Keep it' }).click();
  await expect.poll(() => f.asked).toEqual([`keep ${s.id}`]);
});

test('turnover_cmd_enter_scope: ⌘↩ finishes the note only from this chat or its empty composer', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  const { asked } = await fake(page, s.cwd);
  await openChat(page, s.id);
  await expect(chat(page, s.id).locator('.to-card')).toBeVisible();
  await page.locator('#composer').fill('my own words');
  await page.locator('#composer').press('Meta+Enter');
  await page.locator('.palette-trigger, .tree').first().focus().catch(() => {});
  await page.locator('#composer').fill('');
  await page.locator('#composer').focus();
  await page.keyboard.press('Meta+Enter');
  await expect.poll(() => asked).toEqual([`finish ${s.id}`]);
});

test('turnover_hand_over_now: the coordinator header\'s ⋯ menu has Hand over now; it asks the core for that session\'s turnover', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  const f = await fake(page, s.cwd);
  f.set(null);
  await openChat(page, s.id);
  await page.locator('.shead .hmore').click();
  const item = page.getByRole('menu').locator('[data-command="session.handover"]');
  await expect(item.locator('.mt')).toHaveText('Hand over now');
  await item.click();
  await expect.poll(() => f.asked).toEqual([`now ${s.id}`]);
});

test('turnover_f4_shots @shots: the failed card and the quiet line, light and dark', async ({ page, chatCore }) => {
  await page.setViewportSize({ width: 1180, height: 740 });
  const s = chatCore.chat('nunchiro');
  append(s.file, rec.user('Finish settings search tonight.'), rec.assistant('Keyboard map is merged into the working branch. Two tasks left: translations, and the 100 ms check.'), rec.end());
  const f = await fake(page, s.cwd);
  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    f.set(FAILED);
    await openChat(page, s.id);
    await expect(chat(page, s.id).locator('.to-card')).toBeVisible();
    await page.screenshot({ path: `../.scratch/shots/turnover-f4-${scheme}.png` });
    f.set({ state: 'took_over', turn: 150, anyway: false, note: '- Japanese and Korean: with Search index' });
    await expect(chat(page, s.id).locator('[data-turnover="took_over"]')).toBeVisible();
    await page.screenshot({ path: `../.scratch/shots/turnover-f4-line-${scheme}.png` });
  }
});
