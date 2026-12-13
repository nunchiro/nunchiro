// CMD-CHAT-01: a slash command and its local answer draw one `command` row (the answer's escape sequences already gone),
// a compaction or /clear draws a `boundary` rule, and the chat says "Compacting…" while the core's `attention.compacting`
// holds. A real core and a fake Claude whose transcript the test writes record by record (fixtures/chat/harness.ts).
import { append, chat, expect, openChat, rec, test } from './fixtures/chat/harness';

test('command_row_shows_name_args_and_clean_output', async ({ page, chatCore }) => {
  const s = chatCore.chat();
  await openChat(page, s.id);
  const view = chat(page, s.id);
  append(s.file, rec.user('hello'), rec.command('/effort', 'high'), rec.commandOut('\u001b[1mEffort\u001b[22m: \u001b[32mhigh\u001b[39m\n'), rec.assistant('done'));
  const row = view.locator('.cmdrow');
  await expect(row).toHaveCount(1);
  await expect(row.locator('.cmdn')).toHaveText('/effort');
  await expect(row.locator('.cmda')).toHaveText('high');
  await expect(row.locator('pre')).toHaveText('Effort: high');
  const text = await row.innerText();
  expect(text).not.toContain('\u001b');
  expect(text).not.toContain('[1m');
});

test('command_error_answer_is_marked', async ({ page, chatCore }) => {
  const s = chatCore.chat();
  await openChat(page, s.id);
  const view = chat(page, s.id);
  append(s.file, rec.command('/compact'), rec.commandOut('\u001b[31mError during compaction: x\u001b[0m', 'stderr'));
  const out = view.locator('.cmdrow pre');
  await expect(out).toHaveText('Error during compaction: x');
  await expect(out).toHaveClass(/err/);
});

test('boundary_row_says_compacted_with_counts', async ({ page, chatCore }) => {
  const s = chatCore.chat();
  await openChat(page, s.id);
  const view = chat(page, s.id);
  append(s.file, rec.user('before'), rec.compact({ trigger: 'auto', preTokens: 204518, postTokens: 31200 }), rec.assistant('after'));
  const rule = view.locator('.bndry');
  await expect(rule).toHaveCount(1);
  await expect(rule).toHaveText('Conversation compacted · 205k → 31k');
  await expect(rule).toHaveAttribute('role', 'separator');
});

test('boundary_row_without_counts_and_cleared', async ({ page, chatCore }) => {
  const s = chatCore.chat();
  await openChat(page, s.id);
  const view = chat(page, s.id);
  append(s.file, rec.compact(), rec.command('/clear'), rec.commandOut(''));
  const rules = view.locator('.bndry');
  await expect(rules).toHaveText(['Conversation compacted', 'Conversation cleared']);
  await expect(view.locator('.cmdrow')).toHaveCount(0); // /clear is the rule, not a command row beside it
});

test('compacting_shows_while_the_core_says_so', async ({ page, chatCore }) => {
  const s = chatCore.chat();
  await openChat(page, s.id);
  const view = chat(page, s.id);
  const live = view.locator('.wlive');
  await expect(live).not.toContainText('Compacting…');
  chatCore.hook(s.id, 'PreCompact');
  await expect(live).toContainText('Compacting…');
  chatCore.hook(s.id, 'PostCompact');
  await expect(live).not.toContainText('Compacting…');
});

test('boundary_row_writes_a_million_tokens_as_the_context_ring_does', async ({ page, chatCore }) => {
  const s = chatCore.chat();
  await openChat(page, s.id);
  const view = chat(page, s.id);
  append(s.file, rec.compact({ trigger: 'auto', preTokens: 1_200_000, postTokens: 1_000_000 }), rec.assistant('after'));
  await expect(view.locator('.bndry')).toHaveText('Conversation compacted · 1.2M → 1M');
});
