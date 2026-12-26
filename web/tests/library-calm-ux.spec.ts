// Skill Library sits below the Extensions tabs and caps its rows; the style of Auto is one control under the accounts, and Advanced follows it.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator } from '@playwright/test';
import { expect, openWindow, test } from './fixtures';
import { repo } from './leader-990';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test('the Skill Library follows the Extensions tabs and shows eight rows until asked', async ({ app, core }) => {
  const project = repo(core, 'library');
  for (let i = 0; i < 11; i++) {
    const folder = path.join(project, '.claude/skills', `skill-${String(i).padStart(2, '0')}`);
    fs.mkdirSync(folder, { recursive: true });
    fs.writeFileSync(path.join(folder, 'SKILL.md'), 'Read ' + i);
  }
  core.shell(project, 'library'); // Extensions lists skills from the active project.
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'extensions');
  const section = app.getByRole('region', { name: 'Skill Library' });
  const rows = section.locator('.lib-list li');
  await expect(section.getByRole('heading', { name: /Skill Library/ })).toBeVisible();
  await expect(rows).toHaveCount(8);
  const tabs = (await app.locator('[role="tablist"]').first().boundingBox())!;
  const box = (await section.boundingBox())!;
  expect(box.y).toBeGreaterThan(tabs.y);
  expect(box.width).toBeGreaterThan(400);
  await section.getByRole('button', { name: /Show all/ }).click();
  await expect(rows).toHaveCount(11);
  await section.getByRole('button', { name: 'Show fewer' }).click();
  await expect(rows).toHaveCount(8);
  const input = (await section.getByLabel('Local skill folder path').boundingBox())!;
  const button = (await section.getByRole('button', { name: 'Inspect folder' }).boundingBox())!;
  expect(button.x - (input.x + input.width)).toBeGreaterThanOrEqual(8);
});

test('auto_style_layout: the style is one control close under the accounts, Advanced follows it closed, and all choices are in view at each width', async ({ app, core }) => {
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'team');
  const box = async (l: Locator) => (await l.boundingBox())!;
  const choices = app.getByRole('radiogroup', { name: 'Auto style' });
  const advanced = app.locator('[data-routing-advanced]');
  await choices.getByRole('radio', { name: 'One plan' }).click();
  const fill = (name: string) => choices.locator('label').filter({ hasText: name }).evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(await fill('One plan')).not.toBe(await fill('All plans'));
  await expect(advanced).not.toHaveAttribute('open', '');
  // 640: at less, the Settings menu leaves almost no room for any page.
  for (const width of [1440, 1024, 640]) {
    await app.setViewportSize({ width, height: 900 });
    const page = await box(app.locator('.spage > .sbody'));
    const accounts = await box(app.locator('.auto-use > .scard'));
    const style = await box(choices);
    const gap = style.y - (accounts.y + accounts.height);
    expect(gap, `${width}: gap under the accounts`).toBeGreaterThanOrEqual(8);
    expect(gap, `${width}: gap under the accounts`).toBeLessThanOrEqual(12);
    expect((await box(advanced)).y, `${width}: Advanced`).toBeGreaterThan(style.y + style.height);
    for (const label of await choices.locator('label').all()) {
      const b = await box(label);
      expect(b.x, `${width}: ${await label.textContent()}`).toBeGreaterThanOrEqual(Math.max(page.x, style.x));
      expect(b.x + b.width, `${width}: ${await label.textContent()}`).toBeLessThanOrEqual(Math.min(page.x + page.width, style.x + style.width) + 0.5);
      expect(b.y + b.height, `${width}: ${await label.textContent()}`).toBeLessThanOrEqual(style.y + style.height + 0.5);
    }
  }
  // Open, the three rows keep their controls inside the card at the narrowest width.
  await advanced.locator('summary').click();
  const card = await box(advanced);
  const other = await box(app.locator('[data-row="levels"] .snm'));
  for (const label of await advanced.locator('.srow .snm').all()) expect((await box(label)).x).toBeCloseTo(other.x, 0);
  for (const control of await advanced.locator('select, input[role="switch"], button.btn').all()) {
    const b = await box(control);
    expect(b.x).toBeGreaterThanOrEqual(card.x);
    expect(b.x + b.width).toBeLessThanOrEqual(card.x + card.width + 0.5);
  }
});
