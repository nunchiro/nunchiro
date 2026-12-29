// Choose items of the Session Inspector: which parts show and in which order, for every session of this window. The choice
// is stored (`inspector.items`), so most of these tests are about reading it: names of another version, broken values.
import type { Locator, Page } from '@playwright/test';
import { expect, openChat, test } from './fixtures/chat/harness';
import type { Session } from '../src/types';
import { byPalette, inspector, MIN, seed, type Opts } from './inspector-seed';

const KEY = 'nunchiro.settings.v1';
const NAMES = ['Folder', 'Editor and scripts', 'Branch and changes', 'Lineage', 'Context', 'Tools and grants', 'Schedules'];
const IDS = ['folder', 'editor', 'git', 'lineage', 'context', 'tools', 'schedules'];
const rests = { working: false, waiting: false, failed: false, stale: false, last_activity: 0, working_since: 0 };
const claude = { tool: 'claude', path: '/x/claude', installed: '2.1.10', latest: null, newer: false, can_update: false, command: null, installer: null };

/** A session for which every item has something to show. */
const full = (cwd: string, patch: Partial<Session> = {}): Opts => ({
  children: [{ id: 'kid', label: 'kid' }],
  patch: { pending: [], attention: rests as Session['attention'], ...patch },
  reply: (r) =>
    r.op === 'schedule_list' ? { type: 'schedules', schedules: [{ id: 'n1', run: { kind: 'claude', project: cwd, label: '' }, at: '09:00', daily: true, next_ms: Date.now() + MIN }] }
    : r.op === 'extensions_list' ? { type: 'extensions', items: [], mcp: [], own: [] }
    : r.op === 'agent_update_state' ? { type: 'agent_updates', rows: [claude], checked: true }
    : undefined,
});
/** Puts a stored choice in place before the first load; a reload keeps what the page saved since. */
const stored = (page: Page, items: unknown) =>
  page.addInitScript(([key, v]) => {
    if (sessionStorage.getItem('seeded')) return;
    sessionStorage.setItem('seeded', '1');
    const was = JSON.parse(localStorage.getItem(key as string) ?? '{}');
    localStorage.setItem(key as string, JSON.stringify({ ...was, features: { ...was.features, 'inspector.items': v } }));
  }, [KEY, items]);
const saved = (page: Page) => page.evaluate((key) => JSON.parse(localStorage.getItem(key) ?? '{}').features ?? {}, KEY);
/** The items on the screen, in their order: one that is hidden, or has nothing to show, may stay in the page. */
const items = (w: Locator) => w.locator('[data-item]').evaluateAll((all) => all.filter((x) => [...x.children].some((c) => c.checkVisibility())).map((x) => x.getAttribute('data-item')));
const choose = async (w: Locator) => {
  await w.getByRole('button', { name: 'Choose items' }).click();
  const list = w.getByRole('group', { name: 'Choose items' });
  await expect(list).toBeVisible();
  return list;
};
const rows = (list: Locator) => list.getByRole('switch').evaluateAll((all) => all.map((x) => x.getAttribute('aria-label')));
const done = (w: Locator) => w.getByRole('button', { name: 'Done', exact: true }).click();
const without = (...gone: string[]) => IDS.filter((x) => !gone.includes(x));

test('choose_items_lists_every_item_and_gives_the_state_line_no_switch', async ({ page, chatCore }) => {
  const s = chatCore.chat('list');
  await seed(page, full(s.cwd));
  const w = await byPalette(page, s.id);
  await expect.poll(() => items(w)).toEqual(IDS);
  const list = await choose(w);
  expect(await rows(list)).toEqual(NAMES.map((n) => `Show ${n}`));
  await expect(list).toContainText('Status Always shown');
  await expect(list).toContainText('Saved for every session on this Mac. An item with nothing to show stays hidden.');
  await expect(list.getByRole('button', { name: 'Move Folder up' })).toBeDisabled();
  await expect(list.getByRole('button', { name: 'Move Schedules down' })).toBeDisabled();
  await done(w);
  await expect(w.getByRole('button', { name: 'Choose items' })).toBeFocused();
});

test('a_hidden_item_stays_away_after_a_reload', async ({ page, chatCore }) => {
  const s = chatCore.chat('hide');
  await seed(page, full(s.cwd));
  let w = await byPalette(page, s.id);
  const list = await choose(w);
  await list.getByRole('switch', { name: 'Show Lineage' }).click();
  await expect(list.getByRole('switch', { name: 'Show Lineage' })).not.toBeChecked();
  await done(w);
  await expect.poll(() => items(w)).toEqual(without('lineage'));
  await expect.poll(async () => (await saved(page))['inspector.items']?.off).toEqual(['lineage']);
  await page.reload();
  w = await byPalette(page, s.id);
  await expect.poll(() => items(w)).toEqual(without('lineage'));
});

test('a_moved_item_keeps_its_place_after_a_reload_and_the_arrow_keeps_the_focus', async ({ page, chatCore }) => {
  const s = chatCore.chat('move');
  await seed(page, full(s.cwd));
  let w = await byPalette(page, s.id);
  const list = await choose(w);
  const up = list.getByRole('button', { name: 'Move Branch and changes up' });
  await up.focus();
  await page.keyboard.press('Enter');
  await expect(up).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(up).toBeDisabled();
  await expect(list.getByRole('button', { name: 'Move Branch and changes down' })).toBeFocused();
  await done(w);
  const now = ['git', ...without('git')];
  await expect.poll(() => items(w)).toEqual(now);
  await page.reload();
  w = await byPalette(page, s.id);
  await expect.poll(() => items(w)).toEqual(now);
});

test('an_item_moves_by_its_handle', async ({ page, chatCore }) => {
  const s = chatCore.chat('drag');
  await seed(page, full(s.cwd));
  const w = await byPalette(page, s.id);
  const list = await choose(w);
  const from = (await list.locator('[data-choose="schedules"] .insp-grip').boundingBox())!;
  const to = (await list.locator('[data-choose="editor"]').boundingBox())!;
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + 20, to.y + to.height / 2, { steps: 8 });
  await page.mouse.up();
  await done(w);
  await expect.poll(() => items(w)).toEqual(['folder', 'schedules', ...without('folder', 'schedules')]);
});

test('a_choice_made_while_an_item_is_dragged_stays_after_the_drop', async ({ page, chatCore }) => {
  const s = chatCore.chat('dragkeep');
  await seed(page, full(s.cwd));
  const w = await byPalette(page, s.id);
  const list = await choose(w);
  const from = (await list.locator('[data-choose="schedules"] .insp-grip').boundingBox())!;
  const to = (await list.locator('[data-choose="editor"]').boundingBox())!;
  await page.mouse.move(from.x + from.width / 2, from.y + from.height / 2);
  await page.mouse.down();
  await page.mouse.move(to.x + 20, to.y + to.height / 2, { steps: 8 });
  const lineage = list.getByRole('switch', { name: 'Show Lineage' });
  await lineage.press('Space');
  await expect(lineage).not.toBeChecked();
  await page.mouse.up();
  await expect.poll(async () => (await saved(page))['inspector.items']?.order).toEqual(['folder', 'schedules', ...without('folder', 'schedules')]);
  await expect(lineage).not.toBeChecked();
  expect((await saved(page))['inspector.items'].off).toEqual(['lineage']);
});

test('reset_shows_every_item_in_the_first_order', async ({ page, chatCore }) => {
  const s = chatCore.chat('reset');
  await seed(page, full(s.cwd));
  await stored(page, { order: [...IDS].reverse(), off: ['git', 'tools'] });
  const w = await byPalette(page, s.id);
  await expect.poll(() => items(w)).toEqual(without('git', 'tools').reverse());
  const list = await choose(w);
  await list.getByRole('button', { name: 'Reset', exact: true }).click();
  expect(await rows(list)).toEqual(NAMES.map((n) => `Show ${n}`));
  await expect(list.getByRole('switch', { checked: true })).toHaveCount(NAMES.length);
  await done(w);
  await expect.poll(() => items(w)).toEqual(IDS);
});

test('the_choice_holds_for_every_session', async ({ page, chatCore }) => {
  const [a, b] = [chatCore.chat('one'), chatCore.chat('two', true, false, 'one')]; // the tab strip shows one project
  await seed(page);
  let w = await byPalette(page, a.id);
  await (await choose(w)).getByRole('switch', { name: 'Show Folder' }).click();
  await done(w);
  await expect(w.locator('[data-item="editor"]')).toBeVisible();
  await expect(w.locator('[data-item="folder"]')).toBeHidden();
  w = await byPalette(page, b.id);
  await expect(w.locator('[data-item="editor"]')).toBeVisible();
  await expect(w.locator('[data-item="folder"]')).toBeHidden();
});

const READ: [name: string, value: unknown, shown: string[]][] = [
  ['names_of_a_newer_version_are_not_shown', { order: ['servers', ...IDS, 'pulls'], off: ['servers', 'git'], later: true }, without('git')],
  ['an_item_that_the_choice_does_not_know_stands_at_its_default_place', { order: ['schedules', 'folder', 'editor', 'git', 'context', 'tools'], off: [] }, ['schedules', 'folder', 'editor', 'git', 'lineage', 'context', 'tools']],
  ['a_first_item_that_the_choice_does_not_know_stands_first', { order: ['tools', 'editor', 'git', 'lineage', 'context', 'schedules'], off: [] }, ['folder', 'tools', 'editor', 'git', 'lineage', 'context', 'schedules']],
  ['a_name_that_is_there_twice_counts_once', { order: ['tools', 'folder', 'tools', 'editor', 'git', 'lineage', 'context', 'schedules'], off: ['git', 'git'] }, ['tools', 'folder', 'editor', 'lineage', 'context', 'schedules']],
  ['a_broken_order_does_not_show_a_hidden_item', { order: 'tools', off: ['tools'] }, without('tools')],
  ['a_broken_list_of_hidden_items_keeps_the_order', { order: [...IDS].reverse(), off: { tools: true } }, [...IDS].reverse()],
  ['entries_that_are_no_names_are_dropped', { order: [null, 7, ['git'], ...IDS], off: [null, { a: 1 }, 'context'] }, without('context')],
  ['a_text_in_place_of_the_choice_gives_the_default', 'tools', IDS],
  ['a_list_in_place_of_the_choice_gives_the_default', ['tools'], IDS],
  ['nothing_in_place_of_the_choice_gives_the_default', null, IDS],
];
for (const [name, value, shown] of READ)
  test(`stored_items_${name}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('read');
    await seed(page, full(s.cwd));
    await stored(page, value);
    const w = await byPalette(page, s.id);
    await expect.poll(() => items(w)).toEqual(shown);
  });

test('a_choice_of_a_newer_version_survives_a_change_here', async ({ page, chatCore }) => {
  const s = chatCore.chat('newer');
  await seed(page, full(s.cwd));
  await stored(page, { order: ['folder', 'servers', 'editor', 'git', 'pulls', 'lineage', 'context', 'tools', 'schedules'], off: ['servers', 'git'], later: true });
  const w = await byPalette(page, s.id);
  const list = await choose(w);
  expect(await rows(list)).toEqual(NAMES.map((n) => `Show ${n}`));
  await list.getByRole('switch', { name: 'Show Lineage' }).click();
  await list.getByRole('button', { name: 'Move Editor and scripts up' }).click();
  await done(w);
  await expect.poll(() => items(w)).toEqual(['editor', 'folder', 'context', 'tools', 'schedules']);
  await page.reload();
  const again = await byPalette(page, s.id);
  await expect.poll(() => items(again)).toEqual(['editor', 'folder', 'context', 'tools', 'schedules']);
  const now = (await saved(page))['inspector.items'];
  expect(now.order).toEqual(['editor', 'servers', 'folder', 'git', 'pulls', 'lineage', 'context', 'tools', 'schedules']);
  expect([...now.off].sort()).toEqual(['git', 'lineage', 'servers']);
  expect(now.later).toBe(true);
});

test('reset_leaves_the_choice_of_a_newer_version_alone', async ({ page, chatCore }) => {
  const s = chatCore.chat('newreset');
  await seed(page, full(s.cwd));
  await stored(page, { order: ['servers', ...[...IDS].reverse(), 'pulls'], off: ['tools', 'servers'], later: true });
  const w = await byPalette(page, s.id);
  await (await choose(w)).getByRole('button', { name: 'Reset', exact: true }).click();
  await done(w);
  await expect.poll(() => items(w)).toEqual(IDS);
  await expect.poll(async () => (await saved(page))['inspector.items']).toEqual({ order: ['servers', ...IDS, 'pulls'], off: ['servers'], later: true });
});

test('a_refusal_that_comes_while_the_list_is_open_is_there_after_it', async ({ page, chatCore }) => {
  const s = chatCore.chat('latehint');
  let refuse = (_: object) => {};
  const answer = new Promise<object>((r) => (refuse = r));
  const { count } = await seed(page, { ...full(s.cwd, { agent_version: '2.1.9 (Claude Code)' }), late: (r) => (r.op === 'close_idle' ? answer : undefined) });
  const w = await byPalette(page, s.id);
  await w.getByRole('button', { name: 'Restart', exact: true }).click();
  await expect.poll(() => count('close_idle')).toBe(1);
  await choose(w);
  refuse({ Err: 'a turn runs' });
  await done(w);
  await expect(w.getByRole('alert')).toBeVisible();
  await expect(w.getByRole('alert')).toHaveAttribute('data-tip', /a turn runs/);
});

test('a_refusal_of_an_item_that_was_hidden_since_stays_visible', async ({ page, chatCore }) => {
  const s = chatCore.chat('latehidden');
  let refuse = (_: object) => {};
  const answer = new Promise<object>((r) => (refuse = r));
  const { count } = await seed(page, { ...full(s.cwd), late: (r) => (r.op === 'schedule_run_now' ? answer : undefined) });
  const w = await byPalette(page, s.id);
  await w.locator('[data-sec="schedules"] .insp-acc').click();
  await w.getByRole('button', { name: 'Run claude now' }).click();
  await expect.poll(() => count('schedule_run_now')).toBe(1);
  await (await choose(w)).getByRole('switch', { name: 'Show Schedules' }).click();
  await done(w);
  await expect(w.locator('[data-item="schedules"]')).toBeHidden();
  refuse({ Err: 'the run is held' });
  await expect(w.getByRole('alert')).toBeVisible();
  await expect(w.locator('[data-item="schedules"]')).toContainText('Schedules'); // it says whose refusal it is
  await expect(w.getByRole('alert')).toHaveAttribute('data-tip', /the run is held/);
});

test('a_commit_that_is_refused_after_its_item_was_hidden_shows_the_reason_and_the_message', async ({ page, chatCore }) => {
  const s = chatCore.chat('latecommit');
  let refuse = (_: object) => {};
  const answer = new Promise<object>((r) => (refuse = r));
  const { count } = await seed(page, { reply: (r) => (r.op === 'commit_draft' ? { type: 'commit_draft', head: 'a1', changes: 'c1' } : undefined), late: (r) => (r.op === 'git_commit' ? answer : undefined) });
  const w = await byPalette(page, s.id);
  await w.getByRole('button', { name: 'Commit', exact: true }).click();
  const form = w.getByRole('form', { name: 'Commit' });
  await form.getByRole('textbox').fill('a message');
  await form.getByRole('button', { name: 'Commit', exact: true }).click();
  await expect.poll(() => count('git_commit')).toBe(1);
  await (await choose(w)).getByRole('switch', { name: 'Show Branch and changes' }).click();
  await done(w);
  await expect(form).toBeHidden();
  refuse({ Err: 'the hook refused it' });
  const said = w.getByRole('alert').filter({ hasText: 'the hook refused it' });
  await expect(said).toBeVisible();
  await said.getByText('Details').click();
  await expect(said.getByText('the hook refused it')).toBeVisible();
  await expect(form.getByRole('textbox')).toHaveValue('a message');
});

test('a_draft_of_a_project_script_stays_while_items_are_chosen', async ({ page, chatCore }) => {
  const s = chatCore.chat('draft');
  await seed(page, full(s.cwd));
  const w = await byPalette(page, s.id);
  await w.getByRole('button', { name: 'Add project script' }).click();
  await w.getByRole('textbox', { name: 'Name' }).fill('dev server');
  const list = await choose(w);
  await expect(w.getByRole('textbox', { name: 'Name' })).toBeHidden();
  await list.getByRole('button', { name: 'Move Editor and scripts up' }).click();
  await done(w);
  await expect(w.getByRole('textbox', { name: 'Name' })).toHaveValue('dev server');
});

for (const [name, off] of [['shown', []], ['hidden', ['folder']]] as const)
  test(`a_link_that_allows_less_is_said_once_with_the_folder_${name}`, async ({ page, chatCore }) => {
    const s = chatCore.chat('less');
    const fleet = { type: 'machines', machines: [{ machine: 'mac-c', status: 'x', channel: { state: 'up' }, access: 'read-only' }] };
    await seed(page, { patch: { machine: 'mac-c', canonical_mode: 'full-access' }, reply: (r) => (r.op === 'machine_status' && !r.label ? fleet : undefined) });
    await stored(page, { order: IDS, off });
    const w = await byPalette(page, s.id);
    await expect(w.locator('[data-item="editor"]')).toBeVisible();
    await expect(w.getByText(/mac-c.*Link access: Read only/)).toBeVisible();
    await expect(w.getByText(/Link access: Read only$/)).toHaveCount(1);
  });

test('the_ring_shows_a_hidden_context_and_the_stored_choice_stays', async ({ page, chatCore }) => {
  const s = chatCore.chat('ring');
  await seed(page);
  await stored(page, { order: IDS, off: ['context'] });
  const w = await inspector(page, s.id); // it opens the Inspector through the ring
  await expect(w.locator('[data-item="context"] .insp-acc')).toHaveAttribute('aria-expanded', 'true');
  expect((await saved(page))['inspector.items'].off).toEqual(['context']);
  await expect((await choose(w)).getByRole('switch', { name: 'Show Context' })).not.toBeChecked();
});

test('a_hidden_lineage_that_was_asked_for_is_gone_when_the_inspector_opens_again', async ({ page, chatCore }) => {
  const s = chatCore.chat('asked');
  await seed(page, full(s.cwd, { children: { running: 1, needs_you: 0, failed: 0 }, attention: { ...rests, waiting_for_children: true } as Session['attention'] }));
  await stored(page, { order: IDS, off: ['lineage'] });
  await openChat(page, s.id);
  await page.locator('button.wline.ready').click();
  const w = page.locator('.sbar[data-widget="inspector"] .insp');
  await expect(w.locator('[data-item="lineage"]')).toBeVisible();
  const icon = page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Inspector', exact: true });
  await icon.click();
  await expect(w).toHaveCount(0);
  await icon.click();
  await expect(w.locator('[data-item="editor"]')).toBeVisible();
  await expect(w.locator('[data-item="lineage"]')).toBeHidden();
  expect((await saved(page))['inspector.items'].off).toEqual(['lineage']);
});

test('items_that_were_asked_for_stay_until_the_inspector_closes_or_the_person_hides_them', async ({ page, chatCore }) => {
  const s = chatCore.chat('askedboth');
  await seed(page, full(s.cwd, { children: { running: 1, needs_you: 0, failed: 0 }, attention: { ...rests, waiting_for_children: true } as Session['attention'] }));
  await stored(page, { order: IDS, off: ['lineage', 'context'] });
  const w = await inspector(page, s.id); // it opens the Inspector through the ring
  const [context, lineage] = [w.locator('[data-item="context"]'), w.locator('[data-item="lineage"]')];
  await expect(context).toBeVisible();
  await page.locator('button.wline.ready').click();
  await expect(lineage).toBeVisible();
  await expect(context).toBeVisible();
  let list = await choose(w);
  await list.getByRole('button', { name: 'Move Folder down' }).click();
  await done(w);
  await expect(context).toBeVisible();
  await expect(lineage).toBeVisible();
  list = await choose(w);
  const show = list.getByRole('switch', { name: 'Show Context' });
  await show.click();
  await expect(show).toBeChecked();
  await show.click();
  await done(w);
  await expect(lineage).toBeVisible();
  await expect(context).toBeHidden();
  const icon = page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Inspector', exact: true });
  await icon.click();
  await expect(w).toHaveCount(0);
  await icon.click();
  await expect(w.locator('[data-item="editor"]')).toBeVisible();
  await expect(lineage).toBeHidden();
  expect((await saved(page))['inspector.items'].off.sort()).toEqual(['context', 'lineage']);
});

test('every_name_is_whole_at_the_usual_width_in_every_language', async ({ page, chatCore }) => {
  const s = chatCore.chat('names');
  await seed(page, full(s.cwd));
  await openChat(page, s.id); // it waits for the English status line; the language changes after it
  for (const language of ['en', 'ko', 'ja', 'zh-Hans', 'zh-Hant', 'es', 'fr', 'pt']) {
    await page.evaluate(([key, to]) => localStorage.setItem(key, JSON.stringify({ ...JSON.parse(localStorage.getItem(key) ?? '{}'), language: to })), [KEY, language]);
    await page.reload();
    await page.locator('.composer .context-ring-btn').click();
    const w = page.locator('.sbar[data-widget="inspector"] .insp');
    await w.evaluate((el) => (el.closest<HTMLElement>('.sbar')!.style.cssText += ';width:250px;min-width:250px;max-width:250px;flex:none'));
    await w.locator('.insp-add').last().click();
    await expect(w.locator('[data-choose]')).toHaveCount(IDS.length);
    // Not cut, two lines at most, and no Latin word broken in the middle.
    const bad = await w.locator('[data-choose] > .insp-grow').evaluateAll((all) =>
      all.flatMap((el) => {
        const text = el.firstChild!;
        const lines = (from: number, to: number) => {
          const r = document.createRange();
          r.setStart(text, from);
          r.setEnd(text, to);
          return new Set([...r.getClientRects()].map((x) => Math.round(x.top))).size;
        };
        const name = text.textContent!;
        const broken = [...name.matchAll(/\p{Script=Latin}+/gu)].some((m) => lines(m.index, m.index + m[0].length) > 1);
        return el.scrollWidth > el.clientWidth || lines(0, name.length) > 2 || broken ? [name] : [];
      }),
    );
    expect(bad, language).toEqual([]);
  }
});

test('the_reason_of_another_mac_stays_when_the_branch_part_is_hidden', async ({ page, chatCore }) => {
  const s = chatCore.chat('far');
  await seed(page, { machines: ['mac-b', 'mac-c'], patch: { machine: 'mac-c' } });
  await stored(page, { order: IDS, off: ['git'] });
  const w = await byPalette(page, s.id);
  await expect(w.locator('[data-item="editor"]').getByText('Runs on mac-c. Open it in the window of mac-c.')).toBeVisible();
  await expect(w.getByText('Runs on mac-c. Open it in the window of mac-c.')).toHaveCount(1);
});

test('with_every_item_hidden_the_state_the_restart_hint_and_the_way_back_stay', async ({ page, chatCore }) => {
  const s = chatCore.chat('empty');
  await seed(page, full(s.cwd, { agent_version: '2.1.9 (Claude Code)' }));
  const w = await byPalette(page, s.id);
  const auto = (await saved(page))['inspector.auto'];
  const list = await choose(w);
  for (const n of NAMES) await list.getByRole('switch', { name: `Show ${n}` }).click();
  await done(w);
  await expect.poll(() => items(w)).toEqual([]);
  await expect(w.locator('.insp-state')).toBeVisible();
  await expect(w.getByRole('button', { name: 'Restart', exact: true })).toBeVisible();
  await expect(w.getByRole('button', { name: 'Choose items' })).toBeVisible();
  expect((await saved(page))['inspector.auto']).toEqual(auto);
});
