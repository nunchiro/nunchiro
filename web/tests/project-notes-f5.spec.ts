// Project notes (crates/nunchiro-core/src/project_notes.rs; approved lead-structure mockup, frame F5). The core's notes,
// the session's turnover and design-first state and its owner cards are stood in for on the socket, and the window's
// notes and answer requests are counted here; the files, sources, holds and triggers are covered in
// crates/nunchiro-core/src/team/tests/notes.rs. Shots go to .scratch/shots (project-notes-f5-<scheme>.png).
import { append, chat, expect, openChat, rec, test } from './fixtures/chat/harness';
import type { Decision } from '../src/types';
import { fake } from './project-notes-seed';

test('project_notes_row_and_tab: the tree row opens the notes tab with Decisions, Roadmap and Progress log', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  append(s.file, rec.user('Hello.'), rec.assistant('Hi.'), rec.end());
  await fake(page, s.cwd, {});
  await openChat(page, s.id);
  const row = page.locator(`[data-notes-row="${s.cwd}"]`);
  await expect(row).toHaveText(/Project notes\s*updated 9m/);
  await row.click();
  const view = page.locator(`[data-notes-view="${s.cwd}"]`);
  await expect(page.locator('[data-notes-tab]')).toHaveAttribute('aria-selected', 'true');
  await expect(view.locator('.nv-h')).toContainText('Project notes');
  await expect(view.locator('.nv-h')).toContainText('nunchiro · .nunchiro/notes/ · started 11-29 at the first handover');
  await expect(view.getByRole('button', { name: 'Open folder' })).toBeVisible();
  const decisions = view.locator('[data-notes-card="decisions"] .nv-row');
  await expect(decisions).toHaveCount(4);
  // The decision is the coordinator's summary; the user's own words are quoted beside it.
  await expect(decisions.first()).toHaveText(/11-29\s*Search matches row words only \u2014 your words: \u201csearch should match the words of each row only\u201d\s*you, in Settings search/);
  // Lines the core's record does not hold never show a source of the user's.
  await expect(decisions.nth(1)).toHaveText(/Esc clears the box first, then closes\s*changed in the file/);
  await expect(decisions.nth(2)).toHaveText(/Ship it without review\s*edited in the file/);
  await expect(decisions.nth(3)).toHaveText(/Keyboard first\s*removed from the file/);
  await expect(view.locator('[data-notes-card="roadmap"] .nv-ms').nth(1)).toHaveText(/2 · Keyboard and languages\s*5 of 7 languages/);
  await expect(view.locator('[data-notes-card="roadmap"] .nv-ms').first()).toHaveAttribute('data-state', 'done');
  await expect(view.locator('[data-notes-card="progress"] .nv-row').first()).toContainText('Handover 2 · note finished after the check asked · 2 tasks carried over');
  // ⌘W closes the notes tab.
  await page.locator('[data-notes-tab]').hover();
  await page.locator('.tabw:has([data-notes-tab]) button.x').click(); // the × shows on hover
  await expect(page.locator('[data-notes-tab]')).toHaveCount(0);
});

test('project_notes_started_line: the first handover says the notes started; Undo asks the core', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  append(s.file, rec.user('Take over.'), rec.assistant('Taking over.'), rec.end());
  const asked = await fake(page, s.cwd, { turnover: { state: 'took_over', turn: 150, anyway: false, note: 'n', notes_started: true } });
  await openChat(page, s.id);
  const line = chat(page, s.id).locator('[data-notes-started]');
  await expect(line).toHaveText('Project notes started: decisions, roadmap, progressUndo');
  await line.getByRole('button', { name: 'Undo' }).click();
  await expect.poll(() => asked).toEqual(['undo']);
  await expect(line).toHaveCount(0);
});

test('project_notes_design_first: the line, the question card in the chat, its answers, and the user\'s Approve and Just do it', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  append(s.file, rec.user('Next: search across every settings page. Design it with me first.'), rec.assistant('One question at a time. The answers go to Project notes as decisions.'), rec.end());
  const asked = await fake(page, s.cwd, { design_first: true }, (id) => [
    { id: 'q1', session_id: id, kind: 'owner', text: 'q', choices: [], observed_at: Date.now(), owner: { type: 'design', place: s.cwd, question: 'Should search also find values, like a model name or a path, or only row names?', options: ['Row names only', 'Names and values'] } } as unknown as Decision,
  ]);
  await openChat(page, s.id);
  const box = chat(page, s.id).locator('[data-design-first]');
  await expect(box.locator('.to-quiet')).toHaveText('Design first · no session starts until you approve the directionApprove directionJust do it');
  const card = box.locator('.design-ask');
  await expect(card.locator('b')).toHaveText('Should search also find values, like a model name or a path, or only row names?');
  await expect(card.getByRole('button')).toHaveText(['Row names only', 'Names and values', 'Tell me more']);
  await card.getByRole('button', { name: 'Row names only' }).click();
  await box.getByRole('button', { name: 'Approve direction' }).click();
  await box.getByRole('button', { name: 'Just do it' }).click();
  await expect.poll(() => asked).toEqual(['answer {"type":"choose","index":0}', 'approve', 'just-do-it']);
});

test('project_notes_turn_on: a place whose notes the user undid offers Turn on in its menu', async ({ page, chatCore }) => {
  const s = chatCore.chat('nunchiro');
  append(s.file, rec.user('Hello.'), rec.assistant('Hi.'), rec.end());
  const asked = await fake(page, s.cwd, {}, () => [], true);
  await openChat(page, s.id);
  await expect(page.locator(`[data-notes-row="${s.cwd}"]`)).toHaveCount(0);
  await page.locator(`.row.head[data-project-path="${s.cwd}"] .n`).click({ button: 'right' });
  await page.locator('.cmenu').getByText('Project notes are off for this place · Turn on').click();
  await expect.poll(() => asked).toEqual(['on']);
});

test('project_notes_f5_shots @shots: the notes tab and design first, light and dark', async ({ page, chatCore }) => {
  await page.setViewportSize({ width: 1180, height: 740 });
  const s = chatCore.chat('nunchiro');
  append(s.file, rec.user('Next: search across every settings page. Design it with me first.'), rec.assistant('One question at a time. The answers go to Project notes as decisions.'), rec.end());
  await fake(page, s.cwd, { design_first: true }, (id) => [
    { id: 'q1', session_id: id, kind: 'owner', text: 'q', choices: [], observed_at: Date.now(), owner: { type: 'design', place: s.cwd, question: 'Should search also find values, like a model name or a path, or only row names?', options: ['Row names only', 'Names and values'] } } as unknown as Decision,
  ]);
  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    await openChat(page, s.id);
    await expect(chat(page, s.id).locator('.design-ask')).toBeVisible();
    await page.screenshot({ path: `../.scratch/shots/project-notes-f5-design-${scheme}.png` });
    await page.locator(`[data-notes-row="${s.cwd}"]`).click();
    await expect(page.locator('[data-notes-card="progress"]')).toBeVisible();
    await page.screenshot({ path: `../.scratch/shots/project-notes-f5-tab-${scheme}.png` });
  }
});
