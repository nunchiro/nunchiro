// OD28-01e: the Inspector has a place on the right bar (fresh arrangements, and saved ones once), opens by itself on a
// wide window (a switch in its own target bar), follows the split pane in focus unless pinned, and a split pane's ⓘ
// shows it while it is closed. The side pane's terminal tabs cut their names with an ellipsis and stand apart.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { injectPending, item } from './agent-pane';
import { expect, openChat, test } from './fixtures/chat/harness';
import { cleanBars, DEFAULT_BARS, PLACED, type Bars } from '../src/layout/bars';
import { autoStep, mayYield, target, yielded, type Mem, type View } from '../src/inspector/auto';

const W = (shown: string | null, wide = true, ready = true): View => ({ wide, shown, ready });
/** Runs the rule over views in order, starting from `m`; returns each step's act and the last memory. */
function run(views: View[], m: Mem = { dismissed: false }, on = true) {
  const acts: (string | null)[] = [];
  let prev: View | null = null;
  for (const v of views) {
    const r = autoStep(prev, v, on, m);
    acts.push(r.act);
    m = r.m;
    prev = v;
  }
  return { acts, m };
}

test('inspector_is_first_on_a_fresh_right_bar', () => {
  expect(PLACED).toBe(4);
  expect(DEFAULT_BARS.right[0]).toBe('inspector');
  expect(DEFAULT_BARS.right).toEqual(['inspector', 'board', 'decisions', 'terminal', 'browser', 'diff', 'artifacts', 'history', null, 'layout']);
});

test('a_saved_arrangement_gains_the_inspector_once_at_the_top', () => {
  const left = ['tree', 'files', 'search', null, null, null, null, null, null, 'settings'];
  const right = ['board', 'decisions', 'terminal', 'browser', 'diff', 'artifacts', 'history', null, null, 'layout'];
  const got = cleanBars({ left, right, active: { left: 'tree', right: 'diff' }, placed: 3 })!;
  // The icons under it move down one slot into the first free one; the open sidebar stays.
  expect(got.right).toEqual(['inspector', 'board', 'decisions', 'terminal', 'browser', 'diff', 'artifacts', 'history', null, 'layout']);
  expect(got.active.right).toBe('diff');
  expect(got.placed).toBe(4);
  // Removed later, it stays away.
  const removed = { ...got, right: got.right.map((x) => (x === 'inspector' ? null : x)) };
  expect(cleanBars(removed)!.right).not.toContain('inspector');
  // A store at 3 whose History was removed keeps it removed while version 4 adds the Inspector.
  const noHistory = cleanBars({ left, right: right.map((x) => (x === 'history' ? null : x)), active: { left: 'tree', right: null }, placed: 3 })!;
  expect(noHistory.right).not.toContain('history');
  expect(noHistory.right[0]).toBe('inspector');
});

test('a_full_right_bar_puts_the_inspector_on_the_left_bar', () => {
  const left = ['tree', 'files', 'search', null, null, null, null, null, null, 'settings'];
  const right = ['board', 'decisions', 'terminal', 'browser', 'diff', 'artifacts', 'history', 'hands', 'widget:x', 'layout'];
  const got = cleanBars({ left, right, active: { left: 'tree', right: null }, placed: 3 } as unknown as Bars);
  expect(got?.right).toEqual(right);
  expect(got?.left[3]).toBe('inspector');
});

test('auto_opens_on_a_wide_window_with_its_side_empty', () => {
  expect(run([W(null, true, false), W(null)]).acts).toEqual([null, 'open']);
  // Another widget on its side: no open. Off: no open.
  expect(run([W('diff')]).acts).toEqual([null]);
  expect(run([W(null)], { dismissed: false }, false).acts).toEqual([null]);
  // Under 1280 px with its side empty: no open.
  expect(run([W(null, false)]).acts).toEqual([null]);
});

test('auto_collapses_under_1280_and_comes_back_when_wide', () => {
  const { acts, m } = run([W(null), W('inspector'), W('inspector', false), W(null, false), W(null, true)]);
  expect(acts).toEqual(['open', null, 'close', null, 'open']);
  expect(m.dismissed).toBe(false);
  // Opened by hand on a narrow window, it is not closed under the user.
  expect(run([W(null, false), W('inspector', false)]).acts).toEqual([null, null]);
});

test('auto_respects_a_close_by_hand_and_another_widget', () => {
  // Closed by hand: it stays closed, across a narrow and a wide window.
  const closed = run([W(null), W('inspector'), W(null), W(null, false), W(null, true)]);
  expect(closed.acts).toEqual(['open', null, null, null, null]);
  expect(closed.m.dismissed).toBe(true);
  // Another widget opened on its side, then closed: it stays closed too.
  const other = run([W(null), W('inspector'), W('diff'), W(null)]);
  expect(other.acts).toEqual(['open', null, null, null]);
  expect(other.m.dismissed).toBe(true);
  // Opened by hand again: the rule is back.
  const again = run([W(null), W('inspector'), W('inspector', false), W(null, false), W(null, true)], { dismissed: true });
  expect(again.acts).toEqual([null, null, 'close', null, 'open']);
});

test('auto_yields_to_a_pane_that_opened_by_itself', () => {
  const { m } = run([W(null), W('inspector')]);
  expect(mayYield(m, 'inspector')).toBe(true);
  // The pane takes the side, then closes: the Inspector comes back (not a close by hand).
  const back = run([W('inspector'), W('terminal'), W(null)], yielded(m));
  expect(back.acts).toEqual([null, null, 'open']);
  expect(back.m.dismissed).toBe(false);
  // One the user opened is never yielded.
  const own = run([W(null, false), W('inspector', false)]);
  expect(mayYield(own.m, 'inspector')).toBe(false);
});

test('target_follows_the_focused_split_unless_pinned', () => {
  const a = { id: 'a' };
  const b = { id: 'b' };
  const all = [a, b];
  expect(target(null, undefined, null, all, a)).toBe(a);
  expect(target(null, undefined, 'b', all, a)).toBe(b);
  // A focused split whose session is gone falls back to the session in view.
  expect(target(null, undefined, 'gone', all, a)).toBe(a);
  // A pin wins over the focus; a pin whose session is gone shows none.
  expect(target(b, 'b', 'a', all, a)).toBe(b);
  expect(target(null, 'gone', 'a', all, a)).toBe(null);
});

/** Lets the Inspector open by itself in this window (the suite turns it off: fixtures). */
const autoOn = (page: Page) => page.addInitScript(() => localStorage.removeItem('nunchiro.test.inspector-auto'));
/** Two frames: the rule and what it does have been drawn. */
const rested = (page: Page) => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
const sidebar = (page: Page) => page.locator('.sbar[data-widget="inspector"]');
const rightBar = (page: Page) => page.getByRole('navigation', { name: 'Right bar' });

test('inspector_opens_on_a_wide_window_and_closes_under_1280', async ({ page, chatCore }) => {
  const s = chatCore.chat('wide');
  await autoOn(page);
  await openChat(page, s.id);
  await expect(sidebar(page)).toBeVisible();
  await expect(rightBar(page).getByRole('button', { name: 'Inspector', exact: true })).toBeVisible();
  await expect(sidebar(page).locator('[data-insp-target]')).toContainText('wide');
  await page.setViewportSize({ width: 1200, height: 900 });
  await expect(sidebar(page)).toHaveCount(0);
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect(sidebar(page)).toBeVisible();
});

test('inspector_closed_by_hand_stays_closed_after_resize_and_reload', async ({ page, chatCore }) => {
  const s = chatCore.chat('hand');
  await autoOn(page);
  await openChat(page, s.id);
  await expect(sidebar(page)).toBeVisible();
  await rightBar(page).getByRole('button', { name: 'Inspector', exact: true }).click();
  await expect(sidebar(page)).toHaveCount(0);
  await page.setViewportSize({ width: 1200, height: 900 });
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.reload();
  await expect(page.getByRole('status').filter({ hasText: /^Connected$/ })).toBeVisible();
  await expect(page.locator(`.chat[data-session="${s.id}"]`)).toBeVisible();
  await expect(sidebar(page)).toHaveCount(0);
});

test('auto_switch_lives_in_the_inspector_target_bar', async ({ page, chatCore }) => {
  const s = chatCore.chat('switch');
  await autoOn(page);
  await openChat(page, s.id);
  const auto = sidebar(page).getByRole('button', { name: 'Open on wide windows' });
  await expect(auto).toHaveAttribute('aria-pressed', 'true');
  await auto.click();
  await expect(auto).toHaveAttribute('aria-pressed', 'false');
  // Off: a narrow window leaves it open.
  await page.setViewportSize({ width: 1200, height: 900 });
  await expect(sidebar(page)).toBeVisible();
});

// The rule opens and closes the Inspector to help; it must not end what the person is writing in it.
test('auto_does_not_close_an_inspector_that_holds_a_typed_text', async ({ page, chatCore }) => {
  const s = chatCore.chat('typed');
  await autoOn(page);
  await openChat(page, s.id);
  await sidebar(page).getByRole('button', { name: 'Add project script' }).click();
  const name = sidebar(page).getByRole('textbox', { name: 'Name' });
  await name.fill('check');
  await name.evaluate((el: HTMLElement) => el.blur()); // the text counts, not only the focus
  await page.setViewportSize({ width: 1200, height: 900 });
  await rested(page);
  await expect(name).toHaveValue('check');
  // The text is gone: the Inspector stays, nothing closes without a change of the window. The next narrow window closes it.
  await sidebar(page).getByRole('button', { name: 'Cancel', exact: true }).click();
  await rested(page);
  await expect(sidebar(page)).toBeVisible();
  await sidebar(page).evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  await page.setViewportSize({ width: 1440, height: 900 });
  await rested(page);
  await page.setViewportSize({ width: 1200, height: 900 });
  await expect(sidebar(page)).toHaveCount(0);
});

test('auto_does_not_close_an_inspector_that_has_the_keyboard_focus', async ({ page, chatCore }) => {
  const s = chatCore.chat('focused');
  await autoOn(page);
  await openChat(page, s.id);
  const add = sidebar(page).getByRole('button', { name: 'Add project script' });
  await add.focus();
  await page.setViewportSize({ width: 1200, height: 900 });
  await rested(page);
  await expect(add).toBeFocused();
});

test('a_terminal_that_opens_by_itself_leaves_an_inspector_that_holds_a_typed_text', async ({ page, chatCore }) => {
  const s = chatCore.chat('asked');
  await autoOn(page);
  const state = await injectPending(page);
  await openChat(page, s.id);
  await sidebar(page).getByRole('button', { name: 'Add project script' }).click();
  const name = sidebar(page).getByRole('textbox', { name: 'Name' });
  await name.fill('check');
  await name.evaluate((el: HTMLElement) => el.blur());
  const pane = page.locator('[data-side-pane]:not([hidden])');
  const terminal = rightBar(page).getByRole('button', { name: /Terminal/ });
  state.items[s.id] = [item(s.id, 'dialog', ['screen'])]; // the chat cannot draw it, so its terminal opens by itself
  state.push();
  await expect(terminal.locator('.wdot')).toBeVisible(); // its icon says that something waits there
  await expect(name).toHaveValue('check');
  await expect(pane).toHaveCount(0);
  // Without the text the next one takes the side, as before.
  await sidebar(page).getByRole('button', { name: 'Cancel', exact: true }).click();
  await sidebar(page).evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
  state.items[s.id] = [];
  state.push();
  await expect(terminal.locator('.wdot')).toHaveCount(0);
  state.items[s.id] = [item(s.id, 'dialog', ['screen'])];
  state.push();
  await expect(pane).toBeVisible();
  await expect(sidebar(page)).toHaveCount(0);
});

test('pin_keeps_the_inspector_on_its_session', async ({ page, chatCore }) => {
  const a = chatCore.chat('alpha', true, false, 'shared');
  const b = chatCore.chat('beta', true, false, 'shared');
  await autoOn(page);
  await openChat(page, a.id);
  const name = sidebar(page).locator('[data-insp-target]');
  await expect(name).toContainText('alpha');
  await expect(name).toContainText('shared');
  const pin = sidebar(page).getByRole('button', { name: 'Keep showing alpha' });
  await pin.click();
  await page.locator(`.tab[data-tab="${b.id}"]`).click();
  await expect(name).toContainText('alpha');
  await sidebar(page).getByRole('button', { name: 'Follow the session in focus' }).click();
  await expect(name).toContainText('beta');
});

test('split_pane_focus_aims_the_inspector_and_its_i_opens_it', async ({ page, chatCore }) => {
  const host = chatCore.chat('host', true, false, 'pair');
  const side = chatCore.chat('sidekick', true, false, 'pair');
  await page.addInitScript(([h, sd]) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [h]: [{ id: 'od28', side: 'right', what: `session:${sd}` }] })), [host.id, side.id]);
  await openChat(page, host.id);
  // The Inspector is closed (the suite's switch is off): the split's header has ⓘ.
  const split = page.locator('[data-split-id="od28"]');
  await expect(split).toHaveAttribute('data-split-session', side.id);
  await split.locator('[data-split-inspector]').click();
  await expect(sidebar(page).locator('[data-insp-target]')).toContainText('sidekick');
  await expect(split.locator('[data-split-inspector]')).toHaveCount(0);
  // A press in the session view aims it back at the session in view.
  await page.locator('[data-split-host] > .scol').click({ position: { x: 40, y: 160 } });
  await expect(sidebar(page).locator('[data-insp-target]')).toContainText('host');
});

const zone = (id: string, widget: string, extra = '') => `\n[[root.children]]\nid = "${id}"\n${extra}widgets = ["${widget}"]\n`;
const layoutFile = (home: string, zones: string) => fs.writeFileSync(path.join(home, 'layout.toml'), `version = 1\nlocked = false\n\n[root]\nid = "centre"\nsplit = "column"\n${zones}`);

test('closing_the_focused_split_returns_the_inspector_to_the_session_in_view', async ({ page, chatCore }) => {
  const host = chatCore.chat('host', true, false, 'pair');
  const side = chatCore.chat('sidekick', true, false, 'pair');
  await page.addInitScript(([h, sd]) => localStorage.setItem('nunchiro.splits.v1', JSON.stringify({ [h]: [{ id: 'od28', side: 'right', what: `session:${sd}` }] })), [host.id, side.id]);
  // A resized composer keeps a zone of its own, outside the split view: the focus closeSplit gives it aims nothing.
  layoutFile(chatCore.home, zone('terminal', 'terminal') + zone('composer', 'composer', 'size = 200\n'));
  await openChat(page, host.id);
  const split = page.locator('[data-split-id="od28"]');
  await split.locator('[data-split-inspector]').click();
  const name = sidebar(page).locator('[data-insp-target]');
  await expect(name).toContainText('sidekick');
  // The press on ✕ aims at the split before the click removes it.
  await split.getByRole('button', { name: 'Close split' }).click();
  await expect(split).toHaveCount(0);
  await expect(name).toContainText('host');
});

test('a_layout_pinned_inspector_has_no_pin_of_its_own', async ({ page, chatCore }) => {
  const s = chatCore.chat('pinned');
  layoutFile(chatCore.home, zone('held', `inspector@${s.id}`) + zone('terminal', 'terminal') + zone('composer', 'composer'));
  await openChat(page, s.id);
  const held = page.locator('[data-zone-id="held"]');
  await expect(held.locator('[data-insp-target]')).toContainText('pinned');
  // The other Inspector pins the same session: its 📌 is not the layout pin's to show or clear.
  await rightBar(page).getByRole('button', { name: 'Inspector', exact: true }).click();
  await sidebar(page).getByRole('button', { name: 'Keep showing pinned' }).click();
  await expect(sidebar(page).getByRole('button', { name: 'Follow the session in focus' })).toBeVisible();
  await expect(held.getByRole('button', { name: /^(Follow the session|Keep showing)/ })).toHaveCount(0);
});

test('shell_tabs_share_a_narrow_side_pane', async ({ page, chatCore }) => {
  const s = chatCore.chat('narrow');
  await openChat(page, s.id);
  // The pane's own markup (SidePane.tsx: the PTY tab, then three shells with their ✕), styled by the window's CSS.
  const box = await page.evaluate(() => {
    const host = document.createElement('div');
    host.className = 'spane';
    host.style.width = '260px';
    const tab = (name: string) => `<button role="tab" class="tt" aria-selected="false"><span class="tl">${name}</span></button>`;
    const shell = (n: number) => `<span class="pt">${tab(`New Claude session with a long name ${n}`)}<button class="px">✕</button></span>`;
    host.innerHTML = `<div class="tdh"><div class="ptabs" role="tablist">${tab('Claude · New Claude session with a long name <i>PTY</i>')}${shell(1)}${shell(2)}${shell(3)}</div></div>`;
    document.body.append(host);
    const rect = (e: Element) => e.getBoundingClientRect();
    const pty = host.querySelector('.ptabs > .tt')!;
    const shells = [...host.querySelectorAll('.pt')];
    const widths = shells.map((e) => rect(e).width);
    const out = {
      over: Math.max(0, Math.round(rect(shells.at(-1)!).right - rect(host).right)),
      spread: Math.round(Math.max(...widths) - Math.min(...widths)),
      // A shell tab (with its ✕) gets about the PTY tab's share, not only what the PTY tab leaves.
      even: Math.min(...widths, rect(pty).width) / Math.max(...widths, rect(pty).width) > 0.8,
      closeInside: shells.every((e) => rect(e.querySelector('.px')!).right <= rect(e).right + 0.5),
      cut: shells.every((e) => e.querySelector('.tl')!.scrollWidth > e.querySelector('.tl')!.clientWidth),
    };
    host.remove();
    return out;
  });
  expect(box).toEqual({ over: 0, spread: 0, even: true, closeInside: true, cut: true });
});

test('terminal_tab_names_cut_with_an_ellipsis_and_the_shown_tab_stands_apart', async ({ page, chatCore }) => {
  const s = chatCore.chat('tabs');
  await openChat(page, s.id);
  // The pane's own markup (SidePane.tsx tabButton) with a long name, styled by pane.css.
  const box = await page.evaluate(() => {
    const host = document.createElement('div');
    host.className = 'spane';
    host.style.width = '600px';
    host.innerHTML = '<div class="tdh"><div class="ptabs" role="tablist"><button role="tab" class="tt" aria-selected="false"><span class="tl">Claude · New Claude session with a long name <i>PTY</i></span></button><span class="pt"><button role="tab" class="tt" aria-selected="true"><span class="tl">New Claude session with a long name too</span></button></span></div></div>';
    document.body.append(host);
    const [pty, shell] = [...host.querySelectorAll<HTMLElement>('.tt')];
    const label = pty.querySelector<HTMLElement>('.tl')!;
    const out = {
      overflow: getComputedStyle(label).textOverflow,
      cut: label.scrollWidth > label.clientWidth,
      within: label.getBoundingClientRect().right <= pty.getBoundingClientRect().right,
      shellCut: shell.querySelector<HTMLElement>('.tl')!.scrollWidth > shell.querySelector<HTMLElement>('.tl')!.clientWidth,
      edge: getComputedStyle(shell).boxShadow,
      line: getComputedStyle(shell.parentElement!).borderLeftStyle,
    };
    host.remove();
    return out;
  });
  expect(box).toMatchObject({ overflow: 'ellipsis', cut: true, within: true, shellCut: true, line: 'solid' });
  expect(box.edge).not.toBe('none');
});
