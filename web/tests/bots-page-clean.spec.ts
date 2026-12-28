// The Bots page shows bots only (locked mockup, states "Bots"): its two groups are named for who is in them, a setting with
// one possible value is text and not a menu, and Settings > Bots is a second way to the same page, not a second editor.
// A real core; the roster is written to its home as in bots-1168.spec.ts.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, test } from './fixtures';
import { en, es, fr, ja, ko, pt, zhHans, zhHant } from '../src/i18n/areas/bots';
import { mates, repo, tokenClaude } from './leader-990';
import { closeModal, openSettings } from './settings-modal';
import { add } from './schedules-seed';
import { goPage } from './settings-nav';

/** A Chief, a Lead of one project, and two bots with no seat. */
async function office(app: Page, core: Core) {
  tokenClaude(core);
  const project = repo(core, 'alpha');
  mates(core, [
    { id: 'bot-mina', name: 'Mina', lead: true },
    { id: 'bot-dalsu', name: 'Dalsu', project, lead: true },
    { id: 'bot-ori', name: 'Ori', project },
    { id: 'bot-bom', name: 'Bom' },
  ]);
  await openWindow(app, {}, core);
}
/** The Bots window, from the button of Settings > Model routing. */
async function botsWindow(app: Page) {
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  const view = app.getByRole('dialog', { name: 'Bots' }).locator('[data-bots]');
  await expect(view).toBeVisible();
  return view;
}
const memory = (core: Core) => (JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features?.['team.memory'] ?? {}) as { model?: string; every?: number };

test('bots_page_group_names: the groups say who is in them, and no group is named for a role', async ({ app, core }) => {
  await office(app, core);
  const view = await botsWindow(app);
  const names = (group: string) => view.getByRole('region', { name: group, exact: true }).locator('[data-bot] .bot-name .wordcut').allTextContents();
  await expect(view.getByRole('region', { name: 'Chief and Leads', exact: true })).toBeVisible();
  expect((await names('Chief and Leads')).sort()).toEqual(['Dalsu', 'Mina']);
  expect((await names('Other bots')).sort()).toEqual(['Bom', 'Ori']);
  await expect(view).not.toContainText('With a role');
  await expect(view).not.toContainText('No role');
});

test('bots_page_group_names_in_every_language: the Korean names are the approved ones, and no language keeps the old pair', () => {
  expect([ko['bots.group.seat'], ko['bots.group.none']]).toEqual(['Chief와 Lead', '다른 봇']);
  const old: Record<string, string[]> = {
    en: ['With a role', 'No role'],
    ja: ['席あり', '席なし'],
    zhHans: ['在岗', '未在岗'],
    zhHant: ['有職位', '沒有職位'],
    es: ['En un puesto', 'Sin puesto'],
    fr: ['À un poste', 'Sans poste'],
    pt: ['Em um posto', 'Sem posto'],
  };
  for (const [lang, table] of Object.entries({ en, ja, zhHans, zhHant, es, fr, pt })) {
    expect.soft(old[lang], lang).not.toContain(table['bots.group.seat']);
    expect.soft(old[lang], lang).not.toContain(table['bots.group.none']);
  }
});

test('tidy_agent_is_text: the agent of the night tidy is text, and the model menu beside it still saves', async ({ app, core }) => {
  await office(app, core);
  const view = await botsWindow(app);
  const fold = view.locator('[data-bots-memory]');
  await fold.locator('summary').click();
  await expect(fold.getByRole('switch', { name: 'Night tidy' })).toBeVisible();
  const model = fold.getByRole('combobox', { name: 'Model' });
  await model.selectOption('sonnet');
  await expect.poll(() => memory(core).model).toBe('sonnet');
  // The one agent that can tidy is named, and nothing there looks like a choice.
  await expect(fold.locator('[data-tidy-agent]')).toHaveText('Claude');
  await expect(fold.getByRole('combobox')).toHaveCount(1);
});

test('settings_bots_opens_the_same_page: Settings > Bots shows the groups, a bot\'s page and the shared memory settings of the Bots window', async ({ app, core }) => {
  await office(app, core);
  const rows = (page: ReturnType<Page['locator']>) => page.locator('.bot-row').evaluateAll((els) => els.map((e) => [e.closest('[data-bots-group]')?.getAttribute('data-bots-group'), e.getAttribute('data-bot'), e.textContent]));
  const inWindow = await botsWindow(app);
  await expect(inWindow.locator('.bot-row')).toHaveCount(4);
  const before = await rows(inWindow);
  await closeModal(app);

  await openSettings(app);
  await expect(app.locator('.settings > nav').getByRole('group', { name: 'Agents' }).locator('button[data-page="bots"]')).toHaveCount(1);
  await goPage(app, 'bots');
  const page = app.locator('.settings [data-bots]');
  await expect(page.locator('.bot-row')).toHaveCount(4);
  expect(await rows(page)).toEqual(before);
  // The same settings: a change here is the stored one, and the window shows it.
  const fold = page.locator('[data-bots-memory]');
  await fold.locator('summary').click();
  await fold.getByRole('radio', { name: 'Every 3 nights' }).click();
  await expect.poll(() => memory(core).every).toBe(3);
  // A bot opens in place, and the way back keeps the reader in Settings.
  await page.locator('[data-bot="bot-bom"]').click();
  await expect(app.locator('.settings [data-bot-page="bot-bom"] h2')).toBeFocused();
  await app.locator('.settings .bot-back').click();
  await expect(app.locator('.settings .bot-row[data-bot="bot-bom"]')).toBeFocused();
  await closeModal(app);
  const again = (await botsWindow(app)).locator('[data-bots-memory]');
  await again.locator('summary').click();
  await expect(again.getByRole('radio', { name: 'Every 3 nights' })).toBeChecked();
});

test('settings_bots_schedules: Open Schedules on a bot of Settings > Bots closes Settings and shows the schedules', async ({ app, core }) => {
  await office(app, core);
  await openSettings(app);
  await goPage(app, 'bots');
  await app.locator('.settings [data-bot="bot-bom"]').click();
  await app.locator('.settings').getByRole('button', { name: 'Open Schedules' }).click();
  await expect(app.getByRole('dialog', { name: 'Settings' })).toHaveCount(0);
  await expect(app.locator('.schedv')).toBeVisible();
  // One schedule of the bot opens on its own row.
  const brief = add(core, { teammate: 'bot-bom', task: 'Morning brief' }, '09:00');
  await openSettings(app);
  await goPage(app, 'bots');
  await app.locator('.settings [data-bot="bot-bom"]').click();
  await app.locator(`.settings [data-bot-schedule="${brief.id}"]`).click();
  await expect(app.getByRole('dialog', { name: 'Settings' })).toHaveCount(0);
  await expect(app.locator(`.schedv [data-schedule="${brief.id}"] .sched-go`)).toBeFocused();
});

test('settings_bots_reset_focus: a reset puts the focus on the choice that is now chosen, so Space changes nothing', async ({ app, core }) => {
  await office(app, core);
  await openSettings(app);
  await goPage(app, 'bots');
  const fold = app.locator('.settings [data-bots-memory]');
  await fold.locator('summary').click();
  const days = fold.getByRole('radiogroup', { name: 'Keep saved copies' });
  await days.getByRole('radio', { name: '90 days' }).click(); // neither the first choice nor the default
  await expect.poll(() => (memory(core) as { keep_days?: number }).keep_days).toBe(90);
  await fold.getByRole('button', { name: 'Reset Keep saved copies to default' }).focus();
  await app.keyboard.press('Enter');
  await expect(days.getByRole('radio', { name: '30 days' })).toBeChecked();
  await expect(days.getByRole('radio', { name: '30 days' })).toBeFocused();
  await app.keyboard.press('Space');
  await expect.poll(() => (memory(core) as { keep_days?: number }).keep_days).toBe(30);
  await expect(days.getByRole('radio', { name: '30 days' })).toBeChecked();
});

test('settings_bots_search: the Settings search finds each row of Memory for every bot and opens it', async ({ app, core }) => {
  await office(app, core);
  await openSettings(app);
  for (const name of ['Night tidy', 'Tidy runs on', 'Search past conversations', 'Keep saved copies']) {
    await goPage(app, 'general');
    const search = app.locator('.settings > nav').getByRole('searchbox', { name: 'Search settings' });
    await search.fill(name);
    const hit = app.locator('.smatches .smatch').filter({ hasText: new RegExp(`^${name} ·`) });
    await expect(hit, name).toHaveCount(1);
    await hit.click();
    await expect(app.locator('#snav-bots')).toHaveAttribute('aria-current', 'page');
    const row = app.locator('.settings [data-bots-memory] .srow[data-found]');
    await expect(row.locator('.snm > span').first()).toHaveText(name);
    expect(await row.evaluate((r) => r.contains(document.activeElement)), name).toBe(true);
    await search.fill('');
  }
});

test('settings_bots_smallest_window: at the smallest app window every Settings row can be reached and says its name, and Settings > Bots cuts nothing at the side', async ({ app, core }) => {
  await office(app, core);
  await app.setViewportSize({ width: 900, height: 560 }); // the app's own minimum (app/src-tauri/src/main.rs)
  await openSettings(app);
  await goPage(app, 'bots');
  const nav = app.locator('.settings > nav button[data-page]');
  const ids = await nav.evaluateAll((els) => els.map((e) => e.getAttribute('data-page')));
  expect(ids).toContain('bots');
  expect(ids.at(-1)).toBe('about');
  const cut: (string | null)[] = [];
  for (let i = 0; i < ids.length; i++) {
    await nav.nth(i).scrollIntoViewIfNeeded();
    await expect(nav.nth(i), `${ids[i]} in reach`).toBeInViewport({ ratio: 1 });
    const name = nav.nth(i).locator('.lab');
    expect(await nav.nth(i).getAttribute('title'), `${ids[i]} whole name in its tooltip`).toContain((await name.textContent())!);
    if (await name.evaluate((l) => l.scrollWidth > l.clientWidth)) cut.push(ids[i]);
  }
  // "Permissions & Approvals" was cut at this width before the Bots page came; no other name is.
  expect(cut.filter((id) => id !== 'approvals')).toEqual([]);
  await app.locator('.settings [data-bots-memory] > summary').click();
  await expect(app.locator('.settings [data-tidy-codex]')).toBeVisible();
  // Nothing reaches past the page's right edge, and the page does not scroll sideways.
  const past = await app.locator('.settings .spage').evaluate((page) => {
    const right = page.getBoundingClientRect().left + page.clientWidth;
    const out = [...page.querySelectorAll<HTMLElement>('[data-bots] *')].filter((e) => e.getClientRects().length && !e.closest('.wordcut, .sr, svg') && e.getBoundingClientRect().right > right + 1);
    return { side: page.scrollWidth - page.clientWidth, out: out.map((e) => e.className || e.tagName) };
  });
  expect(past).toEqual({ side: 0, out: [] });
});
