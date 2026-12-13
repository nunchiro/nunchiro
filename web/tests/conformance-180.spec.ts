// Ticket 180 (finding 34 and 16): approved decisions the real app missed. One test per acceptance item of the brief:
// needs 102 page colour, needs 92 working row and head counts, needs 107 no bar above the composer, needs 109 one Diff.
import type { Page } from '@playwright/test';
import { expect, openWindow, showComposer, test, type Core } from './fixtures';
import { fakes, gitRepo, PERMISSION, proxy, show, asking } from './decision-rows-seed';
const DIFF_OPEN = 'nunchiro:diff.open'; // diff/Diff.tsx (it imports CSS, which the runner cannot load)

// ---- the core cannot hold a session "working" or broken on demand, so the window's socket is proxied and each
// session's attention is patched by label (as in tree-rows.spec.ts; the tree is a pure view of the snapshot).
type Patch = { working?: boolean; failed?: boolean; waiting?: boolean };
async function patchSnapshots(app: Page) {
  const patches = new Map<string, Patch>();
  let last = '';
  const sockets: { send(m: string): void }[] = [];
  const apply = (raw: string) => {
    const msg = JSON.parse(raw);
    for (const s of msg.sessions ?? []) {
      const p = patches.get(s.label);
      if (!p) continue;
      Object.assign(s.attention, { working: !!p.working, stale: false, failed: !!p.failed, waiting: !!p.waiting, last_activity: Date.now() - 600_000 });
      if (p.waiting)
        s.pending = [{ id: `d-${s.label}`, session_id: s.id, scope: s.project, kind: 'permission', text: `Run ${s.label}?`, choices: [], observed_at: Date.now() - 60_000, actionable: true }];
    }
    return JSON.stringify(msg);
  };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    sockets.push(ws);
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m === 'string' && JSON.parse(m).event === 'snapshot') ws.send(apply((last = m)));
      else ws.send(m);
    });
  });
  return {
    set(label: string, p: Patch) {
      patches.set(label, p);
      if (last) for (const ws of sockets) ws.send(apply(last));
    },
  };
}

const bg = (app: Page, sel: string) => app.locator(sel).first().evaluate((e) => getComputedStyle(e).backgroundColor);
// Page and panel: the design book's (book-tokens.css, the Nunchiro themes) and the default themes' (derived).
const RGB = { '#f1f2f0': 'rgb(241, 242, 240)', '#fafaf9': 'rgb(250, 250, 249)', '#fafbf9': 'rgb(250, 251, 249)', '#101114': 'rgb(16, 17, 20)', '#16181c': 'rgb(22, 24, 28)', '#171615': 'rgb(23, 22, 21)', '#1e1c1b': 'rgb(30, 28, 27)' };
const SETTINGS = 'nunchiro.settings.v1';

async function expectPage(app: Page, page: string, panel: string) {
  for (const sel of ['nav.ib.l', 'nav.ib.r']) expect(await bg(app, sel), `${sel} is page`).toBe(page);
  expect(await app.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--page').trim())).toBe(Object.entries(RGB).find(([, v]) => v === page)![0]);
  // Ticket 1041 (mockup polish-1121): the tree sidebar sits on the page tint with its icon bar; the tab strip is a panel.
  expect(await bg(app, 'aside.sbar.l'), 'the tree sidebar is the page').toBe(page);
  expect(await bg(app, 'aside.dock.l'), 'the tree shows the sidebar through').toBe('rgba(0, 0, 0, 0)');
  // Design book (tabs): the strip is the chrome ground; the open tab is the panel, joined to the sheet.
  expect(await bg(app, '.zh'), 'the tab strip is the page').toBe(page);
  expect(await bg(app, '.tabw:has(> .tab[aria-selected="true"])'), 'the open tab is a panel').toBe(panel);
}

test('page_colour_f6f6f4: a fresh store paints Stone Light (#f1f2f0 behind #fafbf9) and Warm Charcoal (#171615 behind #1e1c1b)', async ({ app, core }) => {
  core.shell(core.project('demo'), 'a');
  await app.emulateMedia({ colorScheme: 'light' });
  await openWindow(app);
  await expectPage(app, RGB['#f1f2f0'], RGB['#fafbf9']);
  await app.emulateMedia({ colorScheme: 'dark' });
  await expect(app.locator('html')).toHaveAttribute('data-theme', 'dark');
  await expectPage(app, RGB['#171615'], RGB['#1e1c1b']);
});

test('page_colour_f6f6f4 old store: a store from before the version field, with the bundled picks saved, paints the same', async ({ app, core }) => {
  core.shell(core.project('demo'), 'a');
  const { LIGHT_PICK, DARK_PICK } = await import('../src/themes/nunchiro');
  await app.addInitScript(
    ([k, l, d]) => localStorage.getItem(k) ?? localStorage.setItem(k, JSON.stringify({ themeMode: 'system', themeLight: l, themeDark: d, themeFixed: l, density: 'comfortable' })),
    [SETTINGS, LIGHT_PICK, DARK_PICK] as const,
  );
  await app.emulateMedia({ colorScheme: 'light' });
  await openWindow(app);
  await expectPage(app, RGB['#f1f2f0'], RGB['#fafaf9']);
});

test('page_colour_f6f6f4 user pick kept: a catalog theme the user picked keeps its own colours', async ({ app, core }) => {
  core.shell(core.project('demo'), 'a');
  const { parseGhostty } = await import('../src/themes/ghostty');
  const { THEMES } = await import('../src/themes/catalog/catalog.gen');
  const pick = { id: 'catalog:Catppuccin Latte', name: 'Catppuccin Latte', colors: parseGhostty(THEMES['Catppuccin Latte']) };
  await app.addInitScript(([k, p]) => localStorage.getItem(k) ?? localStorage.setItem(k, JSON.stringify({ themeMode: 'fixed', themeFixed: p })), [SETTINGS, pick] as const);
  await openWindow(app);
  const probe = (c: string) => app.evaluate((v) => { const d = document.createElement('i'); d.style.color = v; document.body.append(d); const r = getComputedStyle(d).color; d.remove(); return r; }, c);
  // Design book (tabs): the open tab is the panel (the theme's background); the strip and the tree sit on the page.
  expect(await bg(app, '.tabw:has(> .tab[aria-selected="true"])')).toBe(await probe(pick.colors.background));
  const page = await app.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--page').trim());
  expect(await bg(app, '.zh')).toBe(await probe(page));
  expect(await bg(app, 'nav.ib.l')).toBe(await probe(page));
  expect(await probe(page)).not.toBe(RGB['#f1f2f0']);
  expect((await app.evaluate((k) => JSON.parse(localStorage.getItem(k)!), SETTINGS)).themeFixed.id).toBe('catalog:Catppuccin Latte');
});

const block = (app: Page, project: string) => app.locator(`.grp[data-project="${project}"]`);
/** Session rows and decision lines of a project, in the order drawn: [kind or 'line', text]. */
const drawn = (app: Page, project: string) =>
  block(app, project)
    .locator(':scope > .sess, :scope > .wtwrap .row.wt2, :scope > .row.wt2, :scope > .sess .row.wt2')
    .evaluateAll((els) => els.map((e) => [(e as HTMLElement).dataset.kind ?? 'line', (e.textContent ?? '').trim()]));

test('tree_working_row_arc: a working main-folder session has a row with the blue arc; working-only project too; waiting first', async ({ app, core }) => {
  const p = core.project('demo');
  core.shell(p, 'busy');
  core.shell(p, 'asks');
  const solo = core.project('solo');
  core.shell(solo, 'alone');
  const patch = await patchSnapshots(app);
  await openWindow(app);
  patch.set('busy', { working: true });
  patch.set('alone', { working: true });
  // Working-only project: its row is there with the arc (repro row 17 drew none).
  const alone = block(app, 'solo').locator('.row.wt2[data-kind="work"]');
  await expect(alone).toHaveCount(1);
  await expect(alone).toContainText('alone');
  // Quiet row grammar: the state is the row's left bar and slot mark; working is the blue one, with no animation.
  await expect(alone).toHaveAttribute('data-mark', 'work');
  // Working + waiting in one project: both rows, the waiting one first.
  patch.set('asks', { waiting: true });
  // RC gap 3 (needs 92, needs 95): the waiting main-folder session has its own hand row.
  await expect.poll(() => drawn(app, 'demo')).toEqual([
    ['hand', expect.stringContaining('asks')],
    ['work', expect.stringContaining('busy')],
  ]);
  // An idle main-folder session still has no row of its own (the head stands for it, V2-CF4).
  patch.set('busy', {});
  await app.mouse.move(900, 600);
  await expect(block(app, 'demo').locator('.row.wt2[data-kind="work"]')).toHaveCount(0);
});

test('tree_head_counts_orange_red: orange your-turn and red broken counts on the head, words only in the tooltip; live under the pointer', async ({ app, core }) => {
  const p = core.project('demo');
  for (const l of ['asks', 'broke', 'busy', 'later']) core.shell(p, l);
  core.shell(core.project('calm'), 'quiet');
  const patch = await patchSnapshots(app);
  await openWindow(app);
  patch.set('asks', { waiting: true });
  patch.set('broke', { failed: true });
  patch.set('busy', { working: true });
  const head = block(app, 'demo').locator('.row.head .r');
  // The counts are the head bars (one per tone; a number only from 2); the words are each bar's name and the head label.
  const strip = block(app, 'demo').locator('.row.head .hbars');
  await expect(strip.locator('.hb[data-tone="need"]')).toHaveAttribute('data-n', '1');
  await expect(strip.locator('.hb[data-tone="fail"]')).toHaveAttribute('data-n', '1');
  expect(await strip.locator('.hb').allInnerTexts()).toEqual(['', '', '']); // working, needs you, failed: bars only; idle has none
  expect(await head.innerText()).toBe('');
  await expect(head).toHaveAttribute('title', /1 waiting, 1 need attention/);
  await expect(head).toHaveAttribute('aria-label', /1 waiting, 1 need attention/);
  const orange = await strip.locator('.hb[data-tone="need"] > i').evaluate((e) => getComputedStyle(e).backgroundColor);
  const red = await strip.locator('.hb[data-tone="fail"] > i').evaluate((e) => getComputedStyle(e).backgroundColor);
  const tok = (n: string) => app.evaluate((v) => { const d = document.createElement('i'); d.style.color = `var(${v})`; document.body.append(d); const r = getComputedStyle(d).color; d.remove(); return r; }, n);
  // Ticket 462 (owner 11-12): the tree's bars take the approved mockup's palette (--tree-*), solid, no notch.
  expect(orange).toBe(await tok('--tree-you'));
  expect(red).toBe(await tok('--tree-bad'));
  // Zero of each: no orange or red bar.
  await expect(block(app, 'calm').locator('.row.head .hb:is([data-tone="need"], [data-tone="fail"])')).toHaveCount(0);
  // needs 49 + TREEHEAD-FREEZE (tree4 r3, owner 2026-11-02): the pointer on a project head freezes what the head draws, counts included; the live
  // label has the new count at once and the pill follows when the pointer leaves.
  await block(app, 'demo').locator('.row.head .n').hover();
  patch.set('later', { waiting: true });
  await expect(head).toHaveAttribute('aria-label', /2 waiting/);
  await expect(strip.locator('.hb[data-tone="need"]')).toHaveAttribute('data-n', '1');
  await app.mouse.move(900, 600);
  await expect(strip.locator('.hb[data-tone="need"]')).toHaveAttribute('data-n', '2');
});

test('needs_you_tray_above_composer: an always-reserved Needs you tray holds 28 px above the composer with zero shift on arrival; the tree row marks it and the card above the composer answers it', async ({ app, core }) => {
  fakes(core);
  const p = gitRepo(core, 'demo');
  const a = core.agent(p, 'asks', 'go');
  // A screen-only fake's item is risky in the core (no hook data): the proxy marks it safe as a hooked command would be,
  // so the card offers Allow (decision-rows-seed.ts).
  const px = await proxy(app);
  await openWindow(app);
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  await showComposer(app); // a session with no transcript yet shows its terminal (fixtures.ts)
  await expect(app.locator('.cbox textarea').first()).toBeVisible();
  // AK-2: the always-reserved 28 px Needs you tray sits directly above the composer; no legacy "Answer strip" region exists.
  const trayGeo = () =>
    app.evaluate(() => {
      const strip = document.querySelector('#waiting-strip')?.getBoundingClientRect();
      const comp = document.querySelector('.sview .composer:not([data-pinned])')?.getBoundingClientRect();
      return {
        height: Math.round(strip?.height ?? 0),
        aboveComposer: !!strip && !!comp && Math.round(strip.bottom) <= Math.round(comp.top) + 2,
        legacyStrips: document.querySelectorAll('[aria-label="Answer strip"]').length,
      };
    });
  expect(await app.locator('.sview .composer:not([data-pinned])').count()).toBe(1);
  const before = await trayGeo();
  expect(before.height).toBeGreaterThanOrEqual(24);
  expect(before.height).toBeLessThanOrEqual(36);
  expect(before.aboveComposer).toBe(true);
  expect(before.legacyStrips).toBe(0);
  await expect(app.getByRole('region', { name: 'Needs you' })).toHaveCount(1);
  show(a.cwd, 'go', PERMISSION('touch out-a'));
  // The ask is on its tree row, with no line under it...
  await expect(asking(app, a.id)).toBeVisible({ timeout: 15_000 });
  await expect(app.locator('.tree .q')).toHaveCount(0);
  // ...and the tray kept its exact reserved height without shifting geometry.
  expect(await trayGeo()).toEqual(before);
  await expect(app.getByRole('region', { name: 'Answer strip' })).toHaveCount(0);
  // Answered on the card above the composer.
  await app.locator('.composer .deccard.docked [data-act="allow"]').click();
  await expect.poll(() => core.read(a.id), { timeout: 15_000 }).toContain('answered 1');
  expect(px.sent.map((x) => x.answer.type)).toEqual(['allow_once']);
  await expect(asking(app, a.id)).toHaveCount(0, { timeout: 15_000 });
});

test('diff_one_control: one Diff control on the screen (the bar icon); diff.open still opens the Diff widget', async ({ app, core }) => {
  core.agent(core.project('demo'), 'a', 'never');
  await openWindow(app);
  const controls = app.getByRole('button', { name: 'Diff', exact: true });
  await expect(controls).toHaveCount(1);
  await expect(app.locator('nav.ib.r').getByRole('button', { name: 'Diff', exact: true })).toHaveCount(1);
  // The visible control opens it.
  await controls.click();
  await expect(app.getByRole('complementary', { name: 'Diff' })).toBeVisible();
  await controls.click();
  await expect(app.getByRole('complementary', { name: 'Diff' })).toHaveCount(0);
  // The shortcut's command still opens it.
  await app.evaluate((ev) => window.dispatchEvent(new CustomEvent(ev, { detail: {} })), DIFF_OPEN);
  await expect(app.getByRole('complementary', { name: 'Diff' })).toBeVisible();
});

export type { Core };
