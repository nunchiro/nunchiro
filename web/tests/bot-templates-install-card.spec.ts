// Declarative bot template gallery, InstallSheet preview, and one-card owner InstallCard approval.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, nunchiro, openWindow, test, tabStaysIn } from './fixtures';
import { repo, tokenClaude } from './leader-990';
import { makeT } from './i18n-tables';
import { contrast } from '../src/themes/derive';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

type StoredBot = { id: string; name: string; job: string };
type StoredSchedule = { id: string; paused?: boolean; run: { label: string; teammate?: string; task?: string } };

function readBots(core: Core): StoredBot[] {
  const file = path.join(core.home, 'team', 'bots.json');
  if (!fs.existsSync(file)) return [];
  return (JSON.parse(fs.readFileSync(file, 'utf8')).bots ?? []) as StoredBot[];
}

function readSchedules(core: Core): StoredSchedule[] {
  const file = path.join(core.home, 'schedules.json');
  if (!fs.existsSync(file)) return [];
  const parsed = JSON.parse(fs.readFileSync(file, 'utf8'));
  return (Array.isArray(parsed) ? parsed : (parsed.schedules ?? [])) as StoredSchedule[];
}

const NOT_CODE = ['bot-designer', 'daily-chief', 'product-strategist', 'design-director', 'media-writer', 'researcher', 'errand-runner', 'receipts-clerk'];
/** The seven that start in the project in front; a subject does not decide it. */
const IN_PROJECT = ['bug-investigation', 'dependency-updates', 'docs-sync', 'pr-manager', 'service-watcher', 'triage', 'workspace-cleanup'];

async function openBots(app: Page) {
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
  await expect(app.locator('[data-bots]')).toBeVisible();
}

test('InstallSheet installs directly and opens the new bot without a Decisions card', async ({ app, core }) => {
  tokenClaude(core);
  repo(core, 'nunchiro');
  await openWindow(app, {}, core);

  // CLI lists all 23 shipped templates cleanly as JSON.
  const cliList = JSON.parse(nunchiro(core.env, ['bot', 'templates', '--json'])) as { key: string; group: string }[];
  expect(cliList.map((t) => t.key)).toEqual([
    'bot-designer',
    'pr-manager',
    'daily-chief',
    'receipts-clerk',
    'errand-runner',
    'researcher',
    'workspace-cleanup',
    'service-watcher',
    'docs-sync',
    'triage',
    'bug-investigation',
    'dependency-updates',
    'design-director',
    'security-redteam',
    'system-architect',
    'qa-breaker',
    'perf-sre',
    'product-strategist',
    'media-writer',
    'agent-smith',
    'release-guardian',
    'ci-build-doctor',
    'migration-guardian',
  ]);

  // Open Bots -> Templates gallery.
  await openBots(app);
  await app.locator('[data-bots] [data-bots-templates]').click();
  const gallery = app.locator('[data-templates-gallery]');
  await expect(gallery).toBeVisible();
  await expect(gallery.locator('[data-template-card]')).toHaveCount(23);

  const portraits = await gallery.locator('img.tpl-card-avatar').evaluateAll((imgs) => imgs.map((img) => img.getAttribute('src')));
  expect(new Set(portraits).size).toBe(23);

  await expect(gallery.locator('.tpl-subtitle')).toContainText('23 templates');

  // Six subjects, and each template stands in exactly one of them.
  await expect(gallery.locator('[data-template-group]')).toHaveText(['All', 'Work', 'Code', 'Content', 'Research', 'Life', 'Money']);
  const subjects: Record<string, string[]> = {
    Work: ['bot-designer', 'daily-chief', 'product-strategist'],
    Content: ['design-director', 'media-writer'],
    Research: ['researcher'],
    Life: ['errand-runner'],
    Money: ['receipts-clerk'],
    Code: cliList.map((t) => t.key).filter((k) => !NOT_CODE.includes(k)),
  };
  for (const [name, keys] of Object.entries(subjects)) {
    await gallery.getByRole('tab', { name, exact: true }).click();
    await expect(gallery.locator('[data-template-card]')).toHaveCount(keys.length);
    const shown = await gallery.locator('[data-template-card]').evaluateAll((els) => els.map((el) => el.getAttribute('data-template-card')));
    expect(shown.sort()).toEqual([...keys].sort());
    for (const key of keys) {
      const card = gallery.locator(`[data-template-card="${key}"]`);
      await expect(card).toBeVisible();
      await expect(card.locator('.tpl-badge')).toHaveText(name);
      await expect
        .poll(() =>
          card.locator('img.tpl-card-avatar').evaluate((el) => {
            const i = el as HTMLImageElement;
            return { complete: i.complete, width: i.naturalWidth };
          }),
        )
        .toEqual({ complete: true, width: 256 });
    }
  }
  await gallery.locator('[data-template-pick="security-redteam"]').click();
  const redteamSheet = gallery.locator('[data-template-sheet="security-redteam"]');
  await expect(redteamSheet).toBeVisible();
  await expect(redteamSheet.locator('.tpl-badge').first()).toHaveText('Code');
  await expect(redteamSheet.locator('[data-part-kind="routine"]')).toHaveCount(1);
  await expect(redteamSheet.locator('[data-part="routine:0"] input')).not.toBeChecked();
  await expect(redteamSheet).toContainText('git log --since=yesterday');
  await redteamSheet.locator('[data-template-back]').click();

  await gallery.locator('[data-template-group="all"]').click();
  await expect(gallery.locator('[data-template-card]')).toHaveCount(23);

  // Pick daily-chief -> InstallSheet shows origin, seat, consent details, bot + skill checked, routine unchecked.
  await gallery.locator('[data-template-pick="daily-chief"]').click();
  const sheet = gallery.locator('[data-template-sheet="daily-chief"]');
  await expect(sheet).toBeVisible();
  await expect(sheet.locator('[data-install-origin="builtin"]')).toBeVisible();
  await expect(sheet.locator('[data-install-seat="chief"]')).toBeVisible();
  await expect(sheet.locator('[data-install-details]')).toBeVisible();
  await sheet.locator('[data-install-details] summary').click();
  await expect(sheet.locator('[data-install-detail="grants"]')).toBeVisible();
  await expect(sheet.locator('[data-install-grant="home_connectors"]')).toContainText('Mail / Calendar');
  await expect(sheet.locator('[data-part="bot"] input[type="checkbox"]')).toBeChecked();
  await expect(sheet.locator('[data-part="skill:brief-style"] input[type="checkbox"]')).toBeChecked();
  const sheetRoutine = sheet.locator('[data-part="routine:0"]');
  await expect(sheetRoutine.locator('input[type="checkbox"]')).not.toBeChecked();
  await expect(sheetRoutine.locator('.tpl-off-badge')).toBeVisible();

  await expect(sheet.locator('[data-template-stage]')).toHaveText('Install');
  await sheet.locator('[data-template-stage]').click();
  await expect(gallery).toHaveCount(0);
  await expect.poll(() => readBots(core).length).toBe(1);
  const bot = readBots(core)[0]!;
  await expect(app.locator(`[data-bot-page="${bot.id}"]`)).toBeVisible();
  expect(readSchedules(core)).toHaveLength(0);
  expect(fs.existsSync(path.join(core.home, 'team', bot.id, 'skills', 'brief-style', 'SKILL.md'))).toBe(true);
  await app.keyboard.press('Escape');
  await app.locator('#icon-decisions').click();
  await expect(app.locator('.dw')).toBeVisible();
  await expect(app.locator('[data-install-card]')).toHaveCount(0);
});

test('bot_templates_gallery_stage_refuse_and_approve: staged installs write nothing until yes and install routines paused', async ({ app, core }) => {
  await openWindow(app, {}, core);
  nunchiro(core.env, ['bot', 'install', 'morning-chief', '--json']);
  expect(readBots(core)).toHaveLength(0);
  expect(readSchedules(core)).toHaveLength(0);
  expect(fs.existsSync(path.join(core.home, 'skills', 'brief-style', 'SKILL.md'))).toBe(false);

  const icon = app.locator('#icon-decisions');
  await expect(icon.locator('.wdot')).toBeVisible();
  await icon.click();

  const card = app.locator('.dw [data-install-card="daily-chief"]');
  await expect(card).toBeVisible();
  await expect(card.locator('[data-install-origin="builtin"]')).toBeVisible();
  await expect(card.locator('[data-install-seat="chief"]')).toBeVisible();
  await card.locator('[data-install-details] summary').click();
  await expect(card.locator('[data-install-detail="grants"]')).toBeVisible();
  await expect(card.locator('[data-install-grant="home_connectors"]')).toContainText('Mail / Calendar');
  await expect(card.locator('[data-install-detail="soul"]')).toContainText('crisp morning briefing');
  await expect(card.locator('.tpl-badge').first()).toHaveText('Work');
  await expect(card.locator('[data-part="bot"] input[type="checkbox"]')).toBeChecked();
  await expect(card.locator('[data-part="skill:brief-style"] input[type="checkbox"]')).toBeChecked();
  await expect(card.locator('[data-part="routine:0"] input[type="checkbox"]')).not.toBeChecked();

  // Refusing ("Not now") removes the card and writes nothing.
  await card.locator('[data-act="not-now"]').click();
  await expect(card).toHaveCount(0);
  expect(readBots(core)).toHaveLength(0);
  expect(readSchedules(core)).toHaveLength(0);
  expect(fs.existsSync(path.join(core.home, 'skills', 'brief-style', 'SKILL.md'))).toBe(false);

  // Stage again via CLI `nunchiro bot install daily-chief --json`, opt into routine on the card, and approve.
  const staged = JSON.parse(nunchiro(core.env, ['bot', 'install', 'daily-chief', '--json'])) as {
    item: string;
    installed: boolean;
  };
  expect(staged.installed).toBe(false);
  expect(readBots(core)).toHaveLength(0);

  await expect(card).toBeVisible();
  await card.locator('[data-part="routine:0"] input[type="checkbox"]').check();
  await expect(card.locator('[data-part="routine:0"] input[type="checkbox"]')).toBeChecked();
  await card.locator('[data-act="install"]').click();
  await expect(card).toHaveCount(0);

  // Verify bot, SOUL.md, reach.json, bot-scoped skill (not global), and paused routine are written cleanly.
  await expect.poll(() => readBots(core).length).toBe(1);
  const bot = readBots(core)[0]!;
  expect(bot.name).toBe('Daily Chief');
  expect(fs.readFileSync(path.join(core.home, 'team', bot.id, 'SOUL.md'), 'utf8')).toContain('crisp morning briefing');
  const reach = JSON.parse(fs.readFileSync(path.join(core.home, 'team', bot.id, 'reach.json'), 'utf8')) as {
    v: number;
    private: boolean;
  };
  expect(reach.v).toBe(1);
  expect(reach.private).toBe(true);
  expect(fs.readFileSync(path.join(core.home, 'team', bot.id, 'skills', 'brief-style', 'SKILL.md'), 'utf8')).toContain('brief-style');
  expect(fs.existsSync(path.join(core.home, 'skills', 'brief-style', 'SKILL.md'))).toBe(false);

  const schedules = readSchedules(core);
  expect(schedules).toHaveLength(1);
  expect(schedules[0]!.paused).toBe(true);
  expect(schedules[0]!.run.teammate).toBe(bot.id);
  expect(schedules[0]!.run.label).toBe('Daily Chief');
  expect(schedules[0]!.run.task).toContain('morning brief');
});

test('bot_import_install_card_requires_review_all: shows dropped files, full SOUL.md, and keeps Yes disabled until ticked', async ({ app, core }) => {
  tokenClaude(core);
  await openWindow(app, {}, core);

  const srcDir = path.join(core.home, 'imported-writer');
  fs.mkdirSync(path.join(srcDir, 'hooks'), { recursive: true });
  fs.writeFileSync(path.join(srcDir, 'SOUL.md'), 'You edit technical drafts cleanly.\n');
  fs.writeFileSync(path.join(srcDir, 'TOOLS.md'), 'ignored tools\n');
  fs.writeFileSync(path.join(srcDir, '.mcp.json'), '{}\n');
  fs.writeFileSync(path.join(srcDir, 'hooks', 'pre.sh'), '#!/bin/sh\necho nope\n');

  const staged = JSON.parse(nunchiro(core.env, ['bot', 'import', srcDir, '--json'])) as {
    item: string;
    installed: boolean;
    imported: boolean;
    dropped: string[];
  };
  expect(staged.installed).toBe(false);
  expect(staged.imported).toBe(true);
  expect(staged.dropped).toEqual(expect.arrayContaining(['.mcp.json', 'TOOLS.md', 'hooks/', 'hooks/pre.sh']));
  expect(readBots(core)).toHaveLength(0);

  const icon = app.locator('#icon-decisions');
  await expect(icon.locator('.wdot')).toBeVisible();
  await icon.click();

  const card = app.locator('.dw [data-install-card="imported-writer"]');
  await expect(card).toBeVisible();
  await expect(card.locator('[data-install-dropped]')).toBeVisible();
  await expect(card.locator('[data-install-dropped] .tpl-label')).toContainText('4');
  await expect(card.locator('[data-install-dropped]')).toContainText('TOOLS.md');
  await expect(card.locator('[data-install-dropped]')).toContainText('.mcp.json');
  await expect(card.locator('[data-install-dropped]')).toContainText('hooks/pre.sh');
  await expect(card.locator('[data-install-detail="soul"]')).toBeVisible();
  await expect(card.locator('[data-install-detail="soul"]')).toContainText('You edit technical drafts cleanly.');

  const reviewBox = card.locator('[data-install-review-all] input[type="checkbox"]');
  const installBtn = card.locator('[data-act="install"]');
  await expect(reviewBox).not.toBeChecked();
  await expect(installBtn).toBeDisabled();

  await reviewBox.check();
  await expect(installBtn).toBeEnabled();
  await installBtn.click();
  await expect(card).toHaveCount(0);

  await expect.poll(() => readBots(core).length).toBe(1);
  const bot = readBots(core)[0]!;
  expect(fs.readFileSync(path.join(core.home, 'team', bot.id, 'SOUL.md'), 'utf8')).toContain('You edit technical drafts cleanly.');

  // Over-cap dropped list reports the real dropped total (70), excluding the "and 6 more" marker.
  const manyDir = path.join(core.home, 'many-dropped');
  fs.mkdirSync(manyDir, { recursive: true });
  fs.writeFileSync(path.join(manyDir, 'SOUL.md'), 'Concise helper.\n');
  for (let i = 0; i < 70; i += 1) {
    fs.writeFileSync(path.join(manyDir, `extra-${String(i).padStart(3, '0')}.txt`), 'ignored\n');
  }
  const manyStaged = JSON.parse(nunchiro(core.env, ['bot', 'import', manyDir, '--json'])) as {
    dropped: string[];
  };
  expect(manyStaged.dropped).toHaveLength(65);
  expect(manyStaged.dropped[manyStaged.dropped.length - 1]).toBe('and 6 more');

  const manyCard = app.locator('.dw [data-install-card="many-dropped"]');
  await expect(manyCard).toBeVisible();
  await expect(manyCard.locator('[data-install-dropped] .tpl-label')).toContainText('70');
  await expect(manyCard.locator('[data-install-dropped]')).toContainText('and 6 more');
});

test('modal_focus_template_gallery: Escape closes at once, Tab stays inside, focus goes back to the opener; the chosen filter reads at 4.5:1', async ({ app, core }) => {
  tokenClaude(core);
  await openWindow(app, {}, core);
  await openBots(app);
  const opener = app.locator('[data-bots] [data-bots-templates]');
  const gallery = app.locator('[data-templates-gallery]');
  await opener.focus();
  await app.keyboard.press('Enter');
  await expect(gallery.locator('[data-template-card]')).toHaveCount(23);
  await expect(gallery).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(gallery).toHaveCount(0);
  await expect(opener).toBeFocused();

  await app.keyboard.press('Enter');
  await expect(gallery.locator('[data-template-card]')).toHaveCount(23);
  await tabStaysIn(app, gallery);
  // The sheet replaces the focused card: Escape still reaches the dialog and goes back to the list.
  await gallery.locator('[data-template-pick="daily-chief"]').focus();
  await app.keyboard.press('Enter');
  await expect(gallery.locator('[data-template-sheet="daily-chief"]')).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(gallery.locator('[data-template-card]')).toHaveCount(23);

  for (const scheme of ['light', 'dark'] as const) {
    await app.emulateMedia({ colorScheme: scheme });
    const [fg, bg] = await gallery.locator('[data-template-group="all"]').evaluate((el) => {
      // Canvas composites each translucent layer as the screen does, from the page's own surface up to the pill.
      const ctx = document.createElement('canvas').getContext('2d')!;
      const stack: Element[] = [];
      for (let e: Element | null = el; e; e = e.parentElement) stack.unshift(e);
      const hex = () => '#' + [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => v.toString(16).padStart(2, '0')).join('');
      for (const e of stack) ((ctx.fillStyle = getComputedStyle(e).backgroundColor), ctx.fillRect(0, 0, 1, 1));
      const under = hex();
      ctx.fillStyle = getComputedStyle(el).color;
      ctx.fillRect(0, 0, 1, 1);
      return [hex(), under];
    });
    expect(contrast(fg, bg), `${scheme}: ${fg} on ${bg}`).toBeGreaterThanOrEqual(4.5);
  }
  await gallery.getByRole('button', { name: 'Close' }).click();
  await expect(gallery).toHaveCount(0);
});

test('project install toast only stages delegation until the owner confirms', async ({ app, core }) => {
  const place = repo(core, 'notes');
  core.shell(place, 'notes');
  await openWindow(app, {}, core);
  await openBots(app);
  await app.locator('[data-bots] [data-bots-templates]').click();
  await app.locator('[data-template-pick="release-guardian"]').click();
  const sheet = app.locator('[data-template-sheet="release-guardian"]');
  await sheet.locator('select').selectOption(place);
  await sheet.locator('[data-template-stage]').click();
  const action = app.getByRole('button', { name: 'Let Lead use it for reviews here' });
  await expect(action).toBeVisible();
  // The action is a real button, not the toast's quiet close style (no fill, muted text).
  expect(await action.evaluate((el) => getComputedStyle(el).backgroundColor)).not.toBe('rgba(0, 0, 0, 0)');
  const file = path.join(core.home, 'team', readBots(core)[0]!.id, 'delegation.json');
  await expect(app.getByText('Pinned skills', { exact: false })).toHaveCount(0);
  await action.click();
  await expect(app.getByText('Allow review delegation in ' + place + '?')).toBeVisible();
  expect(fs.existsSync(file)).toBe(false);
  // Advanced is the last card of Bot Settings, after Models and limits; its buttons keep 8 px between them.
  const cards = app.locator('[data-bots] details.bot-card');
  await expect(cards.last()).toHaveClass(/bot-adv/);
  const advanced = app.locator('details.bot-adv');
  const box = async (name: string) => (await advanced.getByRole('button', { name, exact: true }).boundingBox())!;
  const apply = await box('Apply');
  const cancel = await box('Cancel');
  expect(cancel.x - (apply.x + apply.width)).toBeGreaterThanOrEqual(8);
  expect(await advanced.getByRole('switch').evaluate((el) => getComputedStyle(el).appearance)).toBe('none');
  expect(await advanced.locator('.sd-diff').evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await app.getByRole('button', { name: 'Apply', exact: true }).click();
  await expect.poll(() => fs.existsSync(file)).toBe(true);
  expect(JSON.parse(fs.readFileSync(file, 'utf8'))).toMatchObject({ enabled: true, reviews_only: true, project: place });
});

test('Advanced: the chevron turns down when open, and the confirm card scrolls into view', async ({ app, core }) => {
  const place = repo(core, 'notes');
  core.shell(place, 'notes');
  await app.setViewportSize({ width: 1100, height: 520 });
  await openWindow(app, {}, core);
  await openBots(app);
  await app.locator('[data-bots] [data-bots-templates]').click();
  await app.locator('[data-template-pick="release-guardian"]').click();
  const sheet = app.locator('[data-template-sheet="release-guardian"]');
  await sheet.locator('select').selectOption(place);
  await sheet.locator('[data-template-stage]').click();
  const advanced = app.locator('details.bot-adv');
  const chevron = advanced.locator('> summary svg');
  await expect(advanced).not.toHaveAttribute('open', /.*/);
  expect(await chevron.evaluate((el) => getComputedStyle(el).transform)).toBe('none');
  await advanced.locator('> summary').click();
  await expect(advanced).toHaveAttribute('open', '');
  await expect
    .poll(async () => (await chevron.evaluate((el) => new DOMMatrix(getComputedStyle(el).transform).b)).toFixed(2))
    .toBe('1.00');
  const toggle = advanced.getByRole('switch');
  await expect(toggle).toBeVisible();
  await toggle.evaluate((el) => el.scrollIntoView({ block: 'end' }));
  await toggle.click();
  const review = advanced.locator('.bot-adv-review');
  await expect(review).toBeVisible();
  await expect(review.locator('p')).toBeInViewport({ ratio: 1 });
  await expect(advanced.getByRole('button', { name: 'Apply' })).toBeInViewport({ ratio: 1 });
  await expect(advanced.locator('.bot-acts').getByRole('button', { name: 'Cancel' })).toBeInViewport({ ratio: 1 });
});

test('templates_place_does_not_follow_the_group: seven start in the project in front, the others in Home', async ({ app, core }) => {
  const place = repo(core, 'notes');
  core.shell(place, 'notes');
  await openWindow(app, {}, core);
  await openBots(app);
  await app.locator('[data-bots] [data-bots-templates]').click();
  const gallery = app.locator('[data-templates-gallery]');
  await expect(gallery.locator('[data-template-card]')).toHaveCount(23);
  const inProject: string[] = [];
  for (const key of await gallery.locator('[data-template-card]').evaluateAll((els) => els.map((el) => el.getAttribute('data-template-card')!))) {
    await gallery.locator(`[data-template-pick="${key}"]`).click();
    const sheet = gallery.locator(`[data-template-sheet="${key}"]`);
    const value = await sheet.locator('select').inputValue();
    if (value) {
      expect(value).toBe(place);
      inProject.push(key);
    }
    await sheet.locator('[data-template-back]').click();
  }
  expect(inProject.sort()).toEqual(IN_PROJECT);
});

test('template_groups_korean: the six names in Korean', () => {
  const t = makeT('ko', 'ko');
  const names = ['work', 'code', 'content', 'research', 'life', 'money'].map((g) => t(`templates.group.${g}` as never));
  expect(names).toEqual(['업무', '개발', '콘텐츠', '리서치', '생활', '돈']);
});

test('template_groups_unknown: a group word the window does not know shows no label, not a raw key', async ({ app, core }) => {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      if (typeof m !== 'string') return ws.send(m);
      const msg = JSON.parse(m);
      const list = msg.response?.Ok?.templates as { key: string; group: string }[] | undefined;
      if (list) list.find((x) => x.key === 'triage')!.group = 'coding';
      ws.send(list ? JSON.stringify(msg) : m);
    });
  });
  await openWindow(app, {}, core);
  await openBots(app);
  await app.locator('[data-bots] [data-bots-templates]').click();
  const gallery = app.locator('[data-templates-gallery]');
  await expect(gallery.locator('[data-template-card="qa-breaker"] .tpl-badge')).toHaveText('Code');
  await expect(gallery.locator('[data-template-card="triage"]')).toBeVisible();
  await expect(gallery.locator('[data-template-card="triage"] .tpl-badge')).toHaveCount(0);
  await gallery.locator('[data-template-pick="triage"]').click();
  await expect(gallery.locator('[data-template-sheet="triage"]')).toBeVisible();
  await expect(gallery.getByText('templates.group.')).toHaveCount(0);
});
