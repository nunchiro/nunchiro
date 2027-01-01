import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { mates, owner } from './leader-990';
import { busyShell, openBoard, overlay } from './fixtures/board/coord';

function writeLedger(core: Core, place: string, tasks: object[]) {
  fs.writeFileSync(path.join(core.home, 'ledger.json'), JSON.stringify({ version: 1, next: 9, tasks: tasks.map((t) => ({ place, updated: Date.now(), ...t })) }));
}

function addLead(core: Core, project: string, name = 'Chef') {
  expect(core.windowAsk({ op: 'tree_edit', edit: { op: 'add', project: project, added: true } }).Ok).toBeTruthy();
  mates(core, [{ id: 'lead-orchard', name, project, lead: true }]);
}

async function pickProject(app: Page, board: ReturnType<Page['locator']>, name: string) {
  await board.locator('.bproj').click();
  await board.getByRole('option', { name }).click();
  await app.mouse.move(2, 2);
}

test.beforeEach(async ({ app }) => {
  await app.addInitScript(() => localStorage.removeItem('nunchiro.test.board-mode'));
});

for (const place of ['palette', 'new session', 'project lane', 'compact project row']) {
  test(`named Lead suppresses Add a Lead in the ${place}`, async ({ app, core }) => {
    const project = core.project('orchard');
    const named = core.agent(project, 'Planner', 'never');
    owner(core, { op: 'task', operation: 'coordinator', project, text: named.id });
    if (place === 'project lane') busyShell(core, project, 'Work');
    if (place === 'palette' || place === 'new session') {
      await openWindow(app, {}, core);
      await expect(app.locator('.shead [data-coordinator]')).toBeVisible();
      if (place === 'palette') {
        await app.keyboard.press('Meta+KeyK');
        await app.locator('.palette input').fill('Add a Lead');
        await expect(app.locator('#palette-list [data-command="lead.add"]')).toHaveCount(0);
      } else {
        await app.keyboard.press('Meta+KeyT');
        await expect(app.locator('.newtab')).toBeVisible();
        await expect(app.locator('.newtab')).not.toContainText('say the goal once');
      }
    } else {
      const other = core.project('other');
      busyShell(core, other, 'Other work');
      const board = await openBoard(app, core);
      await expect(board.locator(`[data-add-leader="${other}"]`)).toBeVisible();
      if (place === 'project lane') await expect(board.locator(`.wlane[data-project="${project}"]`)).toBeVisible();
      else await expect(board.locator(`.wlane[data-project="${project}"]`)).toHaveCount(0);
      await expect(board.locator(`[data-add-leader="${project}"]`)).toHaveCount(0);
    }
  });
}

test('single_project_lead_strip_and_project_menu: shows waits, opens Project rules, and hands worktree to lead', async ({ app, core }) => {
  const dir = core.project('orchard');
  const wtPath = path.join(dir, 'wt-free');
  addLead(core, dir, 'Chef');
  const now = Date.now();
  writeLedger(core, dir, [{ id: 't1', title: 'Ship cider', created: now - 20_000 }]);
  const handed: { path: string; lead: string }[] = [];
  let team: string | null = null;
  const row = () => ({ project: dir, path: wtPath, branch: 'feat-free', label: null, dirty: false, ahead: 0, behind: 0, merged: false, missing: false, team });
  await overlay(app, {
    ops: {
      task: (r) => {
        if (r.operation !== 'list') return undefined;
        return {
          type: 'task',
          tasks: [
            {
              id: 't1',
              place: dir,
              title: 'Ship cider',
              created: now - 20_000,
              updated: now,
              state: 'review',
              waits: 'review',
              advance: { stalled: [{ session: 's1', name: 'builder', why: 'quiet' }] },
            },
          ],
          place: { way: 'auto', seats: 'auto' },
        };
      },
      worktree: (r) => {
        if (r.operation === 'list') return { type: 'worktree', worktrees: [row()] };
        if (r.operation === 'team') {
          handed.push({ path: String(r.path), lead: String(r.label) });
          team = String(r.label) || null;
          return { type: 'worktree', worktrees: [row()] };
        }
        return undefined;
      },
    },
  });
  const board = await openBoard(app, core);
  await pickProject(app, board, 'orchard');
  const strip = board.locator(`[data-lead-strip="${dir}"]`);
  await expect(strip.locator('[data-waits]')).toContainText('1 report waiting');
  await expect(strip.locator('[data-waits]')).toContainText('1 stalled');

  const more = strip.locator(`[data-project-menu="${dir}"]`);
  await more.click();
  const menu = strip.getByRole('menu');
  await expect(menu.getByRole('menuitem', { name: 'How this place works' })).toBeVisible();
  await menu.getByRole('menuitem', { name: /feat-free/ }).click();
  await expect.poll(() => handed.length).toBe(1);
  expect(handed[0].path).toBe(wtPath);
  expect(handed[0].lead).not.toBe('');
});

test('day_one_way_card_shows_for_empty_lead_project', async ({ app, core }) => {
  const dir = core.project('orchard');
  addLead(core, dir, 'Chef');
  const board = await openBoard(app, core);
  await pickProject(app, board, 'orchard');
  const way = board.locator('[data-way-card]');
  await expect(way).toBeVisible();
  await expect(way).toContainText('Chef');
  await expect(way.locator('[data-way-line]')).toBeVisible();
  await expect(way.getByRole('button', { name: 'Change' })).toBeVisible();
});
