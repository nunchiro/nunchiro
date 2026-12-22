// Ticket 1048: the Context widget, added from the widget list, shows the session's fill from a mocked SessionContext,
// shows an ACP session's fill when its agent reports it and says why when it does not, and turns yellow then red near the limit.
// Ticket 1059: Show breakdown sends a refresh, the rows and "As of" show; disabled with a reason while working; the
// /context table record draws no chat row.
import { append, chat, expect, openChat, rec, test } from './fixtures/chat/harness';
import { addWidget, fake } from './context-widget-seed';

test('context_widget_shows_fill_of_the_session', async ({ page, chatCore }) => {
  const s = chatCore.chat('context');
  await fake(page, { used: 359_900, window: 1_000_000, model: 'claude-fable-5-2' });
  await openChat(page, s.id);
  const w = await addWidget(page);
  await expect(w.locator('.ctxw-head b')).toHaveText('36% used');
  await expect(w.locator('.ctxw-n')).toHaveText('359.9K / 1M');
  await expect(w.locator('.ctxw-model')).toHaveText('claude-fable-5-2');
  await expect(w.locator('.ctxw-src')).toHaveText('From the last response');
  await expect(w.locator('.ctxw-bar')).toHaveAttribute('aria-valuenow', '36');
  await expect(w.locator('.ctxw-bar')).not.toHaveClass(/warn|bad/);
});

const ACP = { kind: 'acp', acp_agent: 'talker' } as const;
const NOT_REPORTED = 'Not available: this agent does not report its context.';

test('acp_session_that_reports_its_use_shows_the_ring_and_the_widget', async ({ page, chatCore }) => {
  const s = chatCore.chat('acp');
  const f = await fake(page, { used: 45_000, window: 200_000 });
  f.state(s.id, ACP);
  await openChat(page, s.id);
  await expect(page.locator('.composer .context-ring')).toHaveAttribute('aria-label', 'Context 45k / 200k');
  const w = await addWidget(page);
  await expect(w.locator('.ctxw-head b')).toHaveText('23% used');
  await expect(w.locator('.ctxw-n')).toHaveText('45K / 200K');
  await expect(w.locator('.ctxw-bar')).toHaveAttribute('aria-valuenow', '23');
  await expect(w.locator('.ctxw-bar')).not.toHaveClass(/warn|bad/);
  await expect(w.locator('.ctxw-model')).toHaveCount(0); // the agent named no model
  await expect(w.locator('.ctxw-why')).toHaveCount(0);
  // The breakdown is Claude's /context: absent here, not a dead button.
  await expect(w.getByRole('button')).toHaveCount(0);
  await expect(w.locator('.ctxw-note')).toHaveCount(0);
});

for (const [name, counts] of [['no_use', { type: 'unknown' }], ['no_window_size', { used: 45_000, window: 0 }]] as const)
  test(`acp_session_that_reports_${name}_says_why_and_shows_no_number`, async ({ page, chatCore }) => {
    const s = chatCore.chat('acp');
    const f = await fake(page, counts);
    f.state(s.id, ACP);
    await openChat(page, s.id);
    const w = await addWidget(page);
    await expect.poll(() => f.reads.includes(s.id)).toBe(true);
    await expect(w.locator('.ctxw-why')).toHaveText(NOT_REPORTED);
    await expect(w.locator('.ctxw-bar')).toHaveCount(0);
    await expect(page.locator('.sbar[data-widget="inspector"] [data-sec="context"]')).not.toContainText('%');
    await expect(page.locator('.composer .context-ring')).toHaveCount(0);
  });

test('acp_session_on_another_mac_with_an_older_version_is_not_read', async ({ page, chatCore }) => {
  const s = chatCore.chat('acp');
  const f = await fake(page, { used: 45_000, window: 200_000 });
  f.older(s.id);
  f.state(s.id, { ...ACP, machine: 'macbook' });
  await page.goto('/');
  await page.locator(`.tab[data-tab="${s.id}"]`).click();
  await expect(page.locator('.remote-pty-fallback')).toBeVisible();
  const w = await addWidget(page);
  await expect(w.locator('.ctxw-why')).toHaveText('Not available: the context of a session on another machine is not read.');
  await expect(w.locator('.ctxw-bar')).toHaveCount(0);
});

for (const [used, tone] of [[159_000, ''], [160_000, 'warn'], [180_000, 'bad']] as const)
  test(`acp_session_uses_the_same_warning_limits_${used}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('acp');
    const f = await fake(page, { used, window: 200_000 });
    f.state(s.id, ACP);
    await openChat(page, s.id);
    const w = await addWidget(page);
    await expect(w.locator('.ctxw-bar')).toHaveClass(tone ? `ctxw-bar ${tone}` : 'ctxw-bar');
  });

for (const [used, tone] of [[850_000, 'warn'], [950_000, 'bad']] as const)
  test(`context_widget_${tone}_near_the_limit`, async ({ page, chatCore }) => {
    const s = chatCore.chat(tone);
    await fake(page, { used, window: 1_000_000 });
    await openChat(page, s.id);
    const w = await addWidget(page);
    await expect(w.locator('.ctxw-bar')).toHaveClass(new RegExp(`\\b${tone}\\b`));
  });

test('context_widget_breakdown_on_request', async ({ page, chatCore }) => {
  const s = chatCore.chat('breakdown');
  const at = Date.UTC(2026, 10, 23, 2, 22);
  const rows = [
    { label: 'System prompt', tokens: 4500, pct: 0.4 },
    { label: 'Messages', tokens: 232_500, pct: 23.2 },
    { label: 'Free space', tokens: 711_300, pct: 71.1 },
  ];
  const f = await fake(page, { used: 255_700, window: 1_000_000 }, { at, rows });
  await openChat(page, s.id);
  f.state(s.id, (x) => ({ state: 'running', pending: [], attention: { ...x.attention, working: false, waiting: false, stale: false } }));
  const w = await addWidget(page);
  const button = w.getByRole('button', { name: 'Show breakdown' });
  await expect(button).toBeEnabled();
  await expect(w.locator('.ctxw-note')).toHaveText('Sends /context to the agent. It adds a short note (about 1 to 2 thousand tokens) to the conversation.');
  await expect(w.locator('.ctxw-rows')).toHaveCount(0);
  await button.click();
  await expect(w.locator('.ctxw-rows li')).toHaveCount(3);
  await expect(w.locator('.ctxw-rows li').first()).toContainText('System prompt');
  await expect(w.locator('.ctxw-rows li').first()).toContainText('4.5K · 0.4%');
  await expect(w.locator('.ctxw-rows li').nth(2).locator('.ctxw-rowbar i')).toHaveAttribute('style', /width: 71\.1%/);
  await expect(w.getByText(/^As of /)).toBeVisible();
  await expect(w.getByRole('button', { name: 'Refresh' })).toBeVisible();
  expect(f.refreshes).toEqual([s.id]);
});

test('context_widget_breakdown_disabled_while_working', async ({ page, chatCore }) => {
  const s = chatCore.chat('busy');
  const f = await fake(page, { used: 1000, window: 1_000_000 });
  await openChat(page, s.id);
  f.state(s.id, (x) => ({ state: 'running', pending: [], attention: { ...x.attention, working: true, waiting: false, stale: false } }));
  const w = await addWidget(page);
  const button = w.getByRole('button', { name: 'Show breakdown' });
  await expect(button).toBeDisabled();
  await expect(button).toHaveAttribute('title', 'Available when the agent is idle.');
  expect(f.refreshes).toEqual([]);
});

test('context_table_record_draws_no_chat_row', async ({ page, chatCore }) => {
  const s = chatCore.chat('nochatrow');
  const table = '## Context Usage\n\n### Estimated usage by category\n\n| Category | Tokens | Percentage |\n|---|---|---|\n| Messages | 1k | 0.1% |\n';
  append(s.file, rec.user('hello before context'), { type: 'user', isMeta: true, uuid: '00000000-0000-4000-8000-0000000010a9', message: { role: 'user', content: table } }, rec.assistant('after context'));
  await openChat(page, s.id);
  await expect(chat(page, s.id)).toContainText('after context');
  await expect(chat(page, s.id)).not.toContainText('Estimated usage by category');
  await expect(chat(page, s.id)).not.toContainText('Context Usage');
});

test('context_widget_and_inspector_percent_matches_used_over_window', async ({ page, chatCore }) => {
  const s = chatCore.chat('consistent-pct');
  await fake(page, { used: 45_600, window: 1_000_000, used_percentage: 11, model: 'claude-fable-5-2' });
  await openChat(page, s.id);
  const w = await addWidget(page);
  const head = page.locator('.sbar[data-widget="inspector"] [data-sec="context"] .insp-acc');
  await expect(head).toContainText('5% · 45.6K / 1M');
  await expect(w.locator('.ctxw-head b')).toHaveText('5% used');
  await expect(w.locator('.ctxw-n')).toHaveText('45.6K / 1M');
  await expect(w.locator('.ctxw-bar')).toHaveAttribute('aria-valuenow', '5');
});

test('context_widget_keeps_warning_tone_from_used_percentage', async ({ page, chatCore }) => {
  const s = chatCore.chat('warn-tone-pct');
  await fake(page, { used: 400_000, window: 1_000_000, used_percentage: 90, model: 'claude-fable-5-2' });
  await openChat(page, s.id);
  const w = await addWidget(page);
  await expect(w.locator('.ctxw-head b')).toHaveText('40% used');
  await expect(w.locator('.ctxw-n')).toHaveText('400K / 1M');
  await expect(w.locator('.ctxw-bar')).toHaveAttribute('aria-valuenow', '40');
  await expect(w.locator('.ctxw-bar i')).toHaveAttribute('style', /width:\s*40%/);
  await expect(w.locator('.ctxw-bar')).toHaveClass(/\bbad\b/);
});
