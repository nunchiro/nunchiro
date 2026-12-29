// A head of the sidebar tree (project, Bots, group) shows its counts with the state icons of the rows: working, needs you,
// failed, done, each in its state colour, with the number from 2 on. The same open and folded, never dimmed. In a narrow
// sidebar the project's name stays readable and the head's hover tools never lie over an icon.
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { THEMES } from '../src/themes/catalog/catalog.gen';
import { STONE_LIGHT_PICK } from '../src/themes/claude-studio';
import { contrast } from '../src/themes/derive';
import { parseGhostty } from '../src/themes/ghostty';
import { DARK_PICK, LIGHT_PICK } from '../src/themes/nunchiro';
import { gitRepo } from './decision-rows-seed';
import { expect, openWindow, test, type Core } from './fixtures';
import { mates, openSeat, tokenClaude } from './leader-990';
import { harness, head, letGo, type P } from './tree-harness';
import { openQuiet, seed } from './tree-seed';

const TONES = ['work', 'need', 'fail', 'done'];
const LIGHT: Record<string, string> = { work: '--light-run', need: '--light-you', fail: '--light-bad', done: '--light-done' };

/** One project in a group, with `n` sessions of each state in its main folder, so its head also says "main". `faces`: a Lead with
 *  a child in it, and two bots, one with a chat. */
async function four(app: Page, core: Core, n: number, name = 'Web', faces = false) {
  openQuiet(core);
  if (faces) {
    tokenClaude(core);
    mates(core, [{ id: 'mate-chief', name: 'Chief', lead: true }, { id: 'mate-inbox', name: 'Inbox' }]);
  }
  const p = gitRepo(core, 'nunchiro');
  for (const l of faces ? ['Lead', 'kid', ...TONES] : TONES) core.shell(p, l);
  seed(core, { op: 'group_create', name, project: p });
  const set = await harness(app);
  await openWindow(app, {}, core);
  if (faces) await openSeat(app, core, 'Inbox');
  const more = { copies: n - 1 };
  set({ ...(faces && { Lead: { st: 'work', kind: 'claude' }, kid: { st: 'idle', parent: 'Lead' }, Inbox: { st: 'fail' } }), work: { st: 'work', ...more }, need: { st: 'need', ...more }, fail: { st: 'fail', ...more }, done: { st: 'shut', ...more } } satisfies Record<string, P>);
  const project = head(app, 'nunchiro');
  await expect(project.locator('.hb')).toHaveCount(4);
  await expect(project.locator('.hb[data-tone="done"]')).toHaveAttribute('data-n', String(n));
  await letGo(app);
  return { project, group: app.locator(`.pgrp[data-group="${name}"] > .row.ghead`) };
}

/** What a head draws: per icon its tone, mark, words, the strength of the mark and of its count, and whether its colour is the state's token. */
const drawn = (h: Locator) =>
  h.locator('.hb').evaluateAll(
    (els, light) =>
      els.map((e) => {
        const tone = (e as HTMLElement).dataset.tone!;
        const mark = e.querySelector('svg.smark');
        const selected = !!e.closest('.row.head[aria-current="true"]');
        const probe = document.createElement('i');
        probe.style.color = `var(${tone === 'need' && selected ? '--you-text' : light[tone]})`; // the selected head's fill takes the darker orange
        document.body.append(probe);
        const want = getComputedStyle(probe).color;
        probe.remove();
        const box = mark?.getBoundingClientRect();
        const strong = (from: Element | null) => {
          let strength = 1;
          for (let at = from; at && !at.matches('.tree'); at = at.parentElement) strength *= Number(getComputedStyle(at).opacity);
          return strength;
        };
        return { tone, mark: mark?.getAttribute('data-mark'), size: box && [box.width, box.height], text: e.textContent, strength: [strong(mark), strong(e.querySelector('.hbn'))], lit: !!mark && getComputedStyle(mark).color === want };
      }),
    LIGHT,
  );

for (const n of [1, 12])
  test(`head_state_icons: ${n} of each state: the rows' marks in their colours, ${n > 1 ? 'with the number' : 'no number'}, the same open and folded`, async ({ app, core }) => {
    const { project, group } = await four(app, core, n);
    const want = TONES.map((tone) => ({ tone, mark: tone, size: [14, 14], text: n > 1 ? String(n) : '', strength: [1, 1], lit: true }));
    expect(await drawn(project)).toEqual(want);
    expect(await drawn(group)).toEqual(want);
    // Every mark stands still, as in the rows.
    expect(await app.locator('.tree .hbars, .tree .hbars *').evaluateAll((els) => els.flatMap((e) => e.getAnimations()).length)).toBe(0);
    await project.locator('.chev').click();
    await letGo(app);
    await expect(project).toHaveAttribute('data-wash', 'need');
    expect(await drawn(project)).toEqual(want);
    await group.locator('.chev').click();
    await letGo(app);
    expect(await drawn(group)).toEqual(want);
  });

test('head_state_icons_bots: the Bots head draws the same icons', async ({ app, core }) => {
  openQuiet(core);
  tokenClaude(core);
  mates(core, [{ id: 'mate-inbox', name: 'Inbox', lead: true }]);
  core.shell(core.project('nunchiro'), 'other');
  const set = await harness(app);
  await openWindow(app, {}, core);
  await openSeat(app, core, 'Inbox');
  set({ Inbox: { st: 'fail' } });
  await letGo(app);
  const bots = app.locator('.tree .home-grp > .row.head');
  await expect(bots.locator('.hb')).toHaveCount(1);
  expect(await drawn(bots)).toEqual([{ tone: 'fail', mark: 'fail', size: [14, 14], text: '', strength: [1, 1], lit: true }]);
});

const catalog = (name: string) => ({ id: `catalog:${name}`, name, colors: parseGhostty(THEMES[name]) });
const MINE = 'background = #20242c\nforeground = #c8ccd4\npalette = 1=#e06c75\npalette = 2=#98c379\npalette = 3=#e5c07b\npalette = 4=#61afef\n';
for (const pick of [LIGHT_PICK, DARK_PICK, STONE_LIGHT_PICK, catalog('Catppuccin Latte'), catalog('Catppuccin Mocha'), { id: 'imported:Mine', name: 'Mine', colors: parseGhostty(MINE), source: 'https://example.invalid/mine' }])
  test(`head_icon_contrast: ${pick.name}: numbers 4.5:1 and marks 3:1 on a selected open head and on the wash of a folded one`, async ({ app, core }) => {
    await app.addInitScript((p) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ themeMode: 'fixed', themeFixed: p })), pick);
    const { project } = await four(app, core, 12);
    const read = () =>
      project.evaluate((h) => {
        // The canvas gives every colour, a mixed one too, as plain sRGB; layers paint over each other as in the window.
        const ctx = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true })!;
        const hex = (layers: string[], wash = '', strength = 0) => {
          ctx.clearRect(0, 0, 1, 1);
          for (const c of layers) (ctx.fillStyle = c), ctx.fillRect(0, 0, 1, 1);
          if (wash) (ctx.globalAlpha = strength), (ctx.fillStyle = wash), ctx.fillRect(0, 0, 1, 1), (ctx.globalAlpha = 1);
          return '#' + [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => v.toString(16).padStart(2, '0')).join('');
        };
        const under: string[] = [];
        for (let e: Element | null = h; e; e = e.parentElement) under.unshift(getComputedStyle(e).backgroundColor);
        const wash = /deg, (.*?\)) 0%|deg, (.*\)), rgba/.exec(getComputedStyle(h).backgroundImage);
        const row = h.getBoundingClientRect();
        // The wash fades from the left edge to nothing at 72 % of the head: each icon is read on what lies under its left end.
        const at = (e: Element) => hex(under, wash?.[1] ?? wash?.[2], Math.max(0, 1 - (e.getBoundingClientRect().left - row.left) / row.width / 0.72));
        const ink = (e: Element) => hex([getComputedStyle(e).color]);
        return { washed: !!wash, icons: [...h.querySelectorAll('.hb')].map((b) => ({ tone: (b as HTMLElement).dataset.tone, bg: at(b), number: ink(b.querySelector('.hbn')!), mark: ink(b.querySelector('.smark') ?? b) })) };
      });
    for (const folded of [false, true]) {
      if (folded) await project.locator('.chev').click();
      await letGo(app);
      const got = await read();
      expect(got.washed).toBe(folded);
      for (const i of got.icons) {
        expect.soft(contrast(i.number, i.bg), `${i.tone} number, folded ${folded}`).toBeGreaterThanOrEqual(4.5);
        expect.soft(contrast(i.mark, i.bg), `${i.tone} mark, folded ${folded}`).toBeGreaterThanOrEqual(3);
      }
    }
  });

const box = (l: Locator) => l.evaluateAll((els) => els.map((e) => e.getBoundingClientRect()).filter((b) => b.width > 0).map((b) => ({ l: b.left, r: b.right })));
const narrow = (app: Page, w: number) => (w ? app.evaluate((n) => document.querySelectorAll<HTMLElement>('aside.sbar.l').forEach((e) => (e.style.width = `${n}px`)), w) : Promise.resolve());
/** The head's parts from left to right; "main" by its word: where it is, and whether its line shows it (whole) or hides it. */
async function measure(project: Locator) {
  const main = await project.locator(':scope > .d').evaluateAll((els) =>
    els.map((e) => {
      const word = document.createRange();
      word.selectNodeContents(e);
      const [own, w] = [e.getBoundingClientRect(), word.getBoundingClientRect()];
      return { shown: own.width > 0 && w.top < own.bottom - 1, l: w.left, r: w.right, edge: own.right };
    }),
  );
  return {
    head: (await box(project))[0],
    name: await project.locator('.n b').evaluate((e) => ({ w: e.clientWidth, whole: e.scrollWidth, r: e.getBoundingClientRect().right })),
    main: main.filter((m) => m.shown),
    icons: await box(project.locator('.hb')),
    tools: await box(project.locator(':scope > :is(.ptool, .padd)')),
  };
}
const apart = (all: { l: number; r: number }[], what: string) => {
  const by = [...all].sort((a, b) => a.l - b.l);
  for (let i = 1; i < by.length; i++) expect(by[i].l, `${what}: part ${i} starts after part ${i - 1}`).toBeGreaterThanOrEqual(by[i - 1].r - 0.5);
};

for (const w of [240, 0])
  for (const n of [1, 3])
    test(`head_icon_in_line: ${w || 'the default'} px, ${n} of each state: the last mark or number of a head ends where the marks of its rows end`, async ({ app, core }) => {
      const { project } = await four(app, core, n, 'Web', true);
      await narrow(app, w);
      const end = (l: Locator) => l.last().evaluate((e) => e.getBoundingClientRect().right);
      const bots = app.locator('.tree .home-grp');
      const row = await end(bots.locator('.row.wt2[data-mark="fail"] .rslot .smark'));
      expect(Math.abs((await end(bots.locator(':scope > .row.head .hb > :last-child'))) - row), 'the Bots head').toBeLessThanOrEqual(0.5);
      expect(Math.abs((await end(project.locator('.hb > :last-child'))) - row), 'the project head').toBeLessThanOrEqual(0.5);
    });

for (const w of [240, 0])
  for (const n of [1, 12])
    test(`head_icons_fit: ${w || 'the default'} px, ${n} of each state: the whole project name, then "main" whole or not at all, then the icons`, async ({ app, core }) => {
      const { project } = await four(app, core, n);
      await narrow(app, w);
      const at = await measure(project);
      expect(at.name.w, 'the name is whole').toBeGreaterThanOrEqual(at.name.whole);
      for (const m of at.main) expect(m.r, '"main" is whole').toBeLessThanOrEqual(m.edge + 0.5);
      apart([{ l: 0, r: at.name.r }, ...at.main, ...at.icons], 'at rest');
      expect(at.icons.at(-1)!.r, 'the icons end inside the head').toBeLessThanOrEqual(at.head.r);
    });

for (const w of [240, 0])
  for (const n of [2, 12])
    test(`group_head_icons_fit: ${w || 'the default'} px, ${n} of each state: a long group name is cut and the icons stay inside the head, open and folded`, async ({ app, core }) => {
      const name = 'Release planning';
      const { group } = await four(app, core, n, name);
      await narrow(app, w);
      for (const folded of [false, true]) {
        if (folded) await group.locator('.chev').click();
        await letGo(app);
        const [row, label, icons, words] = [(await box(group))[0], (await box(group.locator('.n b')))[0], await box(group.locator('.hb')), await box(group.locator(':scope > .d'))];
        expect(icons).toHaveLength(4);
        apart([label, ...words, ...icons], `folded ${folded}`);
        expect(icons.at(-1)!.r, `the icons end inside the head, folded ${folded}`).toBeLessThanOrEqual(row.r);
        expect(label.r - label.l, `the name stays readable, folded ${folded}`).toBeGreaterThanOrEqual(48);
        // A name that is short of its room says so with dots, and only after "1 project" gave all of its room.
        const cut = await group.locator('.n b').evaluate((e) => ({ short: e.scrollWidth > e.clientWidth, dots: getComputedStyle(e).textOverflow, hidden: getComputedStyle(e).overflowX }));
        if (cut.short) {
          expect([cut.dots, cut.hidden]).toEqual(['ellipsis', 'hidden']);
          for (const d of words) expect(d.r - d.l).toBeLessThanOrEqual(1);
        }
        await expect(group.locator('.n')).toHaveAttribute('title', new RegExp(`^${name}`));
      }
    });

for (const w of [240, 0])
  for (const n of [1, 2, 12])
    test(`head_tools_beside_icons: ${w || 'the default'} px, ${n} of each state: under the pointer no tool lies over an icon and every icon stays inside the head`, async ({ app, core }) => {
      const { project } = await four(app, core, n);
      await narrow(app, w);
      await project.hover({ position: { x: 30, y: 8 } });
      const at = await measure(project);
      expect(at.tools.length).toBeGreaterThan(0);
      apart([...at.tools, ...at.icons], 'under the pointer');
      expect(at.icons.at(-1)!.r, 'the icons end inside the head').toBeLessThanOrEqual(at.head.r + 0.5);
    });

// Pictures on request (PW_OPT_IN=shots ... --project shots): SHOTS_OUT names the folder.
for (const scheme of ['light', 'dark'] as const)
  for (const w of [240, 0])
    test(`tree_head_pictures ${scheme} ${w || 'default'} @shots`, async ({ app, core }) => {
      const out = process.env.SHOTS_OUT ?? path.resolve(import.meta.dirname, '../../.scratch/shots-tree-heads');
      await app.emulateMedia({ colorScheme: scheme });
      const { project, group } = await four(app, core, 3, 'Release planning', true);
      await narrow(app, w);
      const shot = async (state: string) => (await app.waitForTimeout(300), app.locator('.tree').screenshot({ path: path.join(out, `${scheme}-${w || 'default'}-${state}.png`) }));
      await shot('open');
      await project.hover({ position: { x: 30, y: 8 } });
      await shot('hover');
      await project.locator('.chev').click();
      await letGo(app);
      await shot('folded');
      await group.locator('.chev').click();
      await letGo(app);
      await shot('group-folded');
    });
