// Look 1117 v13 A S2-2 (third time): a working Lead's tree row read "Le…". The row is rendered node side with every part
// at once (the "!" bypass mark, the running-children pill, the [time] [mark]
// slot) in the app's own CSS, at the tree's default width (250 px). The name is the last thing to give way. The slot is the
// tree's fixed right column, so it never gives way.
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import fs from 'node:fs';
import path from 'node:path';
import { expect, test } from '@playwright/test';
import { rowState } from '../src/tree';
import { THEMES } from '../src/themes/catalog/catalog.gen';
import { STONE_LIGHT_PICK, WARM_CHARCOAL_PICK } from '../src/themes/claude-studio';
import { contrast, deriveTokens } from '../src/themes/derive';
import { parseGhostty } from '../src/themes/ghostty';
import { WtRow } from '../src/tree/RowIcon';
import type { Session } from '../src/types';
import type { WithLog } from '../src/picker/Picker';
import { makeT } from './i18n-tables';

const t = makeT('en', 'en');
const NOW = Date.now();
const CSS = ['tokens.css', 'styles.css', 'layout.css', 'keys.css', 'chrome.css', 'tree/tree.css', 'tree/rowmark.css', 'tree/tp2.css', 'lead/lead.css', 'chat/perm-chip.css'].map((f) => fs.readFileSync(path.join(import.meta.dirname, '../src', f), 'utf8')).join('\n');

// Whether a part's box is short of its own text (the ellipsis shows).
const cut = (e: Element) => e.scrollWidth > e.clientWidth;

const lead = (name: string, coordinator?: Partial<WithLog>) => {
  const s = { id: 's-lead', kind: 'claude', project: '/p', cwd: '/p', label: name, state: 'running', permission_mode: 'bypass permissions', level: 'standard', model: 'sonnet', effort: 'medium', pending: [], attention: { working: true, waiting: false, stale: false, failed: false, last_activity: NOW } } as unknown as Session;
  Object.assign(s, coordinator);
  const state = rowState({ path: 'main:s-lead', name, sessions: [s] } as never, [s], undefined, NOW, undefined, t);
  const working = { ...s, attention: { ...s.attention, working_since: NOW - 20_000 } } as Session;
  const face = createElement('span', { className: 'face' });
  const pill = { n: 2, tone: undefined, label: '2 running agents', onOpen: () => {} };
  return renderToStaticMarkup(
    createElement('div', { className: 'sess' }, createElement('span', { className: 'wtwrap' }, createElement(WtRow, { name, state, coordinator: !!coordinator, sessionId: s.id, since: NOW - 20_000, seat: s, sessions: [working], lead: { face, mark: 'work' }, pill, t }))),
  );
};

test('a Lead follows the model, falls back to the provider and keeps a chosen name', async ({ page }) => {
  const acp = { kind: 'acp', acp_agent: 'antigravity' } as const;
  await page.setContent([lead('Lead', { model: 'opus' }), lead('Lead', { kind: 'codex', model: null }),
    lead('Lead', { ...acp, model: null }), lead('Lead', { ...acp, model: 'models/gemini-neon' }), lead('Review', { kind: 'codex', model: 'gpt-5' })].join(''));
  await expect(page.locator('.nm')).toHaveText(['Opus', 'Codex', 'Antigravity', 'Gemini Neon', 'Review']);
});

test('lead_row_name_whole_when_working: "!", the children pill and the slot all show; the name is not cut', async ({ page }) => {
  await page.setContent(`<style>${CSS}</style><aside class="dock l" style="width:250px"><nav class="tree">${lead('Lead')}${lead('Release notes and changelog writer')}</nav></aside>`);
  const rows = page.locator('.row.wt2');
  const first = rows.nth(0);
  await expect(first.locator('.skipm')).toBeVisible();
  await expect(first.locator('.lvl')).toHaveCount(0); // the model is in the tooltip and the label
  await expect(first).toHaveAccessibleName(/Runs on Sonnet · medium/);
  await expect(first.locator('.ic'), 'ticket 1041: a working row has no arc; its line and time say it').toHaveCount(0);
  await expect(first).toHaveAttribute('data-mark', 'work'); // a Lead wears its face and the state line, no dot
  await expect(first.locator('.cpill')).toHaveText('· 2');
  await expect(first.locator('.rslot')).toHaveAttribute('data-mark', 'work');
  await expect(first.locator('.rslot-t')).toHaveText(/^\d+:\d\d$/); // the working row's elapsed time, 0:20
  // The name's box holds the whole word: no wrap into the clamped second line ("Le…"), no width short of the text.
  const fit = (nm: string) => page.locator('.row.wt2 .nm', { hasText: nm }).evaluate((e) => {
    const whole = document.createElement('span');
    whole.style.cssText = 'position:absolute;white-space:nowrap;font:inherit';
    whole.textContent = e.textContent;
    e.parentElement!.appendChild(whole);
    const need = whole.getBoundingClientRect().width;
    whole.remove();
    return { wraps: e.scrollHeight > e.clientHeight + 1, short: need - e.getBoundingClientRect().width };
  });
  const lead1 = await fit('Lead');
  expect(lead1.wraps, 'the name wraps into the clamp').toBe(false);
  expect(lead1.short, 'px the name box is short of its text').toBeLessThanOrEqual(0.5);
  // The slot keeps its whole width: the time is never cut.
  expect(await first.locator('.rslot-t').evaluate(cut), 'the slot time is cut').toBe(false);
  // A name too long for the row is cut.
  expect((await fit('Release notes and changelog writer')).wraps).toBe(true);
});

// A branch or session name without a space is one word: a hyphen is no place to end it while the row still has room.
test('one_word_name_uses_the_row: a long name with hyphens is cut at the row\'s room, a name of several words after a whole word', async ({ page }) => {
  await page.setContent(`<style>${CSS}</style><aside class="dock l" style="width:250px"><nav class="tree">${lead('fix/chip-background-of-the-permission-menu')}${lead('fix-login')}${lead('Release notes and changelog writer')}</nav></aside>`);
  const read = (i: number) =>
    page.locator('.row.wt2 .nm').nth(i).evaluate((e) => {
      const line = document.createRange();
      line.selectNodeContents(e);
      const first = line.getClientRects()[0];
      return { lines: Math.round(e.scrollHeight / e.clientHeight), empty: Math.max(0, e.getBoundingClientRect().right - first.right), cut: e.scrollWidth > e.clientWidth || e.scrollHeight > e.clientHeight + 1 };
    });
  const long = await read(0);
  expect(long.cut).toBe(true);
  expect(long.lines, 'the name stays on one line').toBe(1);
  expect(long.empty, 'px of the name\'s room left empty').toBeLessThanOrEqual(1);
  expect(await read(1)).toMatchObject({ lines: 1, cut: false });
  expect((await read(2)).lines).toBeGreaterThan(1); // several words: whole words, clamped to one line
});

// Ticket 995: at the tree's narrowest width (SIDEBAR_MIN, 208 px) the same row read "L…". The name wins, and the children pill and the slot keep their place.
test('lead_row_name_whole_at_narrowest_tree: at 208 px the name is whole', async ({ page }) => {
  await page.setContent(`<style>${CSS}</style><aside class="dock l" style="width:208px"><nav class="tree">${lead('Lead')}</nav></aside>`);
  const row = page.locator('.row.wt2');
  const nm = row.locator('.nm');
  expect(await nm.evaluate((e) => e.scrollHeight > e.clientHeight + 1), 'the name wraps into the clamp ("L…")').toBe(false);
  expect(await nm.evaluate(cut), 'the name is cut').toBe(false);
  await expect(row.locator('.cpill')).toHaveText('· 2');
  await expect(row.locator('.cpill')).toBeVisible();
  await expect(row.locator('.rslot')).toBeVisible();
  expect(await row.locator('.rslot-t').evaluate(cut), 'the slot time is cut').toBe(false);
});

test('skip_mark_contrast: the "!" of a row reads at 4.5:1 in light, dark and four catalog themes, on a plain and on a selected row', async ({ page }) => {
  const book = fs.readFileSync(path.join(import.meta.dirname, '../src/book-tokens.css'), 'utf8');
  await page.setContent(`<style>${CSS}${book}</style><aside class="dock l" style="width:250px"><nav class="tree">${lead('Lead')}${lead('Lead').replace('<button', '<button aria-current="true"')}</nav></aside>`);
  const catalog = (n: string) => deriveTokens(parseGhostty(THEMES[n]));
  const themes: [string, 'light' | 'dark', Record<string, string>][] = [
    ['Nunchiro Light', 'light', {}],
    ['Nunchiro Dark', 'dark', {}],
    ['Stone Light', 'light', deriveTokens(STONE_LIGHT_PICK.colors)],
    ['Warm Charcoal', 'dark', deriveTokens(WARM_CHARCOAL_PICK.colors)],
    ['Catppuccin Latte', 'light', catalog('Catppuccin Latte')],
    ['Catppuccin Mocha', 'dark', catalog('Catppuccin Mocha')],
  ];
  for (const [name, scheme, tokens] of themes) {
    const marks = await page.evaluate(([mode, set]) => {
      const root = document.documentElement;
      root.removeAttribute('style');
      root.dataset.theme = mode;
      for (const [k, v] of Object.entries(set)) root.style.setProperty(k, v);
      const ctx = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true })!;
      const hex = (...layers: string[]) => {
        for (const c of layers) (ctx.fillStyle = c), ctx.fillRect(0, 0, 1, 1);
        return '#' + [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => v.toString(16).padStart(2, '0')).join('');
      };
      const page = getComputedStyle(root).getPropertyValue('--page');
      return [...document.querySelectorAll('.skipm')].map((m) => {
        const under: string[] = [];
        for (let e: Element | null = m; e; e = e.parentElement) under.unshift(getComputedStyle(e).backgroundColor);
        return { ink: hex(getComputedStyle(m).color), bg: hex(page, ...under) };
      });
    }, [scheme, tokens] as const);
    expect(marks).toHaveLength(2);
    marks.forEach((m, i) => expect.soft(contrast(m.ink, m.bg), `${name}, ${i ? 'selected' : 'plain'} row`).toBeGreaterThanOrEqual(4.5));
  }
});
