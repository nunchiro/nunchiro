// The sidebar lists what a project is made of (its Lead and bots, its worktrees, its notes); an ordinary session of the
// main folder lives in the tab strip only. The head's bars still count every session, so none that waits or failed is out
// of reach. With it: Level 1 names start under the project's name, every session tab names its agent by its mark and keeps
// a readable width, and the chat column reserves no Needs you tray unless the user places one.
import type { Locator, Page } from '@playwright/test';
import { injectPending, item } from './agent-pane';
import { stripAbove, expect, openWindow, test } from './fixtures';
import { mates, openSeat, repo, tokenClaude } from './leader-990';
import { openSettings } from './settings-modal';
import { patchSnapshots } from './tree-mock-states';
import { seed } from './tree-seed';
import { ended } from './tree-done-seed';

const grp = (app: Page, name: string) => app.locator(`.grp[data-project="${name}"]`);
const row = (app: Page, id: string) => app.locator(`.tree button.row.wt2[data-menu-session="${id}"]`);
const bar = (app: Page, name: string, tone: string) => grp(app, name).locator(`> .row.head .hb[data-tone="${tone}"]`);
/** Where an element's own text starts on screen. */
const textX = (l: Locator) =>
  l.evaluate((e) => {
    const r = document.createRange();
    r.selectNodeContents(e);
    return r.getBoundingClientRect().left;
  });

test('tree_lists_worktrees_lead_and_bots_only: an ordinary main-folder session is a tab, not a row; the head bars still reach it', async ({ app, core }) => {
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  // A bot of a project with a Lead sits under that Lead; one with no Lead over it has its own row.
  mates(core, [
    { id: 'lead-main', name: 'Main', project, lead: true },
    { id: 'bot-ori', name: 'Ori', project: repo(core, 'lumen') },
  ]);
  const plain = core.shell(project, 'plain');
  const busy = core.shell(project, 'busy');
  const asks = core.shell(project, 'asks');
  const broke = core.shell(project, 'broke');
  core.cli('worktree', 'create', '--project', project, '--branch', 'docs', '--no-focus');
  const patch = await patchSnapshots(app);
  await openWindow(app, {}, core);
  patch({ busy: { working: true }, asks: { waiting: true }, broke: { failed: true } }); // before a seat opens: it sends the last snapshot again, and one without the new seat would drop its tab
  const ori = await openSeat(app, core, 'Ori');
  const lead = await openSeat(app, core, 'Main'); // last: the strip shows the open seat's project

  // The Lead first, the bot with its face, the worktree.
  await expect(row(app, lead)).toBeVisible();
  await expect(row(app, ori).locator('.face')).toBeVisible();
  await expect(app.locator('.tree .wtwrap[data-wt] .row.wt2', { hasText: 'docs' })).toBeVisible();
  // The ordinary sessions: no row, a tab each.
  for (const s of [plain, busy, asks, broke]) {
    await expect(row(app, s.id)).toHaveCount(0);
    await expect(app.locator(`.tab[data-tab="${s.id}"]`)).toHaveCount(1);
  }
  // The head's bars count them, and a bar opens the one it counts.
  await expect(bar(app, 'nunchiro', 'work')).toHaveAttribute('data-ids', busy.id);
  await bar(app, 'nunchiro', 'need').click();
  await expect(app.locator(`.tab[data-tab="${asks.id}"]`)).toHaveAttribute('aria-selected', 'true');
  await bar(app, 'nunchiro', 'fail').click();
  await expect(app.locator(`.tab[data-tab="${broke.id}"]`)).toHaveAttribute('aria-selected', 'true');
});

test('just_finished_main_session_counts_at_once: with no row of its own it is in the green bar from the moment it ends', async ({ app, core }) => {
  const project = core.project('demo');
  core.shell(project, 'keep');
  const s = core.shell(project, 'short', '/bin/sh', '-c', 'read x');
  await openWindow(app, {}, core);
  core.run(['session', 'send-text', s.id, 'done\r']);
  await expect(bar(app, 'demo', 'done')).toHaveAttribute('data-ids', s.id, { timeout: 15_000 });
  await expect(app.locator(`.tree [data-just="${s.id}"]`)).toHaveCount(0);
});

test('bracket_walk_reaches_a_session_with_no_row: "]" lands on the head bar that counts it, and Enter opens it', async ({ app, core }) => {
  const project = core.project('demo');
  core.shell(project, 'keep');
  const asks = core.shell(project, 'asks');
  const patch = await patchSnapshots(app);
  await openWindow(app, {}, core);
  patch({ asks: { waiting: true } });
  await expect(bar(app, 'demo', 'need')).toBeVisible();
  await grp(app, 'demo').locator('> .row.head > button.n').focus();
  await app.keyboard.press(']');
  await expect(bar(app, 'demo', 'need')).toBeFocused();
  await app.keyboard.press('Enter');
  await expect(app.locator(`.tab[data-tab="${asks.id}"]`)).toHaveAttribute('aria-selected', 'true');
});

for (const scheme of ['dark', 'light'] as const)
  test(`level_one_icons_start_under_the_project_name: grouped or not, wide or narrow (${scheme})`, async ({ app, core }) => {
    await app.emulateMedia({ colorScheme: scheme });
    tokenClaude(core);
    const alone = repo(core, 'alone');
    const inside = repo(core, 'inside');
    mates(core, [{ id: 'lead-main', name: 'Main', project: alone, lead: true }]);
    for (const p of [alone, inside]) {
      core.shell(p, 'plain');
      core.cli('worktree', 'create', '--project', p, '--branch', 'docs', '--no-focus');
    }
    seed(core, { op: 'group_create', name: 'Work', project: inside });
    await openWindow(app, {}, core);
    const lead = await openSeat(app, core, 'Main');
    for (const width of [320, 220]) {
      await app.locator('.sbar.l').evaluate((e, w) => void ((e as HTMLElement).style.width = `${w}px`), width);
      for (const name of ['alone', 'inside']) {
        const head = await textX(grp(app, name).locator('> .row.head .n b'));
        const wt = await grp(app, name).locator('.wtwrap[data-wt] .ricon').evaluate((e) => e.getBoundingClientRect().x);
        expect(Math.abs(wt - head), `${name} worktree at ${width}px: ${wt} against ${head}`).toBeLessThanOrEqual(1);
      }
      const head = await textX(grp(app, 'alone').locator('> .row.head .n b'));
      expect(Math.abs((await row(app, lead).locator('.ricon .face').evaluate((e) => e.getBoundingClientRect().x)) - head), `lead at ${width}px`).toBeLessThanOrEqual(1);
    }
    await app.locator('.sbar.l').screenshot({ path: `../.scratch/shots/tree-outdent-${scheme}.png` });
  });

test('session_tabs_name_their_agent_and_stay_readable: the mark beside the dot; 112 to 200 px, the strip scrolls', async ({ app, core }) => {
  const project = core.project('demo');
  const claude = core.agent(project, 'writer', 'never-created');
  const ids = Array.from({ length: 10 }, (_, i) => core.shell(project, `a-long-session-name-${i}`).id);
  await app.setViewportSize({ width: 1000, height: 700 });
  await openWindow(app, {}, core);
  const tab = (id: string) => app.locator(`.tab[data-tab="${id}"]`);
  await expect(tab(claude.id).locator('.tdot')).toHaveCount(1);
  await expect(tab(claude.id).locator('.agent-logo.claude')).toBeVisible();
  await expect(tab(ids[0]).locator('.tdot')).toHaveCount(1);
  await expect(tab(ids[0]).locator('.ticon svg')).toHaveCount(1);
  const strip = app.locator('.tabs').first();
  const widths = await strip.locator('.tabw:has(> .tab[aria-selected="false"])').evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().width)));
  expect(Math.min(...widths)).toBeGreaterThanOrEqual(112);
  expect(Math.max(...widths)).toBeLessThanOrEqual(200);
  expect(await strip.evaluate((e) => e.scrollWidth > e.clientWidth + 1)).toBe(true);
  await app.locator('.zh').first().screenshot({ path: '../.scratch/shots/tabs-agent-marks.png' });
});

test('chat_column_reserves_no_needs_you_tray: another session’s ask shows on its head; the open chat’s own ask keeps its card', async ({ app, core }) => {
  const project = core.project('demo');
  const a = core.agent(project, 'alpha', 'never-created');
  const b = core.agent(project, 'beta', 'never-created');
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  await expect(app.locator('#composer')).toBeVisible();
  await expect(app.locator('#waiting-strip, [data-needs-you-tray]')).toHaveCount(0);
  await expect(app.getByText('Nothing needs you')).toHaveCount(0);

  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), text: 'Run lint?', actionable: true }];
  state.push();
  await expect(bar(app, 'demo', 'need')).toBeVisible();
  await expect(app.locator('#waiting-strip, [data-needs-you-tray]')).toHaveCount(0);
  await expect(app.locator('.composer .deccard.docked')).toHaveCount(0);

  state.items[a.id] = [{ ...item(a.id, 'permission', ['hook']), text: 'Edit src/main.ts?', actionable: true }];
  state.push();
  await expect(app.locator('.composer .deccard.docked')).toBeVisible();
  await expect(app.locator('.composer .deccard.docked')).toContainText('Edit src/main.ts?');
});

test('placed_needs_you_tray_stays: a layout that names the tray still draws it above the composer', async ({ app, core }) => {
  stripAbove(core);
  core.agent(core.project('demo'), 'alpha', 'never-created');
  await openWindow(app, {}, core);
  await expect(app.locator('.sview #waiting-strip[data-needs-you-tray]')).toHaveCount(1);
  await expect(app.locator('#composer')).toBeVisible();
});

test('project_menu_has_project_actions_only: no item of the focused session on a project head', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app, {}, core);
  await grp(app, 'demo').locator('> .row.head > button.n').click({ button: 'right' });
  const menu = app.getByRole('menu', { name: 'Actions' });
  const ids = await menu.getByRole('menuitem').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.command));
  for (const id of ['session.stop', 'session.close', 'tab.rename', 'focus.terminal', 'diff.open']) expect(ids).not.toContain(id);
  for (const id of ['session.new', 'worktree.create', 'worktree.tidy', 'tree.clear-finished', 'project.pin', 'path.copy', 'project.rename', 'project.remove']) expect(ids).toContain(id);
});

test('done_icon_says_done: the green count carries its word in its name; the head shows the icon and the number', async ({ app, core }) => {
  const project = core.project('demo');
  core.shell(project, 'keep');
  await ended(core, project, 'one', 'two');
  await openWindow(app, {}, core);
  await expect(bar(app, 'demo', 'done')).toHaveText('2');
  await expect(bar(app, 'demo', 'done')).toHaveAccessibleName('Done: 2');
});

test('settings_search_finds_hands_reach_and_accessibility', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  // The macOS permissions page exists in the app only: a stand-in for the app's own bridge.
  await app.addInitScript(() => {
    (window as unknown as { __TAURI_INTERNALS__: unknown }).__TAURI_INTERNALS__ = {
      invoke: (cmd: string) => Promise.resolve(cmd === 'permission_status' ? { full_disk: true, volumes: 'granted' } : null),
      transformCallback: () => 0,
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
    };
  });
  await openWindow(app, {}, core);
  await openSettings(app);
  const box = app.getByRole('searchbox', { name: 'Search settings' });
  await box.fill('Reach');
  await expect(app.locator('.smatches .smatch').first()).toHaveText('Reach clamp · Permissions & Approvals');
  await box.fill('Hands');
  await expect(app.locator('.smatches .smatch').first()).toHaveText('Mac apps · Permissions & Approvals');
  await expect(app.locator('#snav-permissions')).toBeVisible();
  // The result opens its page with the control focused.
  await app.locator('.smatches .smatch').first().click();
  await expect(app.locator('#snav-approvals')).toHaveAttribute('aria-current', 'page');
  await expect.poll(() => app.evaluate(() => !!document.activeElement?.closest('#h-mac-apps, section:has(#h-mac-apps)') || !!document.activeElement?.matches('[data-setting="macApps"]'))).toBe(true);
  await box.fill('Accessibility');
  await expect(app.locator('#snav-permissions')).toBeVisible();
});
