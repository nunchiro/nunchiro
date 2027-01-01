// Project notes tab: hides the old Roadmap card and collapses the top grid when the project's Board has a road,
// while keeping the old Roadmap card intact for projects without a road.
import { expect, openWindow, test } from './fixtures';

test('Project Notes hides the old Roadmap card when the Board has a road and keeps it otherwise', async ({ app, core }) => {
  const plain = core.project('plain-notes');
  const planned = core.project('road-notes');
  core.shell(plain, 'plain-sh');
  core.shell(planned, 'road-sh');
  expect(core.windowAsk({ op: 'notes', what: 'on', project: plain })).toHaveProperty('Ok');
  expect(core.windowAsk({ op: 'notes', what: 'on', project: planned })).toHaveProperty('Ok');
  core.run(['task', 'roadmap', '1. Legacy milestone · open', '--project', plain]);
  core.run(['task', 'roadmap', '1. Old milestone · open', '--project', planned]);
  core.cli('task', 'road', '--project', planned, '--json', 'stage', 'add', 'Now');

  await openWindow(app);

  // Project without a road: Decisions and Roadmap sit side-by-side and show the legacy milestone.
  const plainRow = app.locator(`[data-notes-row=${JSON.stringify(plain)}]`);
  await expect(plainRow).toBeVisible();
  await plainRow.click();
  const plainView = app.locator(`[data-notes-view=${JSON.stringify(plain)}]`);
  await expect(plainView).toBeVisible();
  const plainDec = plainView.locator('[data-notes-card="decisions"]');
  const plainRoad = plainView.locator('[data-notes-card="roadmap"]');
  await expect(plainDec).toBeVisible();
  await expect(plainRoad).toBeVisible();
  await expect(plainRoad).toContainText('Legacy milestone');
  await expect(plainView.locator('.nv-grid')).not.toHaveAttribute('data-single', 'true');
  const [plainGridBox, plainDecBox, plainRoadBox] = await Promise.all([
    plainView.locator('.nv-grid').boundingBox(),
    plainDec.boundingBox(),
    plainRoad.boundingBox(),
  ]);
  expect(plainRoadBox!.x).toBeGreaterThan(plainDecBox!.x);
  expect(plainDecBox!.width).toBeLessThan(plainGridBox!.width * 0.7);

  // Project with a Board road: Roadmap card is omitted and Decisions spans the full single-column grid.
  const roadRow = app.locator(`[data-notes-row=${JSON.stringify(planned)}]`);
  await expect(roadRow).toBeVisible();
  await roadRow.click();
  const roadView = app.locator(`[data-notes-view=${JSON.stringify(planned)}]`);
  await expect(roadView).toBeVisible();
  const roadDec = roadView.locator('[data-notes-card="decisions"]');
  await expect(roadDec).toBeVisible();
  await expect(roadView.locator('[data-notes-card="roadmap"]')).toHaveCount(0);
  await expect(roadView).not.toContainText('Old milestone');
  await expect(roadView.locator('[data-notes-card="progress"]')).toBeVisible();
  await expect(roadView.locator('.nv-grid')).toHaveAttribute('data-single', 'true');
  const [roadGridBox, roadDecBox] = await Promise.all([
    roadView.locator('.nv-grid').boundingBox(),
    roadDec.boundingBox(),
  ]);
  expect(Math.abs(roadDecBox!.width - roadGridBox!.width)).toBeLessThanOrEqual(2);
});
