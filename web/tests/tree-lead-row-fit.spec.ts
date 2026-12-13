// Look 1117 v13 A S2-2 (third time): a working Lead's tree row read "Le…". The row is rendered node side with every part
// at once (the "!" bypass mark, the level's bars and the model and effort, the running-children pill, the [time] [mark]
// slot) in the app's own CSS, at the tree's default width (250 px). The name is the last thing to give way. The slot is the
// tree's fixed right column, so it never gives way; the pair goes down to its bars first (owner 11-28).
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import fs from 'node:fs';
import path from 'node:path';
import { expect, test } from '@playwright/test';
import { rowState } from '../src/tree';
import { WtRow } from '../src/tree/RowIcon';
import type { Session } from '../src/types';
import { makeT } from './i18n-tables';

const t = makeT('en', 'en');
const NOW = Date.now();
const CSS = ['tokens.css', 'styles.css', 'layout.css', 'keys.css', 'chrome.css', 'tree/tree.css', 'tree/rowmark.css', 'tree/tp2.css', 'lead/lead.css', 'chat/perm-chip.css'].map((f) => fs.readFileSync(path.join(import.meta.dirname, '../src', f), 'utf8')).join('\n');

// Whether a part's box is short of its own text (the ellipsis shows).
const cut = (e: Element) => e.scrollWidth > e.clientWidth;

const lead = (name: string) => {
  const s = { id: 's-lead', kind: 'claude', project: '/p', cwd: '/p', label: name, state: 'running', permission_mode: 'bypass permissions', level: 'standard', model: 'sonnet', effort: 'medium', pending: [], attention: { working: true, waiting: false, stale: false, failed: false, last_activity: NOW } } as unknown as Session;
  const state = rowState({ path: 'main:s-lead', name, sessions: [s] } as never, [s], undefined, NOW, undefined, t);
  const working = { ...s, attention: { ...s.attention, working_since: NOW - 20_000 } } as Session;
  const face = createElement('span', { className: 'face' });
  const pill = { n: 2, tone: undefined, label: '2 running agents', onOpen: () => {} };
  return renderToStaticMarkup(
    createElement('div', { className: 'sess' }, createElement('span', { className: 'wtwrap' }, createElement(WtRow, { name, state, sessionId: s.id, since: NOW - 20_000, seat: s, sessions: [working], lead: { face, ring: 'work' }, pill, t }))),
  );
};

test('lead_row_name_whole_when_working: "!", bars, model and effort, the children pill and the slot all show; the name is not cut', async ({ page }) => {
  await page.setContent(`<style>${CSS}</style><aside class="dock l" style="width:250px"><nav class="tree">${lead('Lead')}${lead('Release notes and changelog writer')}</nav></aside>`);
  const rows = page.locator('.row.wt2');
  const first = rows.nth(0);
  for (const part of ['.skipm', '.lvl', '.lvl-pair']) await expect(first.locator(part), part).toBeVisible();
  await expect(first.locator('.ic'), 'ticket 1041: a working row has no arc; its ring and time say it').toHaveCount(0);
  await expect(first.locator('.lface')).toHaveAttribute('data-ring', 'work'); // a Lead wears its face and ring, no dot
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
  // A name too long for the row is cut, but only once the pair is down to its bars.
  const second = rows.nth(1);
  expect((await fit('Release notes and changelog writer')).wraps).toBe(true);
  expect(await second.locator('.lvl-mark').evaluate((e) => Math.round(e.getBoundingClientRect().width))).toBeLessThanOrEqual(12);
});

// Ticket 995: at the tree's narrowest width (SIDEBAR_MIN, 208 px) the same row read "L…". The name wins: the pair gives
// way down to its bars (owner 11-28), and the children pill and the slot keep their place.
test('lead_row_name_whole_at_narrowest_tree: at 208 px the pair gives way, not the name', async ({ page }) => {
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
