// One state line for every row of the tree (docs/design/tree-and-permissions.md): each row kind shows its state under its
// icon and in no second way, a child's question is on its Lead and its bot, every bot has its row, and a machine is named
// only when it is offline or when two rows have one name.
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { mates, openSeat, tokenClaude } from './leader-990';
import { harness, head, letGo, link, row, viewMenu, type P, type St } from './tree-harness';
import { openQuiet } from './tree-seed';

const LIGHT = { need: '--light-you', fail: '--light-bad', work: '--light-run', done: '--light-done' } as const;
const SAID = { need: /needs you|waiting|permission/i, fail: /fail/i, work: /working/i, ended: /finished|done|ended/i, idle: /idle|ready/i } as Record<St, RegExp>;
const color = (app: Page, token: string) => app.evaluate((v) => { const d = document.createElement('i'); d.style.color = `var(${v})`; document.querySelector('.tree')!.append(d); const c = getComputedStyle(d).color; d.remove(); return c; }, token);
const look = (r: Locator) => r.evaluate((e) => {
  const icon = e.querySelector('.ricon')!;
  const [line, own, bar, stream, box, at] = [getComputedStyle(icon, '::after'), getComputedStyle(e), getComputedStyle(e, '::before'), getComputedStyle(e, '::after'), icon.getBoundingClientRect(), e.getBoundingClientRect()];
  const face = e.querySelector('.face');
  return {
    line: line.backgroundColor, size: [line.width, line.height], bottom: line.bottom, icon: [box.width, box.height],
    under: at.bottom - box.bottom + parseFloat(line.bottom), // the room between the line and the row's lower edge
    wash: own.backgroundImage !== 'none', edge: own.outlineStyle !== 'none', bar: bar.content, stream: stream.content,
    ring: !!e.querySelector('[data-ring]') || [icon, ...(face ? [face] : [])].some((x) => getComputedStyle(x).outlineStyle !== 'none'),
  };
});
const place = (r: Locator) => r.evaluate((e) => [e, e.querySelector('.nm')!, e.querySelector('.ricon')!].map((x) => { const b = x.getBoundingClientRect(); return [b.x, b.y, b.height]; }));

/** A Lead with a child, a worktree with one session, one with two, and two bots, one of them at rest. */
async function scene(app: Page, core: Core) {
  openQuiet(core);
  tokenClaude(core);
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'mate-inbox', name: 'Inbox' },
    { id: 'mate-rest', name: 'Resting' },
  ]);
  const p = core.project('demo');
  const lead = core.shell(p, 'Lead').id;
  const kid = core.shell(p, 'kid').id;
  const solo = core.wtShell(p, 'solo').id;
  const pair = core.wtShell(p, 'pair-a');
  core.shell(pair.cwd, 'pair-b');
  core.cli('worktree', 'create', '--project', p, '--branch', 'bare', '--no-focus');
  const base: Record<string, P> = { kid: { parent: 'Lead', st: 'idle' }, 'pair-b': { st: 'idle', age: 30 } };
  const set = await harness(app);
  await openWindow(app, {}, core);
  const bot = await openSeat(app, core, 'Inbox');
  await letGo(app);
  const rows: Record<string, Locator> = {
    Lead: row(app, lead),
    bot: app.locator('.home-mate[data-mate="mate-inbox"] .row.wt2').first(),
    session: row(app, solo),
    worktree: app.locator('.tree .row.wt2', { hasText: 'pair-' }).first(),
  };
  const all = (st: St): Record<string, P> => ({ ...base, Lead: { st, kind: 'claude' }, Inbox: { st }, solo: { st, kind: 'codex' }, 'pair-a': { st }, ...(st === 'ended' ? { 'pair-b': { st } } : {}) });
  return { p, set, rows, all, base, lead, kid, bot, solo };
}

for (const scheme of ['light', 'dark'] as const)
  test(`every_row_kind_shows_its_state_the_same_way: one line, a wash for needs you and failed, the state in its label (${scheme})`, async ({ app, core }) => {
    await app.emulateMedia({ colorScheme: scheme });
    const { set, rows, all } = await scene(app, core);
    for (const st of ['need', 'fail', 'work', 'ended', 'idle'] as const) {
      set(all(st));
      await letGo(app);
      const mark = st === 'ended' ? 'done' : st;
      const want = mark === 'idle' ? 'rgba(0, 0, 0, 0)' : await color(app, LIGHT[mark]);
      for (const [kind, r] of Object.entries(rows)) {
        await expect(r, `${kind} ${st}`).toHaveAttribute('data-mark', mark);
        const l = await look(r);
        expect({ kind, st, ...l }).toMatchObject({ kind, st, line: want, size: ['14px', '2.5px'], bottom: '-3px', icon: [28, 28], wash: mark === 'need' || mark === 'fail', bar: 'none', stream: 'none', ring: false });
        await expect(r, `${kind} ${st}`).toHaveAccessibleName(SAID[st]);
      }
    }
  });

test('childs_question_is_on_its_lead_and_its_bot: the line and the wash turn, the words say whose question it is, the slot stays the row\'s own', async ({ app, core }) => {
  const { set, rows, all } = await scene(app, core);
  for (const [st, mark, words] of [['need', 'need', 'An agent it started needs you'], ['dead', 'fail', 'An agent it started failed']] as const)
    for (const [kind, parent] of [['Lead', 'Lead'], ['bot', 'Inbox']] as const) {
      set({ ...all('work'), kid: { st, parent } });
      await expect(rows[kind], `${kind} ${st}`).toHaveAttribute('data-mark', mark);
      expect((await look(rows[kind])).wash).toBe(true);
      await expect(rows[kind]).toHaveAccessibleName(new RegExp(words));
      await expect(rows[kind].locator('.rslot')).toHaveAttribute('data-mark', 'work');
      await expect(rows[kind].locator('.cpill')).toHaveText('· 1');
    }
});

test('selected_row_with_a_wash_still_reads_as_selected: the selected tint stays under the wash, with an edge', async ({ app, core }) => {
  const { set, rows, all } = await scene(app, core);
  await rows.session.click();
  set(all('need'));
  await letGo(app);
  await expect(rows.session).toHaveAttribute('aria-current', 'true');
  await expect(rows.session).toHaveAttribute('data-mark', 'need');
  const [on, off] = [await look(rows.session), await look(rows.Lead)];
  expect([on.wash, on.edge, off.wash, off.edge]).toEqual([true, true, true, false]);
  const bg = (r: Locator) => r.evaluate((e) => getComputedStyle(e).backgroundColor);
  expect(await bg(rows.session)).not.toBe(await bg(rows.Lead));
});

for (const density of ['comfortable', 'compact'] as const)
  test(`a_new_state_moves_nothing: rows, names and icons keep their place, and the line stays inside the row (${density})`, async ({ app, core }) => {
    const { set, rows, all } = await scene(app, core);
    await app.evaluate((d) => (document.documentElement.dataset.density = d), density);
    const seen: Record<string, unknown> = {};
    for (const st of ['idle', 'need', 'work', 'fail', 'ended'] as const) {
      set(all(st));
      await letGo(app);
      for (const [kind, r] of Object.entries(rows)) {
        await expect(r).toHaveAttribute('data-mark', st === 'ended' ? 'done' : st);
        const at = await place(r);
        // Rows sort by urgency, so a row's own top is no measure: the parts are read against the row.
        const step = await r.evaluate((e) => { const all = [...document.querySelectorAll('.guide .row.wt2')]; const i = all.indexOf(e); const o = all[i + 1]; return o && o.closest('.guide') === e.closest('.guide') ? o.getBoundingClientRect().y - e.getBoundingClientRect().y : 0; });
        if (step) expect(step, `${kind} ${st}: the step to the next row`).toBe(density === 'compact' ? 24 : 34);
        const rel = at.map(([x, y, h]) => [x, Math.round((y - at[0][1]) * 100) / 100, h]);
        expect(rel, `${kind} ${st}`).toEqual((seen[kind] ??= rel));
        expect((await look(r)).under, `${kind}: the line leaves the row`).toBeGreaterThanOrEqual(0);
      }
    }
  });

test('a_face_fills_its_place: every icon column follows live row height and density changes', async ({ app, core }) => {
  const { set, rows, all } = await scene(app, core);
  set(all('work'));
  await expect(rows.bot).toHaveAttribute('data-mark', 'work');
  for (const [density, height, size] of [['typed', 18, 16], ['typed', 20, 18], ['typed', 24, 22], ['typed', 30, 28], ['typed', 34, 28], ['typed', 44, 28], ['compact', 24, 22], ['comfortable', 34, 28], ['spacious', 34, 28]] as const) {
    await app.evaluate(([d, h]) => {
      document.documentElement.dataset.density = d;
      if (d === 'typed') document.documentElement.style.setProperty('--row', h + 'px');
    }, [density, height] as const);
    for (const r of Object.values(rows)) {
      const [[, , h], [name], [icon]] = await place(r);
      expect([h, name - icon, (await look(r)).under >= 0]).toEqual([height, size + 9, true]);
    }
    for (const kind of ['Lead', 'bot'] as const) {
      const at = await rows[kind].evaluate((e) => {
        const [icon, face] = [e.querySelector('.ricon')!, e.querySelector('.face')!];
        const [i, f, r, line] = [icon.getBoundingClientRect(), face.getBoundingClientRect(), e.getBoundingClientRect(), getComputedStyle(icon, '::after')];
        return { place: [i.width, i.height], face: [f.width, f.height], gap: i.bottom - parseFloat(line.bottom) - parseFloat(line.height) - f.bottom, under: r.bottom - f.bottom };
      });
      expect(at.place).toEqual([size, size]);
      expect(at.face, `${kind}: the face has the size of its place`).toEqual(at.place);
      expect(at.gap >= 0, `${kind}: line below the face when it fits`).toBe(height >= 34);
      expect(at.under, `${kind}: px of the row under the face`).toBeGreaterThan(0);
    }
  }
});

for (const width of [320, 220])
  test(`icons_start_under_the_project_name: every row kind beside one guide line (${width} px)`, async ({ app, core }) => {
    const { set, rows, all } = await scene(app, core);
    set(all('work'));
    await app.locator('.sbar.l').evaluate((e, w) => void ((e as HTMLElement).style.width = `${w}px`), width);
    const bare = app.locator('.tree .wtwrap[data-wt] .row.wt2', { hasText: 'bare' });
    await expect(bare).toBeVisible();
    const x = (l: Locator) => l.evaluate((e) => e.getBoundingClientRect().x);
    for (const [kind, r] of [...Object.entries(rows), ['bare worktree', bare], ['resting bot', app.locator('.home-mate[data-mate="mate-rest"] .row.wt2')]] as [string, Locator][]) {
      const name = await r.evaluate((e) => e.closest('.grp')!.querySelector('.row.head .n b')!.getBoundingClientRect().x);
      expect(Math.abs((await x(r.locator('.ricon'))) - name), `${kind}: icon under the name`).toBeLessThanOrEqual(1);
      expect((await x(r.locator('.nm'))) - (await x(r.locator('.ricon'))), `${kind}: name after the icon`).toBe(37);
      expect(await r.evaluate((e) => getComputedStyle(e.closest('.guide')!).borderLeftWidth)).toBe('1px');
    }
  });

test('every_bot_has_its_row: at rest too; its count opens Lineage; a Home session of the user has a row too, and its question is on the Bots head', async ({ app, core }) => {
  const { set, rows, all, bot } = await scene(app, core);
  const group = app.locator('.tree .home-grp');
  await expect(group.locator('.home-mate')).toHaveCount(3);
  await expect(group.locator('.home-mate[data-mate="mate-rest"]')).toContainText('not running');
  const home = core.cli('snapshot', '--json').sessions.find((s: { id: string }) => s.id === bot).project;
  const mine = core.shell(home, 'mine').id;
  set({ ...all('idle'), kid: { parent: 'Inbox', st: 'work' }, mine: { st: 'need' } });
  await expect(group.locator('.hbars > .hb[data-tone="need"]')).toBeVisible();
  await expect(row(app, mine)).toHaveAttribute('data-mark', 'need');
  await expect(group.locator('.wtwrap')).toHaveCount(4);
  await group.locator('.hbars > .hb[data-tone="need"]').click();
  await expect(app.locator(`.tab[data-tab="${mine}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(rows.bot.locator('.cpill')).toHaveText('· 1');
  await group.locator('.home-mate[data-mate="mate-inbox"] .cpill-hit').click();
  await expect(app.locator('[data-sec="lineage"]').first()).toBeVisible();
  await expect(rows.bot).toHaveAttribute('aria-current', 'true');
});

/** Two projects: one with rows on both machines, one on the other machine only. */
async function fleet(app: Page, core: Core, state: 'up' | 'down') {
  openQuiet(core);
  const mixed = core.project('mixed');
  const far = core.project('far');
  const ids = { here: core.wtShell(mixed, 'here').id, there: core.wtShell(mixed, 'there').id, away: core.wtShell(far, 'away').id, leadA: core.shell(mixed, 'lead-a').id, leadB: core.shell(mixed, 'lead-b').id };
  const set = await harness(app, { machines: [{ machine: 'macbook', access: 'full', channel: { state } }] });
  await openWindow(app, {}, core);
  const patch: Record<string, P> = { here: { st: 'work' }, there: { st: 'work', machine: 'macbook' }, away: { st: 'work', machine: 'macbook' }, 'lead-a': { st: 'work', children: 1 }, 'lead-b': { st: 'work', children: 1, machine: 'macbook' } };
  set(patch);
  await link(app);
  await letGo(app);
  await expect(app.locator('.mfilter')).toBeVisible();
  return { ids, set, patch };
}

test('machines_have_no_pill_while_connected: the row says its machine in its tooltip and its label', async ({ app, core }) => {
  const { ids } = await fleet(app, core, 'up');
  await expect(row(app, ids.there)).toHaveAccessibleName(/Runs on macbook/);
  await expect(row(app, ids.there).locator('.tip')).toContainText('Runs on macbook');
  await expect(head(app, 'far').locator('button.n')).toHaveAttribute('title', /Runs on macbook/);
  await expect(app.locator('.tree .mach-pill')).toHaveCount(0);
});

test('offline_machine_is_named_once: on the head when all rows run there, else on its rows, also in a narrow tree; the rows are dim and claim no state', async ({ app, core }) => {
  const { ids } = await fleet(app, core, 'down');
  await expect(head(app, 'far').locator('.mach-pill')).toHaveText('macbook offline');
  await expect(row(app, ids.away).locator('.mach-pill')).toHaveCount(0);
  await expect(head(app, 'mixed').locator('.mach-pill')).toHaveCount(0);
  await expect(row(app, ids.there).locator('.mach-pill')).toHaveText('macbook offline');
  await expect(row(app, ids.here).locator('.mach-pill')).toHaveCount(0);
  for (const id of [ids.away, ids.there]) {
    await expect(row(app, id)).toHaveAttribute('data-mark', 'old');
    await expect(row(app, id).locator('.rslot')).toHaveCount(0);
    expect(await row(app, id).locator('.nm').evaluate((e) => getComputedStyle(e).opacity)).toBe('0.55');
  }
  await app.locator('.sbar.l').evaluate((e) => void ((e as HTMLElement).style.width = '210px'));
  await expect(row(app, ids.there).locator('.mach-pill')).toBeVisible();
  // A band that says "Offline" is the one sign.
  await (await viewMenu(app)).getByRole('menuitemradio', { name: 'Machine' }).click();
  await letGo(app);
  await expect(app.locator('.tree .mach .mtag', { hasText: 'Offline' })).toBeVisible();
  await expect(app.locator('.tree .mach-pill')).toHaveCount(0);
});

test('same_name_on_two_machines: only these rows take their machine\'s name', async ({ app, core }) => {
  const { ids, set, patch } = await fleet(app, core, 'up');
  set({ ...patch, 'lead-a': { ...patch['lead-a'], as: 'Lead' }, 'lead-b': { ...patch['lead-b'], as: 'Lead' } });
  await expect(row(app, ids.leadB).locator('.mach-pill')).toHaveText('macbook');
  await expect(row(app, ids.leadA).locator('.mach-pill')).toHaveCount(1);
  await expect(app.locator('.tree .mach-pill')).toHaveCount(2);
});
