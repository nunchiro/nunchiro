// Ticket 388, then the head bars (HeadBars.tsx): project and group heads count their sessions in four bars (working, needs
// you, failed, done; 1 is a bare bar, 2 or more add the number), no count pills; one item opens at once, two or more open a
// list, longest waiting first; "]" / "[" walk the urgent queue.
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { seed } from './tree-seed';

// The tree is a pure view of the snapshot: patch each session's attention by label (as tree-rows.spec does).
type Patch = { failed?: boolean; waiting?: boolean; stale?: boolean; working?: boolean; limited?: boolean; state?: string; at?: number };
async function patchSnapshots(app: Page) {
  const patches = new Map<string, Patch>();
  let last = '';
  const sockets: { send(m: string): void }[] = [];
  const apply = (raw: string) => {
    const msg = JSON.parse(raw);
    for (const s of msg.sessions ?? []) {
      const p = patches.get(s.label);
      if (!p) continue;
      Object.assign(s.attention, { working: !!p.working, stale: !!p.stale, failed: !!p.failed, waiting: !!p.waiting, last_activity: p.at ?? Date.now() - 600_000 });
      if (p.state) s.state = p.state;
      if (p.limited) s.limit = { resets: '15:00', until: Math.floor(Date.now() / 1000) + 3600 }; // ticket 372's field
      if (p.waiting) s.pending = [{ id: `d-${s.label}`, session_id: s.id, scope: s.project, kind: 'question', text: `Run ${s.label}?`, choices: ['1. red', '2. blue'].map((label, i) => ({ label, keys: [String(i + 1)], changes_settings: false })), observed_at: p.at ?? Date.now() - 180_000, actionable: true }];
    }
    return JSON.stringify(msg);
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    sockets.push(ws);
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => ws.send(typeof m === 'string' && JSON.parse(m).event === 'snapshot' ? apply((last = m)) : m));
  });
  return {
    set(label: string, p: Patch) {
      patches.set(label, p);
      if (last) for (const ws of sockets) ws.send(apply(last));
    },
  };
}

/** Each bar of a head: its tone and the number beside it ('' for a bare bar). */
const strip = (head: Locator) =>
  head.locator(':scope > .hbars > .hb').evaluateAll((els) => els.map((e) => ({ tone: (e as HTMLElement).dataset.tone, n: e.querySelector('.hbn')?.textContent ?? '' })));
const shells = (core: Core, project: string, ...labels: string[]) => Object.fromEntries(labels.map((l) => [l, core.shell(project, l).id as string]));
const ago = (ms: number) => Date.now() - ms;

test('strip_bar_rule: idle sessions draw no bar; one failed is a bare red bar, two are a red bar and 2', async ({ app, core }) => {
  const p = core.project('quiet');
  shells(core, p, 'a', 'b', 'c');
  const q = core.project('broke');
  shells(core, q, 'x', 'y');
  const r = core.project('one');
  shells(core, r, 'z');
  const patch = await patchSnapshots(app);
  await openWindow(app);
  patch.set('x', { failed: true });
  patch.set('y', { failed: true });
  patch.set('z', { failed: true });
  const broke = app.locator('.grp[data-project="broke"] > .row.head');
  await expect.poll(() => strip(broke)).toEqual([{ tone: 'fail', n: '2' }]);
  expect(await strip(app.locator('.grp[data-project="one"] > .row.head'))).toEqual([{ tone: 'fail', n: '' }]);
  expect(await strip(app.locator('.grp[data-project="quiet"] > .row.head'))).toEqual([]);
  // No round count badge anywhere in the tree (rule 1).
  await expect(app.locator('.tree .pill')).toHaveCount(0);
});

test('strip_group_head_counts_sessions: a group head counts every session of its projects, in the order blue, orange, red, green', async ({ app, core }) => {
  const p = core.project('one');
  const o = core.project('two');
  shells(core, p, 'w1', 'f1', 'i1');
  shells(core, o, 'w2', 'i2', 'i3');
  seed(core, { op: 'group_create', name: 'Web', project: p }, { op: 'project_move', project: o, group: 'Web' });
  const patch = await patchSnapshots(app);
  await openWindow(app);
  patch.set('w1', { waiting: true });
  patch.set('w2', { waiting: true });
  patch.set('f1', { failed: true });
  const head = app.locator('.pgrp[data-group="Web"] > .row.ghead');
  await expect.poll(() => strip(head)).toEqual([
    { tone: 'need', n: '2' },
    { tone: 'fail', n: '' },
  ]);
  await expect(head.locator('.pill')).toHaveCount(0);
});

test('strip_click_opens_longest_waiting: the orange bar lists the waiting sessions, the one that waited longest first', async ({ app, core }) => {
  const p = core.project('repo');
  const ids = shells(core, p, 'newer', 'older', 'idle');
  const patch = await patchSnapshots(app);
  await openWindow(app);
  patch.set('newer', { waiting: true, at: ago(60_000) });
  patch.set('older', { waiting: true, at: ago(900_000) });
  const head = app.locator('.grp[data-project="repo"] > .row.head');
  const orange = head.locator('.hb[data-tone="need"]');
  await expect(orange).toHaveAttribute('data-n', '2');
  const list = app.getByRole('dialog', { name: /needs you/i }).locator('.hpop-row');
  await orange.click();
  await expect(list).toHaveCount(2);
  await expect(list.first()).toHaveAttribute('data-row', ids.older);
  await list.first().click();
  await expect(app.locator(`.tab[data-tab="${ids.older}"]`)).toHaveAttribute('aria-selected', 'true');
  await orange.click();
  await list.nth(1).click();
  await expect(app.locator(`.tab[data-tab="${ids.newer}"]`)).toHaveAttribute('aria-selected', 'true');
});

test('strip_click_unfolds_only_the_path: a lone bar on a folded group opens its group and project, and they fold back after', async ({ app, core }) => {
  const p = core.project('inner');
  const ids = shells(core, p, 'i1');
  seed(core, { op: 'group_create', name: 'G', project: p }, { op: 'fold', key: 'group:G', folded: true });
  const patch = await patchSnapshots(app);
  await openWindow(app);
  patch.set('i1', { failed: true });
  const group = app.locator('.pgrp[data-group="G"]');
  await expect(group.getByRole('button', { name: 'Expand group G' })).toBeVisible();
  await group.locator('.row.ghead .hb[data-tone="fail"]').click();
  await expect(group.getByRole('button', { name: 'Collapse group G' })).toBeVisible();
  await expect(app.locator(`.tab[data-tab="${ids.i1}"]`)).toHaveAttribute('aria-selected', 'true');
  // A click on the chevron the app opened folds it back; the stored fold never changed.
  await group.getByRole('button', { name: 'Collapse group G' }).click();
  await expect(group.getByRole('button', { name: 'Expand group G' })).toBeVisible();
});

test('strip_bracket_walks_queue: "]" walks your turn (longest first) then failed, wraps; "[" goes back', async ({ app, core }) => {
  const p = core.project('repo');
  const ids = shells(core, p, 'ask-new', 'ask-old', 'broke', 'calm');
  const patch = await patchSnapshots(app);
  await openWindow(app);
  patch.set('ask-new', { waiting: true, at: ago(60_000) });
  patch.set('ask-old', { waiting: true, at: ago(900_000) });
  patch.set('broke', { failed: true });
  const head = app.locator('.grp[data-project="repo"] > .row.head');
  await expect(head.locator('.hb[data-tone="fail"]')).toHaveCount(1);
  await head.locator('button.n').focus();
  const focused = () => app.evaluate(() => (document.activeElement as HTMLElement | null)?.dataset.menuSession ?? '');
  await app.keyboard.press(']');
  await expect.poll(focused).toBe(ids['ask-old']);
  await app.keyboard.press(']');
  await expect.poll(focused).toBe(ids['ask-new']);
  await app.keyboard.press(']');
  await expect.poll(focused).toBe(ids.broke);
  await app.keyboard.press(']');
  await expect.poll(focused).toBe(ids['ask-old']);
  await app.keyboard.press('[');
  await expect.poll(focused).toBe(ids.broke);
  // The keys are not the tree's inside a menu or dialog drawn in the tree (a row's "choose" menu: its keydown bubbles to the tree).
  await app.locator(`.q[data-line="${ids['ask-new']}"] [data-act="choose"]`).click();
  await app.getByRole('menuitem').first().focus();
  await app.keyboard.press(']');
  expect(await app.evaluate(() => !!document.activeElement?.closest('[role="menu"]'))).toBe(true);
});

test('strip_limited_tone: a usage-limited session counts in the orange bar (it needs you), and is not in the "]" queue', async ({ app, core }) => {
  const p = core.project('repo');
  const ids = shells(core, p, 'ask', 'lim', 'old', 'calm');
  const patch = await patchSnapshots(app);
  await openWindow(app);
  patch.set('ask', { waiting: true });
  patch.set('lim', { limited: true });
  patch.set('old', { stale: true });
  const head = app.locator('.grp[data-project="repo"] > .row.head');
  await expect.poll(() => strip(head)).toEqual([{ tone: 'need', n: '2' }]);
  await expect(head.locator('.hb[data-tone="need"]')).toHaveAccessibleName('Needs you: 2');
  await head.locator('button.n').focus();
  const focused = () => app.evaluate(() => (document.activeElement as HTMLElement | null)?.dataset.menuSession ?? '');
  await app.keyboard.press(']');
  await expect.poll(focused).toBe(ids.ask);
  await app.keyboard.press(']'); // the queue is only "ask": the limited session is never a step
  await expect.poll(focused).toBe(ids.ask);
});

test('strip_failed_row_outside_done: a failed main-folder session keeps its own row while the finished ones leave, and its red bar reveals and marks it', async ({ app, core }) => {
  // Real-app 11-10 defect 4: "Login: gh" (agent failed) sat inside "3 done", so its bar opened the tab but showed no row.
  const p = core.project('login');
  const ids = shells(core, p, 'gh', 'd1', 'd2', 'd3');
  const patch = await patchSnapshots(app);
  await openWindow(app);
  patch.set('gh', { state: 'exited', failed: true });
  for (const l of ['d1', 'd2', 'd3']) patch.set(l, { state: 'exited' });
  const grp = app.locator('.grp[data-project="login"]');
  const row = grp.locator(`button.row.wt2[data-menu-session="${ids.gh}"]`);
  // Ticket 1022: the three finished ones are "just finished" rows (the failed one is not one of them).
  await expect(grp.locator('.row.wt2.just')).toHaveCount(3);
  await expect(grp.locator(`.row.wt2.just[data-just="${ids.gh}"]`)).toHaveCount(0);
  await expect(row).toBeVisible();
  // Folded, the red bar opens the path to the row and marks it.
  await grp.locator('> .row.head .chev').click();
  await expect(row).toBeHidden();
  await grp.locator('> .row.head .hb[data-tone="fail"]').click();
  await expect(row).toBeVisible();
  await expect(row).toHaveAttribute('data-pulse', 'r');
  await expect(app.locator(`.tab[data-tab="${ids.gh}"]`)).toHaveAttribute('aria-selected', 'true');
});

// Ticket 991 A7: grey counts live idle sessions and (ticket 462) finished ones whose row still shows; the words say which.
test('strip_grey_words_split_idle_and_finished_A7', async () => {
  const { word } = await import('../src/tree/strip');
  const { makeT } = await import('./i18n-tables');
  const s = (id: string, rest?: true) => ({ id, rest }) as unknown as Parameters<typeof word>[2][number];
  for (const lang of ['en', 'ko'] as const) {
    const t = makeT(lang, lang) as Parameters<typeof word>[0];
    expect(word(t, 'g', [s('a'), s('b'), s('c', true)])).toBe(lang === 'en' ? '2 idle, 1 finished' : '쉬는 중 2, 끝남 1');
    expect(word(t, 'g', [s('c', true)])).toBe(lang === 'en' ? '1 finished' : '끝남 1');
    expect(word(t, 'g', [s('a')])).toBe(lang === 'en' ? '1 idle' : '쉬는 중 1');
  }
  // Eighth look (C): Spanish read "1 inactivas"; one session takes the word's form for one, in es, fr and pt.
  for (const [lang, one, two] of [['es', '1 inactiva, 1 terminada', '2 inactivas, 2 terminadas'], ['fr', '1 inactive, 1 terminée', '2 inactives, 2 terminées'], ['pt', '1 inativa, 1 encerrada', 'inativas: 2, encerradas: 2']] as const) {
    const t = makeT(lang, lang) as Parameters<typeof word>[0];
    expect(word(t, 'g', [s('a'), s('c', true)])).toBe(one);
    expect(word(t, 'g', [s('a'), s('b'), s('c', true), s('d', true)])).toBe(two);
  }
});
