// Design lint ratchets: regression guards for visual-craft anti-patterns in the composer menu and Needs-You tray.
import type { Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { type Core, expect, openWindow, test } from './fixtures';
import { injectPending, item } from './agent-pane';

const SETTINGS_KEY = 'nunchiro.settings.v1';

const put = (dir: string, rel: string, text: string) => {
  fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
  fs.writeFileSync(path.join(dir, rel), text);
};

function setupComposerProject(core: Core, name = 'design-lint-demo') {
  const p = core.project(name);
  execFileSync('git', ['init', '-q'], { cwd: p });
  put(p, '.claude/commands/ship.md', '# ship\n');
  put(p, '.claude/skills/tdd-lite/SKILL.md', '# tdd-lite\n');
  put(p, 'README.md', '# readme\n');
  return core.cli('session', 'start', '--kind', 'claude', '--project', p, '--label', 'claude', '--model', 'never').session as { id: string };
}

const agent = (core: Core, label: string) => core.agent(core.project('agents'), label, 'never-created');

const openTab = async (page: Page, id: string) => {
  await page.locator(`.tab[data-tab="${id}"]`).click();
  await expect(page.locator(`.chat[data-session="${id}"]`)).toBeVisible();
};

const tray = (page: Page) => page.locator('[data-needs-you-tray]');

function boxesOverlap(a: { x: number; y: number; width: number; height: number }, b: { x: number; y: number; width: number; height: number }): number {
  const ox = Math.max(0, Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x));
  const oy = Math.max(0, Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y));
  return ox * oy;
}

test('composer_menu_hint_never_fixed_and_zero_pill_overlap_en_and_ko', async ({ app, core }) => {
  setupComposerProject(core);
  await openWindow(app, {}, core);

  const checkMenuHint = async (locale: 'en' | 'ko') => {
    const ta = app.locator('.cbox textarea:not(.hoff-edit)').first();
    await ta.click();
    await ta.fill('');
    await ta.pressSequentially('/');
    const menu = app.locator('.composer-menu');
    await expect(menu).toBeVisible();

    const pills = menu.locator('.pills');
    const allPill = pills.locator('.pill[aria-selected="true"]').first();
    const hint = pills.locator(':scope > span').first();
    await expect(allPill).toBeVisible();
    await expect(hint).toBeVisible();

    const pos = await hint.evaluate((el) => getComputedStyle(el).position);
    expect(pos, `${locale}: composer menu hint must not compute to position: fixed`).not.toBe('fixed');

    const anyFixed = await menu.evaluate((root) =>
      Array.from(root.querySelectorAll('*')).some((el) => getComputedStyle(el).position === 'fixed'),
    );
    expect(anyFixed, `${locale}: no descendant inside .composer-menu may compute to position: fixed`).toBe(false);

    const pillBox = (await allPill.boundingBox())!;
    const hintBox = (await hint.boundingBox())!;
    expect(boxesOverlap(pillBox, hintBox), `${locale}: menu hint overlaps selected All pill`).toBe(0);
    expect(hintBox.x, `${locale}: menu hint should sit to the right of the All pill`).toBeGreaterThanOrEqual(pillBox.x + pillBox.width - 0.5);

    await ta.press('Escape');
    await expect(menu).toHaveCount(0);
  };

  await checkMenuHint('en');

  // Switch locale to Korean and verify the same invariant holds.
  await app.evaluate(
    (k) => localStorage.setItem(k, JSON.stringify({ ...JSON.parse(localStorage.getItem(k) ?? '{}'), language: 'ko' })),
    SETTINGS_KEY,
  );
  await app.reload();
  await expect(app.locator('html')).toHaveAttribute('lang', 'ko');
  await expect(app.locator('.cbox textarea:not(.hoff-edit)').first()).toBeVisible();

  await checkMenuHint('ko');
});

test('needs_you_tray_qcard_btn_fits_without_vertical_clip_and_zero_layout_shift', async ({ app, core }) => {
  const a = agent(core, 'alpha');
  const b = agent(core, 'beta');
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);

  await expect(tray(app)).toBeVisible();
  const emptyTray = (await tray(app).boundingBox())!;
  expect(emptyTray.height).toBeGreaterThanOrEqual(24);

  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), text: 'Run npm test?', actionable: true }];
  state.push();

  const card = tray(app).locator('.qcard[data-item]').first();
  await expect(card).toBeVisible({ timeout: 10_000 });

  const populatedTray = (await tray(app).boundingBox())!;
  expect(Math.round(populatedTray.y), 'tray top must not shift on arrival').toBe(Math.round(emptyTray.y));
  expect(Math.round(populatedTray.height), 'tray height must not shift on arrival').toBe(Math.round(emptyTray.height));

  const cardBox = (await card.boundingBox())!;
  const cardBorders = await card.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { top: parseFloat(cs.borderTopWidth) || 0, bottom: parseFloat(cs.borderBottomWidth) || 0 };
  });
  const innerTop = cardBox.y + cardBorders.top;
  const innerBottom = cardBox.y + cardBox.height - cardBorders.bottom;
  const openBtn = card.locator('.btn.qopen');
  await expect(openBtn).toBeVisible();
  const btnBox = (await openBtn.boundingBox())!;

  expect(btnBox.y, 'Open button top clipped by .qcard inner box').toBeGreaterThanOrEqual(innerTop - 0.25);
  expect(btnBox.y + btnBox.height, 'Open button bottom clipped by .qcard inner box').toBeLessThanOrEqual(innerBottom + 0.25);
});

test('needs_you_tray_long_korean_who_truncates_preserving_what_and_open_btn', async ({ app, core }) => {
  const a = agent(core, 'alpha');
  const longKoreanName = '한국어긴세션이름테스트프로젝트실행환경검증및디자인린트자동화시나리오확인용아주긴세션라벨예시입니다추가문자열열글자더추가함';
  expect(longKoreanName.length).toBeGreaterThanOrEqual(60);
  const b = agent(core, longKoreanName);
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);

  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), text: 'Run workspace verification suite and report results?', actionable: true }];
  state.push();

  const card = tray(app).locator('.qcard[data-item]').first();
  await expect(card).toBeVisible({ timeout: 10_000 });

  const who = card.locator('.who');
  const what = card.locator('.what');
  const openBtn = card.locator('.btn.qopen');

  const whoStyle = await who.evaluate((el) => {
    const cs = getComputedStyle(el);
    return { overflow: cs.overflow, textOverflow: cs.textOverflow, whiteSpace: cs.whiteSpace };
  });
  expect(whoStyle.overflow).toBe('hidden');
  expect(whoStyle.textOverflow).toBe('ellipsis');

  const cardBox = (await card.boundingBox())!;
  const whoBox = (await who.boundingBox())!;
  const whatBox = (await what.boundingBox())!;
  const openBox = (await openBtn.boundingBox())!;

  expect(whoBox.width, '.qcard .who must not exceed 35% of card width').toBeLessThanOrEqual(cardBox.width * 0.35 + 1);
  expect(whatBox.width, '.qcard .what must retain meaningful readable width').toBeGreaterThanOrEqual(100);
  expect(openBox.width, 'Open button must have positive visible width').toBeGreaterThan(20);
  expect(openBox.x + openBox.width, 'Open button must stay completely inside .qcard').toBeLessThanOrEqual(cardBox.x + cardBox.width + 0.5);
});
