// Skill Library sits below the Extensions tabs and caps its rows; the staffing presets have room and a chosen state.
import fs from 'node:fs';
import path from 'node:path';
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

test('staffing presets keep 8 px apart and show the chosen one', async ({ app, core }) => {
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'team');
  const style = app.getByRole('region', { name: 'Staffing style' });
  const [balanced, one, all] = ['Balanced', 'One plan', 'All plans'].map((name) => style.getByRole('button', { name }));
  await one!.click();
  await expect(one!).toHaveAttribute('aria-pressed', 'true');
  const a = (await balanced!.boundingBox())!;
  const b = (await one!.boundingBox())!;
  const c = (await all!.boundingBox())!;
  const gaps = [Math.abs(b.x - (a.x + a.width)), Math.abs(c.x - (b.x + b.width))];
  for (const g of gaps) expect(g).toBeGreaterThanOrEqual(8);
  const fill = (l: typeof one) => l!.evaluate((el) => getComputedStyle(el).backgroundColor);
  expect(await fill(one)).not.toBe(await fill(all));
});
