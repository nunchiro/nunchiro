// The look of the Session Inspector: the state line and its reasons, the machine line, rows of a session on another Mac,
// Lineage with logos and names, Context on one scale, and refusals shown in place.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { expect, openChat, test } from './fixtures/chat/harness';
import { hit, panel, search } from './fixtures/search/harness';
import type { Session } from '../src/types';
import { byPalette, inspector, MIN, seed, type Req } from './inspector-seed';

const far = ['mac-b', 'mac-c', 'mac-d'];
const fleet = (access: string) => ({ type: 'machines', machines: far.map((machine) => ({ machine, status: 'x', channel: { state: 'up' }, access })) });
const rests = { working: false, waiting: false, failed: false, stale: false, last_activity: 0, working_since: 0 };
const question = (id: string) => ({ id, session_id: 'x', scope: 'turn', kind: 'question' as const, text: 'Which one?', choices: [], observed_at: Date.now() - 12 * MIN, actionable: false });
const waits = (why: string): Partial<Session> => ({ send_queue: [{ id: 'm1', sender: 'core', at: Date.now() - 4 * MIN, content: 'hello', status: 'queued' }], send_waits: { m1: why } });
const inner = (r: Req) => (r.op === 'machine_settings' ? (r.inner as Req) : undefined);

const STATES: [name: string, patch: Partial<Session>, title: RegExp, why: string | null][] = [
  ['a_question_before_a_failure', { pending: [question('q')], attention: { ...rests, failed: true } }, /^Needs you 12m$/, '1 question waits'],
  ['a_limit_before_a_failure', { limit: { resets: '5pm', until: Date.now() / 1000 + 3600 }, attention: { ...rests, failed: true } }, /^Usage limit reached · resets .+/, null],
  ['a_failure_with_its_cause', { problem: { case: 'unexpected', cause: 'It ended (exit code 3)' } }, /^failed/, 'Session ended unexpectedly (exit code 3).'],
  ['a_stuck_agent', { attention: { ...rests, stuck: true } }, /^stuck/, null],
  ['a_terminal_that_is_not_read', { attention: { ...rests, input_blocked: true } }, /^not reading input/, null],
  ['a_message_that_something_holds', { ...waits('typing'), attention: { ...rests, working: true } }, /^1 message waits 4m$/, 'Goes in when you pause typing.'],
  ['work_when_a_message_waits_only_for_the_turn', { ...waits('turn'), attention: { ...rests, working: true, working_since: Date.now() - 134 * MIN } }, /^working 2:14$/, null],
  ['work_with_its_agents', { children: { running: 3, needs_you: 1, failed: 0 }, attention: { ...rests, working: true } }, /^working/, '3 agents running, 1 needs you'],
  ['rest', { attention: { ...rests, last_activity: Date.now() - 36 * MIN } }, /^idle 36m$/, null],
  ['an_end', { agent_ended: true, attention: rests, ended_at: Date.now() - 5 * MIN }, /^done 5m$/, null],
];
for (const [name, patch, title, why] of STATES)
  test(`state_line_says_${name}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('state');
    await seed(page, { patch: { pending: [], attention: rests as Session['attention'], ...patch } });
    const line = (await byPalette(page, s.id)).locator('.insp-state');
    await expect(line.locator('.insp-state-t')).toHaveText(title);
    if (why) await expect(line.locator('small')).toHaveText(why);
    else await expect(line.locator('small')).toHaveCount(0);
    await expect(line.getByRole('button', { name: 'Open in Decisions' })).toHaveCount(patch.pending ? 1 : 0);
  });

test('machine_line_says_the_mode_of_the_session_and_the_link_in_its_tooltip', async ({ page, chatCore }) => {
  const s = chatCore.chat('mode');
  await seed(page, { patch: { machine: 'mac-c', canonical_mode: 'auto' }, reply: (r) => (r.op === 'machine_status' && !r.label ? fleet('full-access') : undefined) });
  const line = (await byPalette(page, s.id)).locator('.insp-loc-line');
  await expect(line).toHaveText('mac-c · Auto');
  await expect(line).toHaveAttribute('data-tip', 'Link access: Full access');
});

test('machine_line_shows_a_link_that_allows_less_than_the_mode', async ({ page, chatCore }) => {
  const s = chatCore.chat('less');
  await seed(page, { patch: { machine: 'mac-c', canonical_mode: 'full-access' }, reply: (r) => (r.op === 'machine_status' && !r.label ? fleet('read-only') : undefined) });
  await expect((await byPalette(page, s.id)).locator('.insp-loc-line')).toHaveText('mac-c · Full access · Link access: Read only');
});

for (const [rule, text] of [
  ['project_pinned', 'Runs here because the project is on mac-c.'],
  ['balanced', 'Runs here because mac-c had the most room.'],
  ['named', 'Runs here because mac-c was named at the start.'],
  ['continues', 'Runs here because the conversation started on mac-c.'],
])
  test(`placement_${rule}_is_one_sentence`, async ({ page, chatCore }) => {
    const s = chatCore.chat('placed');
    await seed(page, { machines: far, patch: { machine: 'mac-c', placed_by: { rule, reason: '1 of 4' } } });
    const placed = (await byPalette(page, s.id)).locator('.insp-placed');
    await expect(placed).toHaveText(text);
    await expect(placed).toHaveAttribute('data-tip', '1 of 4');
  });

test('show_folder_opens_the_files_of_the_session', async ({ page, chatCore }) => {
  const s = chatCore.chat('folder');
  await seed(page);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  const w = await inspector(page, s.id);
  await w.getByRole('button', { name: 'Show folder' }).click();
  await expect(page.locator('.sbar[data-widget="files"]')).toBeVisible();
  await expect(page.locator('.fview')).toHaveCount(0);
  expect(errors).toEqual([]);
});

test('a_search_result_does_not_open_the_files_sidebar', async ({ page, chatCore }) => {
  const s = chatCore.chat('found');
  fs.writeFileSync(path.join(s.cwd, 'notes.txt'), 'one needle\n');
  await openChat(page, s.id);
  await page.getByRole('button', { name: 'Search', exact: true }).click();
  await search(page, 'needle');
  await hit(page, 'notes.txt', 1).click();
  await expect(page.locator('.fview[data-file="notes.txt"]')).toBeVisible();
  await expect(panel(page)).toBeVisible();
  await expect(page.locator('.sbar[data-widget="files"]')).toHaveCount(0);
});

test('show_folder_of_a_pinned_session_on_another_mac_opens_that_folder', async ({ page, chatCore }) => {
  const away = chatCore.chat('away');
  const near = chatCore.chat('near');
  fs.writeFileSync(path.join(near.cwd, 'only-near.txt'), '');
  await page.goto('/');
  await expect(page.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  chatCore.cli('layout', 'split', 'right', 'inspector', '--pin', away.id, '--zone', 'terminal'); // before the seed: its socket does not answer the command
  const entry = { name: 'only-away.txt', kind: 'file', size: 1, ignored: false, git: null };
  const listed = (r: Req) => (r.op === 'remote' && (r.request as Req).op === 'files_list' ? { type: 'files', entries: [entry] } : undefined);
  const f = await seed(page, { machines: far, of: away.id, patch: { machine: 'mac-c' }, reply: listed });
  await page.goto('/');
  await expect(page.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await page.evaluate((id) => window.dispatchEvent(new CustomEvent('nunchiro:session.open', { detail: { id } })), near.id);
  await expect(page.locator(`.chat[data-session="${near.id}"]`)).toBeVisible();
  const w = page.locator('.insp').filter({ has: page.locator('[data-insp-target]', { hasText: 'away' }) });
  await w.getByRole('button', { name: 'Show folder' }).click();
  const files = page.locator('.sbar[data-widget="files"]');
  await expect(files.locator('.frow[data-path="only-away.txt"]')).toBeVisible();
  await expect(files.locator('.frow[data-path="only-near.txt"]')).toHaveCount(0);
  const asked = f.sent.filter((r) => r.op === 'remote' && (r.request as Req).op === 'files_list').at(-1)!;
  expect([asked.machine, (asked.request as Req).root]).toEqual(['mac-c', away.id]);
});

test('no_branch_shows_the_commit', async ({ page, chatCore }) => {
  const s = chatCore.chat('detached');
  await seed(page, { reply: (r) => (r.op === 'diff_list' && r.git ? { type: 'diff', base: null, base_missing: false, files: [], truncated: false, git: { branch: null, head: '7445d3f1b0aa', dirty: false, upstream: false, ahead: 0, behind: 0 } } : undefined) });
  const w = await inspector(page, s.id);
  await expect(w.getByRole('button', { name: 'Select ref' })).toHaveText('No branch, at 7445d3f1b');
  const ref = w.getByRole('button', { name: 'Select ref' });
  await expect(ref.locator('.insp-dim').first()).toHaveText('No branch, at');
  await expect(ref.locator('.insp-mono')).toHaveText('7445d3f1b');
});

test('rows_of_a_session_on_another_mac_stay_and_say_why_once', async ({ page, chatCore }) => {
  const s = chatCore.chat('far');
  await seed(page, { machines: far, patch: { machine: 'mac-c' } });
  const w = await byPalette(page, s.id);
  for (const name of ['Open in editor', 'Select ref', 'Commit']) await expect(w.getByRole('button', { name, exact: true })).toBeDisabled();
  await expect(w.getByText('Runs on mac-c. Open it in the window of mac-c.')).toHaveCount(1);
  await w.locator('[data-sec="schedules"] .insp-acc').click();
  await expect(w.locator('[data-sec="schedules"]')).toContainText('Schedules of mac-c are shown in its own window.');
});

const skill = (id: string, source = 'custom') => ({ id, name: id, kind: 'skill', source });
const lists = (r: Req) => {
  const i = inner(r);
  if (i?.op === 'extensions_list') return { type: 'extensions', dir: '/x/extensions', items: [skill('nunchiro', 'default'), skill(`only-${r.machine}`), skill('off')], mcp: [], own: [] };
  if (i?.op === 'quit_settings') return { type: 'quit_settings', settings: { features: { 'extensions.enabled': [`only-${r.machine}`] } } };
  return undefined;
};
test('tools_come_from_the_one_of_three_macs_that_runs_the_session', async ({ page, chatCore }) => {
  const s = chatCore.chat('tools');
  const f = await seed(page, { machines: far, patch: { machine: 'mac-c' }, reply: lists });
  const sec = (await byPalette(page, s.id)).locator('[data-sec="tools"]');
  await expect(sec.locator('.insp-head')).toHaveText('Tools and grants1 on');
  await sec.locator('.insp-head .insp-acc').click();
  await sec.locator('[data-tool="skills"] .insp-acc').click();
  await expect(sec.locator('li')).toHaveText([/^only-mac-c/]);
  const asked = f.sent.filter((r) => ['extensions_list', 'quit_settings'].includes(String(inner(r)?.op)));
  expect([...new Set(asked.map((r) => r.machine))]).toEqual(['mac-c']);
  expect(asked.some((r) => inner(r)!.patch), 'a read writes nothing there').toBe(false);
  expect(f.count('extensions_list')).toBe(0);
});

for (const [name, enabled] of [['an_object', { off: true }], ['a_text', 'off'], ['a_list_with_a_number', ['off', 7]]] as const)
  test(`tools_of_another_mac_that_stores_${name}_are_the_default_ones`, async ({ page, chatCore }) => {
    const s = chatCore.chat('tools');
    const reply = (r: Req) => (inner(r)?.op === 'quit_settings' ? { type: 'quit_settings', settings: { features: { 'extensions.enabled': enabled } } } : lists(r));
    await seed(page, { machines: far, patch: { machine: 'mac-c' }, reply });
    const sec = (await byPalette(page, s.id)).locator('[data-sec="tools"]');
    await sec.locator('.insp-head .insp-acc').click();
    await sec.locator('[data-tool="skills"] .insp-acc').click();
    await expect(sec.locator('li')).toHaveText([/^nunchiro/]);
  });

test('tools_have_the_signs_of_their_kind', async ({ page, chatCore }) => {
  const s = chatCore.chat('signs');
  await seed(page, { patch: { machine: 'mac-c' }, machines: far, reply: (r) => (inner(r)?.op === 'extensions_list' ? { type: 'extensions', dir: '/x/extensions', items: [skill('nunchiro', 'default'), { ...skill('only-mac-c'), kind: 'plugin' }], mcp: [], own: [] } : lists(r)) });
  const sec = (await byPalette(page, s.id)).locator('[data-sec="tools"]');
  await sec.locator('.insp-head .insp-acc').click();
  const looks = [];
  for (const id of ['skills', 'plugins', 'mcp']) {
    const sign = sec.locator(`[data-tool="${id}"] .insp-acc .insp-ico svg`);
    await expect(sign).toBeVisible();
    looks.push(await sign.evaluate((x) => [x.innerHTML, getComputedStyle(x).color]));
  }
  expect(new Set(looks.map((l) => l[0])).size).toBe(3);
  expect(new Set(looks.map((l) => l[1])).size).toBe(3);
});

test('the_other_tooltips_are_reached_by_keyboard_and_screen_reader', async ({ page, chatCore }) => {
  const s = chatCore.chat('reach');
  await seed(page, {
    patch: { machine: 'mac-c', canonical_mode: 'auto', placed_by: { rule: 'project_pinned', reason: '1 of 4' } },
    reply: (r) => (r.op === 'machine_status' && !r.label ? fleet('full-access') : inner(r) ? { Err: 'the link is down' } : undefined),
  });
  const w = await byPalette(page, s.id);
  await w.locator('[data-sec="tools"] .insp-head .insp-acc').click();
  for (const [at, says] of [
    [w.locator('.insp-loc-line'), 'Link access: Full access'],
    [w.locator('.insp-placed'), '1 of 4'],
    [w.getByText('Could not read the list of mac-c.'), /the link is down/],
  ] as const) {
    await expect(at).toHaveAccessibleDescription(says);
    await at.focus();
    await page.keyboard.press('Shift+Tab');
    await page.keyboard.press('Tab');
    await expect(at).toBeFocused();
    await expect(tip(page)).toHaveText(says);
  }
});

test('tools_of_another_mac_that_cannot_be_read_say_so', async ({ page, chatCore }) => {
  const s = chatCore.chat('tools');
  await seed(page, { machines: far, patch: { machine: 'mac-c' }, reply: (r) => (inner(r) ? { Err: 'the link is down' } : undefined) });
  const sec = (await byPalette(page, s.id)).locator('[data-sec="tools"]');
  await sec.locator('.insp-head .insp-acc').click();
  await expect(sec.getByText('Could not read the list of mac-c.')).toHaveAttribute('data-tip', /the link is down/);
});

test('lineage_names_the_bot_and_shows_a_mac_only_when_it_differs_from_the_parent', async ({ page, chatCore }) => {
  const s = chatCore.chat('lead');
  await seed(page, {
    machines: far,
    team: [{ id: 'b1', name: 'Ada' }],
    patch: { machine: 'mac-c' },
    children: [{ id: 'same', label: 'with-a-bot', machine: 'mac-c', teammate: 'b1' }, { id: 'other', label: 'plain', machine: 'mac-b', state: 'need' }],
  });
  const lin = (await byPalette(page, s.id)).locator('[data-sec="lineage"]');
  await expect(lin.locator('[data-row="same"] .lrow-label')).toHaveText('with-a-bot · Ada');
  await expect(lin.locator('[data-row="other"] .lrow-label')).toHaveText('plain');
  await expect(lin.locator('[data-row="other"] .agent-logo.claude')).toBeVisible();
  await expect(lin.locator('[data-row="other"] .mach-pill')).toHaveText('mac-b');
  await expect(lin.locator('[data-row="same"] .mach-pill')).toHaveCount(0);
});

test('the_lineage_number_says_in_its_tooltip_who_needs_you_and_who_failed', async ({ page, chatCore, browserName }) => {
  const s = chatCore.chat('count');
  await seed(page, { children: [{ id: 'k1', label: 'asks', state: 'need' }, { id: 'k2', label: 'broke', state: 'fail' }, { id: 'k3', label: 'works' }] });
  const lin = (await byPalette(page, s.id)).locator('[data-sec="lineage"]');
  const head = lin.locator('.insp-head .insp-acc');
  await expect(head).toHaveText('Lineage3');
  await expect(lin.locator('.lrow')).toHaveCount(3);
  await expect(lin.getByText('Running agents')).toHaveCount(0);
  await expect(head).toHaveAccessibleDescription('1 needs you · 1 failed');
  await head.focus();
  await page.keyboard.press(`Shift+${tabKey(browserName)}`);
  await page.keyboard.press(tabKey(browserName));
  await expect(tip(page)).toHaveText('1 needs you · 1 failed');
});

test('every_lineage_row_says_which_agent_it_is', async ({ page, chatCore }) => {
  const s = chatCore.chat('kinds');
  await seed(page, {
    team: [{ id: 'b1', name: 'Ada' }],
    children: [{ id: 'k1', label: 'same' }, { id: 'k2', label: 'same', kind: 'codex' }, { id: 'k3', label: 'same', kind: 'codex', teammate: 'b1' }],
    reply: (r) => (r.op === 'subagents' ? { type: 'subagents', session: s.id, kids: [{ id: 'sub', label: 'reader', state: 'working', started_at: Math.floor(Date.now() / 1000) - 60 }] } : undefined),
  });
  const lin = (await byPalette(page, s.id)).locator('[data-sec="lineage"]');
  for (const [id, name] of [['k1', /Claude.*same/], ['k2', /Codex.*same/], ['k3', /Codex.*same.*Ada/], ['sub', /Claude.*reader/]] as const) await expect(lin.locator(`[data-row="${id}"]`)).toHaveAccessibleName(name);
});

test('sections_stand_in_the_order_of_the_design_and_only_lineage_is_open', async ({ page, chatCore }) => {
  const s = chatCore.chat('order');
  const own = { id: 'n1', run: { kind: 'claude', project: s.cwd, label: '' }, at: '09:00', daily: true, next_ms: Date.now() + MIN };
  await seed(page, { children: [{ id: 'k', label: 'kid' }], reply: (r) => (r.op === 'schedule_list' ? { type: 'schedules', schedules: [own] } : r.op === 'extensions_list' ? { type: 'extensions', dir: '/x/extensions', items: [], mcp: [], own: [] } : undefined) });
  const w = await byPalette(page, s.id);
  await expect(w.locator('[data-sec]')).toHaveCount(4);
  expect(await w.locator('[data-sec]').evaluateAll((all) => all.map((x) => [x.getAttribute('data-sec'), x.querySelector('.insp-acc')!.getAttribute('aria-expanded')]))).toEqual([['lineage', 'true'], ['context', 'false'], ['tools', 'false'], ['schedules', 'false']]);
});

test('icons_of_the_rows_share_one_left_edge', async ({ page, chatCore }) => {
  const s = chatCore.chat('edge');
  await seed(page, { children: [{ id: 'k', label: 'kid' }] });
  const w = await inspector(page, s.id);
  await expect(w.locator('.insp-pr')).toBeVisible();
  const at = await w.locator('.insp-line > .insp-ico, .insp-loc-line > .insp-ico, .lrow > .insp-ico, .insp-state > .insp-ico, .insp-target > .insp-ico').evaluateAll((all) => all.map((x) => x.getBoundingClientRect()).map((r) => Math.round(r.left + r.width / 2)));
  expect(at.length).toBeGreaterThan(7);
  expect(Math.max(...at) - Math.min(...at)).toBeLessThanOrEqual(1);
});

test('the_row_of_a_project_script_stands_on_the_same_edge', async ({ page, chatCore }) => {
  const s = chatCore.chat('script');
  await seed(page);
  const w = await inspector(page, s.id);
  await w.getByRole('button', { name: 'Add project script' }).click();
  await w.getByRole('textbox', { name: 'Name' }).fill('check');
  await w.getByRole('textbox', { name: 'Command' }).fill('true');
  await w.getByRole('button', { name: 'Save' }).click();
  const at = (l: Locator) => l.locator('.insp-ico').evaluate((x) => x.getBoundingClientRect().left);
  expect(Math.abs((await at(w.getByRole('button', { name: 'Run check' }))) - (await at(w.getByRole('button', { name: 'Add project script' }))))).toBeLessThanOrEqual(1);
});

test('the_parent_in_lineage_shows_its_state', async ({ page, chatCore }) => {
  const s = chatCore.chat('boss');
  await seed(page, { patch: { attention: { working: true, waiting: false, failed: false, stale: false, last_activity: Date.now(), working_since: Date.now() - MIN } as Session['attention'] }, children: [{ id: 'kid', label: 'kid' }] });
  const w = await byPalette(page, s.id);
  await w.locator('[data-sec="lineage"] [data-row="kid"]').click();
  await expect(w.locator('[data-insp-target]')).toContainText('kid');
  await expect(w.locator('[data-sec="lineage"] .insp-row > .insp-ico')).toHaveAttribute('data-mark', 'work');
});

for (const [state, attention, word] of [
  ['waiting', { waiting: true }, 'Needs you'],
  ['failed', { failed: true }, 'failed'],
  ['working', { working: true, working_since: Date.now() - MIN }, 'working'],
] as const)
  test(`the_parent_in_lineage_says_its_state_${state}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('boss');
    await seed(page, { patch: { attention: { working: false, waiting: false, failed: false, stale: false, last_activity: Date.now(), ...attention } as Session['attention'] }, children: [{ id: 'kid', label: 'kid' }] });
    const w = await byPalette(page, s.id);
    // The word is the one of the parent's own state line.
    await expect(w.locator('.insp-state-t b')).toHaveText(word);
    await w.locator('[data-sec="lineage"] [data-row="kid"]').click();
    await expect(w.locator('[data-insp-target]')).toContainText('kid');
    const parent = w.locator('[data-sec="lineage"] .insp-row').getByRole('group');
    await expect(parent).toHaveAccessibleDescription(word);
    await expect(parent).not.toContainText(word); // no new visible word
    await expect(parent).toHaveAttribute('tabindex', '0');
    await parent.hover();
    await expect(tip(page)).toHaveText(word);
  });

test('the_parent_in_lineage_says_that_it_works_while_a_message_waits', async ({ page, chatCore }) => {
  const s = chatCore.chat('boss');
  await seed(page, { patch: { ...waits('later'), attention: { ...rests, working: true, working_since: Date.now() - MIN } as Session['attention'] }, children: [{ id: 'kid', label: 'kid' }] });
  const w = await byPalette(page, s.id);
  await w.locator('[data-sec="lineage"] [data-row="kid"]').click();
  await expect(w.locator('[data-insp-target]')).toContainText('kid');
  const row = w.locator('[data-sec="lineage"] .insp-row');
  await expect(row.locator('.insp-ico')).toHaveAttribute('data-mark', 'work');
  const parent = row.getByRole('group');
  await expect(parent).toHaveAccessibleDescription('working · 1 message waits');
  await expect(parent).not.toContainText(/working|waits/);
  await parent.hover();
  await expect(tip(page)).toHaveText('working · 1 message waits');
});

const context = (more: object) => (r: Req) => (r.op === 'session_context' ? { type: 'session_context', used: 330_000, window: 1_000_000, model: 'claude-fable-5-2', ...more } : undefined);
const table = {
  at: Date.now() - MIN,
  rows: [
    { label: 'MCP tools', tokens: 27_900, pct: 2.8 },
    { label: 'Memory files', tokens: 12_600, pct: 1.3 },
    { label: 'A new kind', tokens: 1200, pct: 0.1 },
    { label: 'Messages', tokens: 300_000, pct: 30 },
    { label: 'Autocompact buffer', tokens: 45_000, pct: 4.5 },
    { label: 'Free space', tokens: 613_300, pct: 61.3 },
  ],
};
const tip = (page: Page) => page.getByRole('tooltip');
const tabKey = (browserName: string) => (browserName === 'webkit' ? 'Alt+Tab' : 'Tab'); // WebKit's Tab skips buttons, as Safari's does

test('context_counts_up_to_the_point_where_claude_compacts', async ({ page, chatCore }) => {
  const s = chatCore.chat('scale');
  await seed(page, { reply: context({ used_percentage: 84, breakdown: table }) });
  const sec = (await inspector(page, s.id)).locator('[data-sec="context"]');
  await expect(sec.locator('.insp-head')).toContainText('84% · 330K / about 390K');
  expect(await sec.locator('.insp-head .insp-count').evaluate((x) => x.scrollWidth - x.clientWidth), 'the head fits the narrow Inspector').toBeLessThanOrEqual(0);
  expect((await sec.innerText()).split('390K'), 'the total stands once, in the heading').toHaveLength(2);
  await expect(sec).not.toContainText(/% used|From the last response|Percent of/);
  await expect(sec.locator('.ctxw-window')).toHaveText('330K / 1M');
  await expect(sec.getByRole('meter', { name: 'Context 330K / about 390K', exact: true })).toHaveAttribute('aria-valuenow', '84');
  // The bar holds only what is used, on the scale of the main number.
  const parts = await sec.locator('.ctxw-bar i').evaluateAll((all) => all.map((x) => parseFloat((x as HTMLElement).style.width)));
  expect(parts).toHaveLength(4);
  expect(parts.reduce((a, b) => a + b, 0)).toBeCloseTo(84, 0);
});

test('context_rows_show_tokens_and_keep_every_other_number_in_their_tooltip', async ({ page, chatCore }) => {
  const s = chatCore.chat('rows');
  await seed(page, { reply: context({ used_percentage: 84, breakdown: table }) });
  const sec = (await inspector(page, s.id)).locator('[data-sec="context"]');
  const rows = sec.locator('.ctxw-rows li');
  await expect(rows).toHaveText(['Messages300K', 'MCP tools27.9K', 'A new kind1.2K', 'Memory and buffer57.6K']);
  await expect(rows.first()).toHaveAccessibleDescription('30% of the whole window, 1M');
  await expect(rows.last()).toHaveAccessibleDescription('5.8% of the whole window, 1M · Memory files 12.6K · Autocompact buffer 45K');
  await expect(sec.getByRole('meter')).toHaveAccessibleDescription('From the last response · Free space 613.3K');
  // By keyboard: from the heading to the bar, then to the first row.
  await expect(sec.locator('.insp-head .insp-acc')).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(tip(page)).toHaveText('From the last response · Free space 613.3K');
  await page.keyboard.press('Tab');
  await expect(tip(page)).toHaveText('30% of the whole window, 1M');
});

test('one_of_memory_and_buffer_alone_keeps_its_name', async ({ page, chatCore }) => {
  const s = chatCore.chat('alone');
  await seed(page, { reply: context({ breakdown: { ...table, rows: table.rows.filter((r) => r.label !== 'Autocompact buffer') } }) });
  const sec = (await inspector(page, s.id)).locator('[data-sec="context"]');
  await expect(sec.locator('.ctxw-rows li')).toHaveText(['Messages300K', 'MCP tools27.9K', 'Memory files12.6K', 'A new kind1.2K']);
});

test('context_keeps_the_percent_of_claude_and_its_warning_without_a_limit', async ({ page, chatCore }) => {
  const s = chatCore.chat('near');
  await seed(page, { reply: context({ used: 864_000, used_percentage: 90 }) });
  const sec = (await inspector(page, s.id)).locator('[data-sec="context"]');
  await expect(sec.locator('.insp-head .insp-count')).toHaveText('90% · 864K / 1M');
  await expect(sec.locator('.insp-head .insp-count')).toHaveAttribute('data-tone', 'fail');
  await expect(sec.locator('.ctxw-bar')).toHaveClass(/\bbad\b/);
  await expect(sec.getByRole('meter', { name: 'Context 864K / 1M', exact: true })).toHaveAttribute('aria-valuenow', '90');
});

for (const [name, pct, more] of [['zero', 0, { used_percentage: 0 }], ['nothing', 33, {}]] as const)
  test(`context_shows_no_limit_when_claude_reports_${name}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('nolimit');
    await seed(page, { reply: context(more) });
    const sec = (await inspector(page, s.id)).locator('[data-sec="context"]');
    await expect(sec.locator('.insp-head')).toHaveText(new RegExp(`\\D${pct}% · 330K / 1M$`));
    await expect(sec).not.toContainText('about 3');
  });

test('context_opened_after_a_failed_read_reads_again_for_the_heading_and_the_bar', async ({ page, chatCore }) => {
  const s = chatCore.chat('later');
  let down = true;
  const f = await seed(page, { patch: { attention: rests as Session['attention'] }, reply: (r) => (r.op === 'session_context' && down ? { Err: 'the core starts' } : context({})(r)) });
  const sec = (await byPalette(page, s.id)).locator('[data-sec="context"]');
  await expect.poll(() => f.count('session_context')).toBeGreaterThan(0);
  await expect(sec.locator('.insp-head .insp-count')).toHaveCount(0);
  down = false;
  // The next reading is due 30 s after the last one.
  await page.evaluate(() => {
    const now = Date.now;
    Date.now = () => now() + 31_000;
  });
  await sec.locator('.insp-head .insp-acc').click();
  await expect(sec.getByRole('meter')).toHaveAttribute('aria-valuenow', '33');
  await expect(sec.locator('.insp-head .insp-count')).toHaveText('33% · 330K / 1M');
});

test('read_again_keeps_the_focus_and_its_tooltip_while_it_reads', async ({ page, chatCore, browserName }) => {
  const s = chatCore.chat('reading');
  const f = await seed(page, { patch: { pending: [], attention: rests as Session['attention'] }, reply: context({ breakdown: table }) });
  const sec = (await inspector(page, s.id)).locator('[data-sec="context"]');
  const again = sec.locator('.ctxw-show');
  const asked = () => f.sent.filter((r) => r.op === 'session_context' && r.refresh).length;
  await expect(again).toBeEnabled();
  await again.focus();
  await page.keyboard.press('Enter');
  // The stand-in sends the old table, so the button waits for a newer one for 15 s.
  await expect(again).toHaveText('Reading…');
  await expect(again).toBeDisabled();
  await expect(again).toBeFocused();
  await sec.locator('.ctxw-rows li').last().focus();
  await page.keyboard.press(tabKey(browserName));
  await expect(again).toBeFocused();
  await expect(tip(page)).toHaveText(/^Sends \/context to the agent\./);
  await page.keyboard.press('Enter');
  expect(asked()).toBe(1);
});

test('opening_context_leaves_the_focus_that_moved_in_the_inspector_meanwhile', async ({ page, chatCore }) => {
  const s = chatCore.chat('slow frame');
  await seed(page, { patch: { pending: [], attention: rests as Session['attention'] }, reply: context({ breakdown: table }) });
  await openChat(page, s.id);
  // A busy Mac: each frame of the page comes late.
  await page.evaluate(() => {
    const frame = window.requestAnimationFrame.bind(window);
    window.requestAnimationFrame = (f) => window.setTimeout(() => frame(f), 1500);
  });
  await page.locator('.composer .context-ring-btn').click();
  const again = page.locator('.sbar[data-widget="inspector"] [data-sec="context"] .ctxw-show');
  await again.focus();
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(r))); // asked after the opening's own frame, so it comes after it
  await expect(again).toBeFocused();
});

test('a_disabled_read_of_the_context_says_its_reason_in_the_tooltip', async ({ page, chatCore, browserName }) => {
  const s = chatCore.chat('reason');
  const f = await seed(page, { patch: { attention: { ...rests, working: true } as Session['attention'] }, reply: context({ breakdown: table }) });
  const sec = (await inspector(page, s.id)).locator('[data-sec="context"]');
  const again = sec.getByRole('button', { name: 'Read again' });
  await expect(again).toBeDisabled();
  await expect(again).toHaveAccessibleDescription('Available when the agent is idle.');
  const [read, button] = await Promise.all([sec.getByText(/^Read at /).boundingBox(), again.boundingBox()]);
  expect(Math.abs(read!.y + read!.height / 2 - button!.y - button!.height / 2), 'one line').toBeLessThanOrEqual(1);
  expect(button!.x).toBeGreaterThan(read!.x + read!.width);
  await sec.locator('.ctxw-rows li').last().focus();
  await page.keyboard.press(tabKey(browserName));
  await expect(again).toBeFocused();
  await expect(tip(page)).toHaveText('Available when the agent is idle.');
  await page.keyboard.press('Enter');
  expect(f.sent.some((r) => r.op === 'session_context' && r.refresh)).toBe(false);
});

test('a_refused_restart_is_said_in_place', async ({ page, chatCore }) => {
  const s = chatCore.chat('restart');
  const row = { tool: 'claude', path: '/x/claude', installed: '2.1.10', latest: null, newer: false, can_update: false, command: null, installer: null };
  await seed(page, { patch: { agent_version: '2.1.9 (Claude Code)' }, reply: (r) => (r.op === 'agent_update_state' ? { type: 'agent_updates', rows: [row], checked: true } : r.op === 'close_idle' ? { Err: 'a turn runs' } : undefined) });
  const w = await inspector(page, s.id);
  await w.getByRole('button', { name: 'Restart', exact: true }).click();
  await expect(w.getByRole('alert')).toHaveAttribute('data-tip', /a turn runs/);
});

for (const [op, role, name] of [['schedule_run_now', 'button', 'Run claude now'], ['schedule_pause', 'switch', 'claude on']] as const)
  test(`a_refused_${op}_is_said_in_place`, async ({ page, chatCore }) => {
    const s = chatCore.chat('sched');
    const own = { id: 'n1', run: { kind: 'claude', project: s.cwd, label: '' }, at: '09:00', daily: true, next_ms: Date.now() + MIN };
    await seed(page, { reply: (r) => (r.op === 'schedule_list' ? { type: 'schedules', schedules: [own] } : r.op === op ? { Err: 'the run is held' } : undefined) });
    const sec = (await inspector(page, s.id)).locator('[data-sec="schedules"]');
    await expect(sec).toBeVisible();
    if ((await sec.locator('.insp-acc').getAttribute('aria-expanded')) !== 'true') await sec.locator('.insp-acc').click();
    await sec.getByRole(role, { name }).click();
    await expect(sec.getByRole('alert')).toHaveAttribute('data-tip', /the run is held/);
  });
