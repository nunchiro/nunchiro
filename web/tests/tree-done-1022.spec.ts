// Ticket 1022: finished main-folder sessions leave the tree. A "just finished" row for 10 minutes (a done bar that fades),
// then the head's green Done bar (HeadBars.tsx), whose popover lists them newest first, and one History widget.
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, REPO, test } from './fixtures';
import { append, rec, test as chatTest } from './fixtures/chat/harness';
import { patchSnapshots } from './tree-mock-states';
import { seed } from './tree-seed';
import { repo, worktree } from './visual/compare';
import { ended, snap } from './tree-done-seed';

const SHOTS = path.join(REPO, '.scratch/shots');
const head = (app: Page, name: string) => app.locator(`.grp[data-project="${name}"] > .row.head`);
const narrow = (app: Page) => app.locator('.sbar.l').evaluate((e) => void ((e as HTMLElement).style.width = '300px'));

/** The head's green Done bar. */
const doneBar = (app: Page, name: string) => head(app, name).locator(':scope > .hbars > .hb[data-tone="done"]');
/** The Done popover of a project, by its count. */
const donePop = (app: Page, name: string, n: number) => app.getByRole('dialog', { name: `${name} · Done: ${n}` });

test('done_bar_counts_finished: finished sessions leave the tree for the green bar; the other bars are unchanged, dark and light', async ({ app, core }) => {
  const dir = core.project('demo');
  for (const l of ['ask-1', 'failed-1', 'cl1', 'rest-1']) core.wtShell(dir, l);
  await ended(core, dir, 'fix-login', 'docs-cli', 'bench-1');
  const set = await patchSnapshots(app);
  set({ 'ask-1': { waiting: true }, 'failed-1': { failed: true } });
  for (const scheme of ['dark', 'light'] as const) {
    await app.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
    await openWindow(app);
    await narrow(app);
    await app.mouse.move(900, 600);
    const h = head(app, 'demo');
    await expect(doneBar(app, 'demo')).toHaveAttribute('data-n', '3');
    await expect(doneBar(app, 'demo').locator('.hbn')).toHaveText('3');
    await expect(app.locator('.tree .row.wt2', { hasText: 'fix-login' })).toHaveCount(0);
    await expect(app.locator('.tree .row.done:not(.wt2)')).toHaveCount(0); // no "N done" fold
    // Finished sessions add only the green bar: the order is blue, orange, red, green.
    expect(await h.locator(':scope > .hbars > .hb').evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.tone))).toEqual(['need', 'fail', 'done']);
    await app.locator('.sbar.l').screenshot({ path: path.join(SHOTS, `1022-tree-${scheme}.png`) });
  }
});

test('hollow_bars_rule_and_group_sum: one is a bare bar, two a bar and 2; a group head sums its projects', async ({ app, core }) => {
  const a = core.project('alpha');
  const b = core.project('beta');
  core.shell(a, 'a-live');
  core.shell(b, 'b-live');
  await ended(core, a, 'a-d1');
  await ended(core, b, 'b-d1', 'b-d2');
  seed(core, { op: 'group_create', name: 'Trading', project: a }, { op: 'project_move', project: b, group: 'Trading' });
  await openWindow(app);
  await expect(doneBar(app, 'alpha')).toHaveAttribute('data-n', '1');
  await expect(doneBar(app, 'alpha').locator('.hbn')).toHaveCount(0); // 1 is a bare bar
  await expect(doneBar(app, 'beta').locator('.hbn')).toHaveText('2');
  await expect(doneBar(app, 'beta')).toHaveAccessibleName('Done: 2');
  await expect(app.locator('.pgrp[data-group="Trading"] > .row.ghead > .hbars > .hb[data-tone="done"]')).toHaveAttribute('data-n', '3');
});

test('today_only_in_bars_and_popover: a session that ended yesterday is in History, not in the count or the popover', async ({ app, core }) => {
  const dir = core.project('demo');
  core.shell(dir, 'keep');
  await ended(core, dir, 'today-1', 'old-1');
  const set = await patchSnapshots(app);
  const yesterday = new Date(new Date().setHours(0, 0, 0, 0) - 3 * 3600_000).getTime(); // 21:00 yesterday
  set({ 'old-1': { at: yesterday } });
  await openWindow(app);
  const bars = doneBar(app, 'demo');
  await expect(bars).toHaveAttribute('data-n', '1');
  await bars.click(); // Done always opens its popover
  const pop = donePop(app, 'demo', 1);
  await expect(pop.locator('.hpop-row')).toHaveCount(1);
  await expect(pop.locator('.hpop-row')).toContainText('today-1');
  // The popover's row has its time, as its History row does.
  await expect(pop.locator('.hpop-row .rslot-t')).not.toHaveText('');
  // Ticket 1025: Esc closes the popover and focus goes back to the bars.
  await app.keyboard.press('Escape');
  await expect(pop).toHaveCount(0);
  await expect(bars).toBeFocused();
  await bars.click();
  await pop.getByRole('button', { name: /View all in History/ }).click();
  const hist = app.locator('[data-history-view]');
  const day = (label: string) => hist.locator('section', { has: app.locator('.histv-day b', { hasText: new RegExp(`^${label}$`) }) });
  await expect(day('Today').locator('[data-history]')).toHaveText([/today-1/]);
  // Ticket 1025: a row says when its run started and how long it ran (a shell that ended at once: under a minute).
  await expect(day('Today').locator('[data-history] .hr-st')).toHaveText(/^\d{1,2}:\d{2}( [AP]M)?$/);
  await expect(day('Today').locator('[data-history] .hr-len')).toHaveText('<1m'); // lane w59: History's short length
  await expect(day('Yesterday').locator('[data-history]')).toHaveText([/old-1/]);
  await expect(hist.getByText('Earlier', { exact: true })).toHaveCount(0);
});

test('settled_running_session_in_history: a session moved to done while it runs is in History, and the bars, popover and History agree', async ({ app, core }) => {
  const dir = core.project('demo');
  core.shell(dir, 'keep');
  const calm = core.wtShell(dir, 'calm');
  await ended(core, dir, 'gone-1');
  await openWindow(app);
  const row = app.locator(`.tree button.row.wt2[data-menu-session="${calm.id}"]`);
  await expect(app.locator('[data-wt]')).toBeVisible(); // the row's worktree menu needs the worktree list read
  await row.click({ button: 'right' });
  await app.getByRole('menu', { name: 'Actions' }).getByRole('menuitem', { name: 'Move to done' }).click();
  await expect(row).toHaveCount(0);
  expect(snap(core).find((s) => s.id === calm.id)?.state).toBe('running'); // still running: only the tree let go of it
  const bars = doneBar(app, 'demo');
  await expect(bars).toHaveAttribute('data-n', '2');
  await bars.click();
  const pop = donePop(app, 'demo', 2);
  await expect(pop.locator('.hpop-row')).toHaveCount(2);
  await pop.getByRole('button', { name: /View all in History/ }).click();
  const hist = app.locator('[data-history-view]');
  await expect(hist.locator('[data-history]')).toHaveCount(2);
  await expect(hist.locator(`[data-history="${calm.id}"]`)).toBeVisible();
});

test('history_rows_keep_the_row_menu: an ended shell is closed from History; a popover item has the same menu', async ({ app, core }) => {
  const dir = core.project('demo');
  core.shell(dir, 'keep');
  await ended(core, dir, 'old-sh');
  const id = snap(core).find((s) => s.label === 'old-sh')!.id;
  await openWindow(app);
  const menu = app.getByRole('menu', { name: 'Actions' });
  await doneBar(app, 'demo').click();
  await donePop(app, 'demo', 1).locator(`.hpop-row[data-row="${id}"]`).click({ button: 'right' });
  await expect(menu.getByRole('menuitem', { name: 'Restart session' })).not.toHaveAttribute('aria-disabled', 'true');
  await app.keyboard.press('Escape');
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'History', exact: true }).click();
  const row = app.locator(`[data-history-view] [data-history="${id}"]`);
  await row.click({ button: 'right' });
  await menu.getByRole('menuitem', { name: 'Close session' }).click();
  await expect.poll(() => snap(core).find((s) => s.id === id)?.state ?? 'gone').not.toBe('exited');
});

test('just_finished_row_for_ten_minutes: a session that ends stays as a fading row for 10 minutes, then counts in the bars', async ({ app, core }) => {
  const dir = core.project('demo');
  for (const l of ['keep', 'quick', 'boom', 'asks']) core.wtShell(dir, l);
  const set = await patchSnapshots(app);
  await app.clock.install();
  await openWindow(app);
  const grp = app.locator('.grp[data-project="demo"]');
  await expect(grp.locator('.row.wt2', { hasText: 'quick' })).toBeVisible();
  set({ quick: { exited: true }, boom: { failed: true, exited: true }, asks: { waiting: true } });
  const just = grp.locator('.row.wt2.just', { hasText: 'quick' });
  await expect(just).toBeVisible();
  await expect(just).toHaveAttribute('aria-label', /^quick, Just finished · /);
  const fade = () => just.evaluate((e) => Number(getComputedStyle(e, '::before').opacity)); // the done bar fades
  expect(await fade()).toBeCloseTo(0.85, 1);
  await app.locator('.sbar.l').screenshot({ path: path.join(SHOTS, '1022-tree-just.png') });
  // A just-finished row is not counted until it leaves.
  await expect(doneBar(app, 'demo')).toHaveCount(0);
  // Failed and your-turn sessions are not finished: they keep their rows.
  await expect(grp.locator('.row.wt2:not(.just)', { hasText: 'boom' })).toBeVisible();
  await expect(grp.locator('.row.wt2:not(.just)', { hasText: 'asks' })).toBeVisible();
  await app.clock.fastForward('09:00');
  await expect(just).toHaveAttribute('aria-label', 'quick, Just finished · 9 min');
  expect(await fade()).toBeLessThan(0.4);
  await app.clock.fastForward('01:01');
  await expect(just).toHaveCount(0);
  await expect(doneBar(app, 'demo')).toHaveAttribute('data-n', '1');
});

// Owner 11-21 (lane w43-tree): a resumable session (an agent whose run ended with the core at an app quit or a reboot) kept
// its row for ever. It is finished like the others; one with a question waiting keeps its row.
test('resumable_session_leaves_the_tree: a resumable session fades for 10 minutes, then is in the bars and History; one from before the window opened has no row', async ({ app, core }) => {
  const dir = core.project('demo');
  for (const l of ['keep', 'res-now', 'res-asks', 'res-old', 'res-yday']) core.wtShell(dir, l);
  const set = await patchSnapshots(app);
  await app.clock.install();
  await openWindow(app);
  const grp = app.locator('.grp[data-project="demo"]');
  const row = (name: string) => grp.locator('.row.wt2', { hasText: name });
  await expect(row('res-now')).toBeVisible();
  const today = Date.now();
  set({ 'res-now': { resumable: true, at: today }, 'res-asks': { resumable: true, waiting: true, at: today } });
  await expect(grp.locator('.row.wt2.just', { hasText: 'res-now' })).toBeVisible();
  await expect(grp.locator('.row.wt2:not(.just)', { hasText: 'res-asks' })).toBeVisible(); // your turn: stays as today
  await expect(grp.locator('.row.wt2:not(.just)', { hasText: 'res-old' })).toBeVisible(); // running: untouched
  await app.clock.fastForward('10:01');
  await expect(row('res-now')).toHaveCount(0);
  await expect(doneBar(app, 'demo')).toHaveAttribute('data-n', '1');
  // The window opens on sessions that were resumable already (the owner's case after a reboot): no row at all.
  const yesterday = new Date(new Date(today).setHours(0, 0, 0, 0) - 3 * 3600_000).getTime();
  set({ 'res-now': { resumable: true, at: today }, 'res-asks': { resumable: true, waiting: true, at: today }, 'res-old': { resumable: true, at: today }, 'res-yday': { resumable: true, at: yesterday } });
  await app.reload();
  await expect(row('keep')).toBeVisible();
  await expect(row('res-asks')).toBeVisible();
  for (const name of ['res-now', 'res-old', 'res-yday']) await expect(row(name)).toHaveCount(0);
  await expect(doneBar(app, 'demo')).toHaveAttribute('data-n', '2'); // yesterday's is not counted
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'History', exact: true }).click();
  const hist = app.locator('[data-history-view]');
  const day = (label: string) => hist.locator('section', { has: app.locator('.histv-day b', { hasText: new RegExp(`^${label}$`) }) });
  await expect(day('Today').locator('[data-history]')).toHaveCount(2);
  await expect(day('Yesterday').locator('[data-history]')).toHaveText([/res-yday/]);
  await expect(hist.locator('[data-history]')).toHaveCount(3); // not the running one, not the one that asks
  await expect(day('Yesterday').locator('[data-history] .hr-acts button[aria-label="Continue"]')).toHaveCount(1); // shown on hover
});

// Ticket 1025 (look v26 a): the head's bars keep their place under a hovered head, and a finished session's tab and header
// dot are the done ring, not the purple done dot.
test('polish_1025: the bars hold still when the tools of the head show; the tab and header dot of a finished session are the done ring', async ({ app, core }) => {
  const dir = core.project('demo');
  core.shell(dir, 'keep');
  await ended(core, dir, 'gone-1');
  const id = snap(core).find((s) => s.label === 'gone-1')!.id;
  await openWindow(app);
  await narrow(app);
  await app.mouse.move(900, 600);
  const h = head(app, 'demo');
  const boxes = () => h.evaluate((e) => [...e.querySelectorAll(':scope > .hbars > .hb')].map((b) => [b.getBoundingClientRect().left, b.getBoundingClientRect().right]));
  const rest = await boxes();
  await h.hover();
  await expect(h.locator('.padd').first()).toBeVisible();
  expect(await boxes()).toEqual(rest);
  await doneBar(app, 'demo').click();
  await donePop(app, 'demo', 1).locator(`.hpop-row[data-row="${id}"]`).click();
  const look = (q: string) => app.locator(q).evaluate((e) => [e.getAttribute('data-s'), getComputedStyle(e).width, getComputedStyle(e).height, getComputedStyle(e).boxShadow]);
  // Design book: one look for done, the 8 px ring in --light-done, on the tab and the header.
  const ring = await app.evaluate(() => { const d = document.createElement('i'); d.style.boxShadow = 'inset 0 0 0 1.5px var(--light-done)'; document.body.append(d); const c = getComputedStyle(d).boxShadow; d.remove(); return c; });
  const bar = ['done', '8px', '8px', ring];
  await expect.poll(() => look(`.tab[data-tab="${id}"] .tdot`)).toEqual(bar);
  expect(await look('.shead > .st')).toEqual(bar);
});

chatTest('popover_and_history_widget: the green bar lists the finished sessions; History groups, filters and searches', async ({ page, chatCore }) => {
  const talker = chatCore.chat('talker', true, false, 'demo');
  append(talker.file, rec.user('fix the login'), rec.assistant('Login redirect fixed, 12 tests pass.\nSecond line stays out.'));
  const quiet = chatCore.chat('quiet', false, false, 'demo'); // no transcript: its label is its line
  const live = chatCore.chat('live', true, false, 'demo');
  // One closed (the core stamps closed_at), one whose agent quit (its shell stays running): both finished.
  chatCore.cli('session', 'close', talker.id);
  chatCore.cli('session', 'send-text', quiet.id, 'EXIT\r');
  await expect.poll(() => snap(chatCore).filter((x) => (x.id === talker.id && x.state === 'closed') || (x.id === quiet.id && x.agent_ended)).length).toBe(2);
  // Pin to midday so fast-forwarding 11 minutes never crosses local midnight and flips isToday() to false.
  const noon = new Date().setHours(12, 0, 0, 0);
  const endedAt = noon - 11 * 60_000;
  const set = await patchSnapshots(page);
  set({ talker: { at: endedAt }, quiet: { at: endedAt } });
  for (const [w, h] of [[1440, 900], [1000, 760]] as const)
    for (const scheme of ['dark', 'light'] as const) {
      await page.setViewportSize({ width: w, height: h });
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: 'reduce' });
      await page.clock.install({ time: endedAt });
      await openWindow(page, {}, chatCore);
      await page.clock.fastForward('11:00'); // the closed one has its end time: past its 10 minutes in the tree
      await narrow(page);
      const bars = doneBar(page, 'demo');
      await expect(bars).toHaveAttribute('data-n', '2');
      await bars.click();
      const pop = donePop(page, 'demo', 2);
      // Level 1 rows, newest first, each with its [time] [mark] slot; the last answer is in History.
      await expect(pop.locator('.hpop-row')).toHaveCount(2);
      await expect(pop.locator(`.hpop-row[data-row="${talker.id}"] .rslot`)).toHaveAttribute('data-mark', /^(done|old)$/);
      // The popover stays inside the window.
      const box = (await pop.boundingBox())!;
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(w);
      if (w === 1440) await page.screenshot({ path: path.join(SHOTS, `1022-popover-${scheme}.png`), clip: { x: 0, y: 0, width: 520, height: 360 } });
      await pop.getByRole('button', { name: /View all in History/ }).click();
      await expect(pop).toHaveCount(0);
      const hist = page.locator('[data-history-view]');
      await expect(hist).toBeVisible();
      await expect(hist.getByRole('combobox', { name: 'Project' }).locator('option:checked')).toHaveText('demo'); // lane w59: the project list, not a chip
      await expect(hist.locator('.histv-day b').first()).toHaveText('Today');
      await expect(hist.locator('[data-history]')).toHaveCount(2); // the live one is not in History
      await expect(hist.locator(`[data-history="${live.id}"]`)).toHaveCount(0);
      await expect(hist.locator(`[data-history="${talker.id}"] .hr-sum`)).toHaveText('Login redirect fixed, 12 tests pass.');
      // Search: a name matches at once, conversation text through the core's scan.
      const q = hist.getByRole('searchbox', { name: /^Search name, branch, conversation/ });
      await q.fill('quiet');
      await expect(hist.locator('[data-history]')).toHaveCount(1);
      await q.fill('redirect');
      await expect(hist.locator(`[data-history="${talker.id}"]`)).toBeVisible();
      await expect(hist.locator('[data-history]')).toHaveCount(1);
      await q.fill('');
      // Stopped or failed: the closed one (stopped, grey) stays; the one whose agent quit on its own goes.
      await hist.getByRole('button', { name: 'Stopped or failed' }).click();
      await expect(hist.locator('[data-history]')).toHaveCount(1);
      await expect(hist.locator(`[data-history="${talker.id}"]`)).toBeVisible();
      await expect(hist.locator(`[data-history="${talker.id}"]`)).toHaveAttribute('data-end', 'stop'); // stopped is grey, not red (ticket 1029: the stop mark)
      await hist.getByRole('button', { name: 'Stopped or failed' }).click();
      await hist.locator(`[data-history="${talker.id}"]`).hover();
      if (w === 1440) await page.locator('.sbar[data-widget="history"]').screenshot({ path: path.join(SHOTS, `1022-history-${scheme}.png`) });
      // View conversation opens its read-only tab, with Resume.
      await hist.locator(`[data-history="${talker.id}"]`).getByRole('button', { name: 'View conversation' }).click();
      await expect(page.locator(`.tab[data-tab="${talker.id}"]`)).toHaveAttribute('aria-selected', 'true');
      // Back to the side, closed, for the next round.
      await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'History', exact: true }).click();
      await expect(hist).toHaveCount(0);
      await page.keyboard.press('Meta+KeyW'); // the read-only tab goes, so the next round opens as this one did
      await expect(page.locator(`.tab[data-tab="${talker.id}"]`)).toHaveCount(0);
    }
});

chatTest('history_wide_tab_and_continue: History opens as a wide tab; Continue resumes the conversation', async ({ page, chatCore }) => {
  const talker = chatCore.chat('talker', true, false, 'demo');
  append(talker.file, rec.user('go'), rec.assistant('Done here.'));
  chatCore.chat('live', true, false, 'demo');
  chatCore.cli('session', 'close', talker.id);
  await expect.poll(() => snap(chatCore).find((x) => x.id === talker.id)?.state).toBe('closed');
  await openWindow(page, {}, chatCore);
  await page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'History', exact: true }).click();
  const hist = page.locator('[data-history-view]');
  await hist.getByRole('button', { name: 'Open as a tab' }).click();
  await expect(page.getByRole('tab', { name: 'History', exact: true })).toHaveAttribute('aria-selected', 'true');
  await expect(page.locator('[data-history-view][data-where="tab"]')).toBeVisible();
  await page.locator(`[data-history="${talker.id}"] .hr-go`).focus();
  await page.locator(`[data-history="${talker.id}"]`).getByRole('button', { name: 'Continue' }).click();
  await expect.poll(() => snap(chatCore).some((x) => x.label === 'talker' && x.id !== talker.id && x.state === 'running')).toBe(true);
  await page.keyboard.press('Meta+KeyW');
});

test('expanded_project_order: the lead row first (here in a worktree), then worktree rows, no ordinary main-folder row; a merged one is in the green bar', async ({ app, core }) => {
  const p = repo(core, 'demo');
  worktree(core, p, 'wt-lead');
  worktree(core, p, 'wt-live');
  worktree(core, p, 'shipped');
  core.shell(p, 'main-a');
  core.shell(p, 'main-b');
  const shipped = snap(core).find((s) => s.label === 'shipped')!.id;
  // The core's PR chip for "shipped" says merged, so its row goes to the clean-up fold (TREEROWS).
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const asked = new Set<number>();
    ws.onMessage((m) => {
      const r = typeof m === 'string' ? JSON.parse(m) : null;
      if (r?.request?.op === 'pr_chip' && r.request.id === shipped) asked.add(r.id);
      // Owner 11-17: the project's lead (Settings > Team), whose seat is the worktree session "wt-lead".
      if (r?.request?.op === 'team_list') return ws.send(JSON.stringify({ id: r.id, response: { Ok: { teammates: [{ id: 'lead-demo', name: 'Lead', job: 'lead', kind: 'claude', project: p, lead: true }], home: '' } } }));
      server.send(m);
    });
    server.onMessage((raw) => {
      const r = typeof raw === 'string' ? JSON.parse(raw) : null;
      if (r && asked.has(r.id)) return ws.send(JSON.stringify({ id: r.id, response: { Ok: { type: 'pr_chip', chip: { state: 'merged', url: 'https://github.com/acme/app/pull/52', at: null } } } }));
      if (r?.event !== 'snapshot') return ws.send(raw);
      // A waiting worktree row is the most urgent, and still comes after the lead.
      for (const s of r.sessions) if (s.label === 'wt-live') Object.assign(s.attention, { waiting: true });
      for (const s of r.sessions) if (s.label === 'wt-lead') s.teammate = 'lead-demo';
      ws.send(JSON.stringify(r));
    });
  });
  await openWindow(app);
  const grp = app.locator('.grp[data-project="demo"]');
  // The merged worktree left the rows: the green bar counts it and its popover offers Clean 1 merged.
  await expect(doneBar(app, 'demo')).toHaveAttribute('data-n', '1');
  await expect(grp.locator('.cleanup')).toHaveCount(0);
  const order = await grp.evaluate((g) => [...g.querySelectorAll('.row.wt2')].map((e) => (e.textContent!.includes('wt-lead') ? 'lead' : e.closest('[data-wt]') ? 'wt' : 'main')));
  expect(order).toEqual(['lead', 'wt']);
  await doneBar(app, 'demo').click();
  await expect(donePop(app, 'demo', 1).getByRole('button', { name: 'Clean 1 merged' })).toBeVisible();
});
