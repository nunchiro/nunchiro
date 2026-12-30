// v4 Usage page (docs/design/usage-1106/usage.html v4, coordinator note 2026-11-06 15:36; needs 225 lane): from the
// visible Settings button, then Accounts & Usage (2 clicks). Records are written into the test's own CLAUDE_CONFIG_DIR
// and CODEX_HOME with times relative to now; the core reads them as it reads the user's.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, openWindow, test } from './fixtures';
import { goPage } from './settings-nav';

const H = 3_600_000;
const iso = (msAgo: number) => new Date(Date.now() - msAgo).toISOString().replace(/\.\d+Z$/, '.000Z');

function seed(core: Core, inProject: string, weeklyResetsIn = 3 * 3600 + 86_400) {
  const claude = path.join(core.home, 'claude-home/projects/p');
  fs.mkdirSync(claude, { recursive: true });
  const line = (msAgo: number, id: string, cwd: string, sid: string, model: string, u: number[]) =>
    JSON.stringify({ type: 'assistant', timestamp: iso(msAgo), cwd, sessionId: sid, message: { id, model, usage: { input_tokens: u[0], output_tokens: u[1], cache_creation_input_tokens: u[2], cache_read_input_tokens: u[3] } } });
  fs.writeFileSync(
    path.join(claude, 's1.jsonl'),
    [
      line(1 * H, 'm1', inProject, 'sess-1', 'claude-opus-5-5', [1000, 1000, 0, 8000]), // 10k, today
      line(3 * 24 * H, 'm2', '/elsewhere/tool', 'sess-2', 'claude-opus-5-5', [500, 500, 0, 0]), // 1k, 3 days ago
    ].join('\n') + '\n',
  );
  const day = new Date();
  const codex = path.join(core.home, 'codex-home/sessions', String(day.getUTCFullYear()), String(day.getUTCMonth() + 1).padStart(2, '0'), String(day.getUTCDate()).padStart(2, '0'));
  fs.mkdirSync(codex, { recursive: true });
  const resets = Math.floor(Date.now() / 1000) + 3 * 3600;
  fs.writeFileSync(
    path.join(codex, 'r.jsonl'),
      // The same hour as the Claude record: an hour apart, the two fall on different days for one hour after midnight.
    [
      { timestamp: iso(1 * H), type: 'session_meta', payload: { id: 'cx-1', cwd: inProject } },
      { timestamp: iso(1 * H), type: 'turn_context', payload: { model: 'gpt-5' } },
      { timestamp: iso(1 * H), type: 'event_msg', payload: { type: 'token_count', info: { total_token_usage: { total_tokens: 2000 }, last_token_usage: { input_tokens: 1500, cached_input_tokens: 500, output_tokens: 500 } }, rate_limits: { primary: { used_percent: 26, window_minutes: 300, resets_at: resets }, secondary: { used_percent: 82, window_minutes: 10080, resets_at: Math.floor(Date.now() / 1000) + weeklyResetsIn } } } },
    ]
      .map((v) => JSON.stringify(v))
      .join('\n') + '\n',
  );
  for (const name of ['claude', 'codex']) fs.writeFileSync(path.join(core.home, 'bin', name), '#!/bin/sh\nexit 1\n', { mode: 0o700 });
}

async function open(app: Page) {
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Left bar' }).getByRole('button', { name: 'Settings' }).click(); // click 1
  await goPage(app, 'Usage'); // click 2
  const page = app.locator('#s-usage');
  await page.locator('[data-mode="cost"]').click(); // the page opens on Limits
  return page;
}

test('usage_v4_rows_follow_the_mockup', async ({ app, core }) => {
  const demo = core.project('demo');
  seed(core, demo);
  core.shell(demo, 'alpha');
  const page = await open(app);
  // Toolbar: 30d range default, Updated timestamp, and Refresh.
  await expect(page.locator('[data-days="30"]')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('button', { name: 'Refresh usage' })).toBeVisible();
  await expect(page.getByText(/^Updated /)).toBeVisible();

  // Tokens tab: headline 13k, provider spotlight cards (Claude 11k, Codex 2k), active days 2/30, token mix image.
  await page.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await expect(page.locator('.u5-headline-val')).toContainText('13k');
  await expect(page.locator('[data-spot="claude"]')).toContainText('11k');
  await expect(page.locator('[data-spot="codex"]')).toContainText('2k');
  await expect(page.locator('.u5-headline-sub')).toContainText('2/30 active days');
  await expect(page.getByRole('img', { name: /^New input \d+%, output \d+%, cache write \d+%, cache read \d+%$/ })).toBeVisible();
  await expect(page.locator('svg.u5-chart-svg')).toBeVisible();

  // Breakdown: Model and Project tabs.
  await page.locator('[data-dim="model"]').click();
  await expect(page.locator('table.u5-bt')).toContainText('claude-opus-5-5');
  await expect(page.locator('table.u5-bt')).toContainText('gpt-5');
  await page.locator('[data-dim="project"]').click();
  await expect(page.locator('table.u5-bt').getByRole('row', { name: /^demo/ })).toContainText('12k');
  await expect(page.locator('table.u5-bt').getByRole('row', { name: /^Other \(outside Nunchiro\)/ })).toContainText('1k');
  // Local-only footer note.
  await expect(page.locator('.u5-foot-note')).toContainText('local transcripts');

  // Limits tab: Codex 5h (26%) and weekly (82%) meters.
  await page.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();
  const codex = page.locator('[data-limit="codex:own"]');
  await expect(codex).toContainText('5-hour window');
  await expect(codex).toContainText('26%');
  await expect(codex).toContainText('82%');
});

test('usage_v4_range_changes_the_numbers', async ({ app, core }) => {
  const demo = core.project('demo');
  seed(core, demo);
  core.shell(demo, 'alpha');
  const page = await open(app);
  await page.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await expect(page.locator('.u5-headline-val')).toContainText('13k');
  await page.locator('[data-days="1"]').click();
  await expect(page.locator('.u5-headline-val')).toContainText('12k'); // the 3-day-old record drops out
  // The chosen range is kept after a relaunch.
  await app.reload();
  const again = app.locator('#s-usage');
  await again.locator('[data-mode="tokens"]').click(); // the page opens on Limits
  await expect(again.locator('[data-days="1"]')).toHaveAttribute('aria-pressed', 'true');
});

// The range's sums are asked for with the usage rows; the account names fill in when they come.
test('usage_v4_first_read_does_not_wait_for_the_account_list', async ({ app, core }) => {
  const demo = core.project('demo');
  seed(core, demo);
  core.shell(demo, 'alpha');
  // The account list never answers.
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const held = new Set<unknown>();
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (frame?.request?.op === 'account_list') held.add(frame.id);
      server.send(m);
    });
    server.onMessage((m) => {
      const frame = typeof m === 'string' ? JSON.parse(m) : null;
      if (!held.has(frame?.id)) ws.send(m);
    });
  });
  const page = await open(app);
  await page.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await expect(page.locator('.u5-headline-val')).toContainText('13k');
});

test('usage_v4_no_records_says_so', async ({ app, core }) => {
  const demo = core.project('demo');
  seed(core, demo);
  core.shell(demo, 'alpha');
  const page = await open(app);
  await page.getByRole('combobox', { name: 'Scope' }).selectOption('nunchiro');
  await expect(page.locator('.u5-headline-sub')).toContainText('No records in this range');
  await expect(page.locator('.u5-headline-val')).toHaveText('—');
});

test('usage_v4_best_day_stays_inside_the_range', async ({ app, core }) => {
  const demo = core.project('demo');
  seed(core, demo);
  core.shell(demo, 'alpha');
  fs.appendFileSync(
    path.join(core.home, 'claude-home/projects/p/s1.jsonl'),
    JSON.stringify({ type: 'assistant', timestamp: iso(3 * 24 * H), cwd: demo, sessionId: 'sess-2', message: { id: 'm9', model: 'claude-opus-5-5', usage: { input_tokens: 50_000, output_tokens: 0 } } }) + '\n',
  );
  const page = await open(app);
  await page.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await expect(page.locator('.u5-peak-lbl')).toContainText('51k'); // the 3-day-old day: 50k + seeded 1k
  await page.locator('[data-days="1"]').click();
  await expect(page.locator('.u5-chart-box')).not.toContainText('51k');
});

test('usage_v4_refresh_counts_a_session_started_later', async ({ app, core }) => {
  const demo = core.project('demo');
  const agent = path.join(core.home, 'bin/claude');
  const fake = fs.readFileSync(agent, 'utf8'); // seed() swaps it for a stub the sign-in probes finish on; a session needs the fake
  seed(core, demo);
  core.shell(demo, 'alpha');
  const page = await open(app);
  await page.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await page.getByRole('combobox', { name: 'Scope' }).selectOption('nunchiro');
  await expect(page.locator('.u5-headline-sub')).toContainText('No records in this range');
  fs.writeFileSync(agent, fake);
  const later = (core.cli('session', 'start', '--kind', 'claude', '--project', demo, '--label', 'later') as { session: { agent_session_id: string } }).session.agent_session_id;
  fs.appendFileSync(
    path.join(core.home, 'claude-home/projects/p/s1.jsonl'),
    JSON.stringify({ type: 'assistant', timestamp: iso(H), cwd: demo, sessionId: later, message: { id: 'm8', model: 'claude-opus-5-5', usage: { input_tokens: 500, output_tokens: 0 } } }) + '\n',
  );
  await page.getByRole('button', { name: 'Refresh usage' }).click();
  await expect(page.locator('[data-spot="claude"]')).toContainText('500');
  await expect(page.locator('[data-spot="codex"]')).toContainText('No records');
});

test('usage_v4_floor_estimate_waits_for_5_percent_of_the_window', async ({ app, core }) => {
  const demo = core.project('demo');
  seed(core, demo, 7 * 86_400 - 3600); // one hour into the week, 82% used
  core.shell(demo, 'alpha');
  const page = await open(app);
  await page.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();
  const limit = page.locator('[data-limit="codex:own"]');
  await expect(limit).toContainText('Ahead of pace');
  await expect(limit).not.toContainText('run out');
});

test('usage_v4_account_filter_resets_when_the_account_goes', async ({ app, core }) => {
  const demo = core.project('demo');
  seed(core, demo);
  core.shell(demo, 'alpha');
  const id = 'aaaaaaaa-0000-4000-8000-000000000002';
  fs.mkdirSync(path.join(core.home, 'accounts/claude', id, 'projects'), { recursive: true });
  const list = path.join(core.home, 'accounts.toml');
  fs.writeFileSync(list, `version = 1\n\n[[accounts]]\nagent = "claude"\nid = "${id}"\nlabel = "Work"\n`);
  const page = await open(app);
  await page.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  const pick = page.getByRole('combobox', { name: 'Account' });
  await pick.selectOption({ label: 'Claude · Work' });
  await expect(page.locator('.u5-headline-sub')).toContainText('No records in this range');
  fs.writeFileSync(list, 'version = 1\n');
  await app.evaluate(() => window.dispatchEvent(new Event('focus'))); // the page re-reads the accounts on focus
  await expect(page.locator('.u5-headline-val')).toContainText('13k');
});

test('usage_v4_scope_counts_nunchiro_sessions_only', async ({ app, core }) => {
  const demo = core.project('demo');
  const ours = (core.cli('session', 'start', '--kind', 'claude', '--project', demo, '--label', 'ours') as { session: { agent_session_id: string } }).session.agent_session_id;
  // A week almost unspent in time but 82% used: the line reaches the floor before the reset.
  seed(core, demo, 6 * 86_400);
  fs.appendFileSync(
    path.join(core.home, 'claude-home/projects/p/s1.jsonl'),
    JSON.stringify({ type: 'assistant', timestamp: iso(H), cwd: `${demo}/.claude/worktrees/one/web`, sessionId: ours, message: { id: 'm3', model: 'claude-opus-5-5', usage: { input_tokens: 500, output_tokens: 0 } } }) + '\n',
  );
  const page = await open(app);
  await page.locator('[data-usage-modes] [role="tab"][data-mode="tokens"]').click();
  await page.locator('[data-dim="project"]').click();
  await expect(page.locator('table.u5-bt').getByRole('row', { name: /^demo/ })).toContainText('1 worktree');
  await expect(page.locator('.u5-headline-val')).toContainText('14k');

  const scopeSel = page.getByRole('combobox', { name: 'Scope' });
  await expect(scopeSel).toHaveValue('mac');
  await scopeSel.selectOption('nunchiro');
  // Only the started session's record counts; the transcripts from outside Nunchiro drop out.
  await expect(page.locator('[data-spot="claude"]')).toContainText('500');
  await expect(page.locator('[data-spot="codex"]')).toContainText('No records');
  await scopeSel.selectOption('mac');
  await expect(page.locator('.u5-headline-val')).toContainText('14k');

  // Limits tab: the estimate is shown when >= 5% elapsed and ahead of pace.
  await page.locator('[data-usage-modes] [role="tab"][data-mode="limits"]').click();
  await expect(page.locator('[data-limit="codex:own"]')).toContainText('May run out');
});
