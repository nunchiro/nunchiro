// The hover buttons of a project's head are also items of its right-click menu, so each stays reachable in a narrow sidebar:
// Open in editor, Set icon and the project's locations, by the mouse and by Shift+F10.
import path from 'node:path';
import type { Page } from '@playwright/test';
import { gitRepo } from './decision-rows-seed';
import { expect, openWindow, test, type Core } from './fixtures';
import { harness, head, letGo, type P } from './tree-harness';
import { openQuiet } from './tree-seed';

const TOOLS = ['project.editor', 'project.icon', 'project.location'];

/** One project with four state icons in a sidebar `w` px wide (0: the default). The editor's requests stay here: the real core would start an app. */
async function narrowHead(app: Page, core: Core, w = 240) {
  openQuiet(core);
  const project = gitRepo(core, 'nunchiro');
  for (const l of ['work', 'need', 'fail', 'done']) core.shell(project, l);
  const editor: string[] = [];
  const set = await harness(app, { hold: (r) => (r.op === 'open_in_editor' ? (editor.push((r as unknown as { path: string }).path), new Promise<void>(() => {})) : undefined) });
  await openWindow(app, {}, core);
  set({ work: { st: 'work', copies: 2 }, need: { st: 'need', copies: 2 }, fail: { st: 'fail', copies: 2 }, done: { st: 'shut', copies: 2 } } satisfies Record<string, P>);
  const row = head(app, 'nunchiro');
  await expect(row.locator('.hb')).toHaveCount(4);
  if (w) await app.evaluate((n) => document.querySelectorAll<HTMLElement>('aside.sbar.l').forEach((e) => (e.style.width = `${n}px`)), w);
  await letGo(app);
  return { project, editor, set, row, name: row.locator('[data-menu]') };
}
const menu = (app: Page) => app.getByRole('menu', { name: 'Actions' });

for (const [w, by] of [[240, 'the mouse'], [240, 'Shift+F10'], [0, 'Shift+F10']] as const)
  test(`head_menu_opens_each_tool: at ${w || 'the default'} px with four icons, by ${by}`, async ({ app, core }) => {
    const { project, editor, name } = await narrowHead(app, core, w);
    const pick = async (id: string) => {
      const item = menu(app).locator(`[data-command="${id}"]`);
      if (by === 'the mouse') {
        await name.click({ button: 'right' });
        return item.click();
      }
      await name.focus();
      await app.keyboard.press('Shift+F10');
      await expect(item).toBeVisible();
      for (let i = 0; i < 40 && (await item.getAttribute('data-current')) === null; i++) await app.keyboard.press('ArrowDown');
      await app.keyboard.press('Enter');
    };
    await name.click({ button: 'right' });
    const said = await menu(app).locator('[role="menuitem"]').evaluateAll((els, ids) => els.filter((e) => ids.includes((e as HTMLElement).dataset.command!)).map((e) => e.querySelector('.mt')!.textContent), TOOLS);
    expect(said).toEqual(['Open in editor', 'Set icon', 'Project locations for nunchiro']);
    await app.keyboard.press('Escape');

    await pick('project.editor');
    await expect.poll(() => editor).toEqual([project]);

    const chooser = app.waitForEvent('filechooser');
    await pick('project.icon');
    expect((await chooser).isMultiple()).toBe(false);

    await pick('project.location');
    const places = app.locator(`[data-loc-popover="${project}"]`);
    await expect(places).toBeVisible();
    await app.keyboard.press('Escape');
    await expect(places).toHaveCount(0);
    await expect(name).toBeFocused(); // its own button may be hidden, so the focus goes to the head the menu was opened on
  });

for (const w of [0, 240])
  test(`head_tools_wait_for_room: ${w || 'the default'} px: under the pointer a head with three or four icons leaves New session and New worktree, one with one or two leaves every button`, async ({ app, core }) => {
    const { row, set } = await narrowHead(app, core, w);
    const shown = async () => {
      await app.mouse.move(1200, 700);
      await row.hover({ position: { x: 30, y: 8 } });
      return row.locator(':scope > :is(.ptool, .padd)').evaluateAll((els) => els.filter((e) => (e as HTMLElement).offsetWidth > 0).length);
    };
    const many = { copies: 2 };
    // One session always works: a head with closed sessions only leaves the tree.
    for (const [icons, buttons, work, need, fail, done] of [[4, 2, 'work', 'need', 'fail', 'shut'], [3, 2, 'work', 'need', 'need', 'shut'], [2, 5, 'work', 'work', 'work', 'shut'], [1, 5, 'work', 'work', 'work', 'work']] as const) {
      await letGo(app);
      set({ work: { st: work, ...many }, need: { st: need, ...many }, fail: { st: fail, ...many }, done: { st: done, ...many } });
      await expect(row.locator('.hb')).toHaveCount(icons, { timeout: 15_000 });
      expect(await shown(), `${icons} icons`).toBe(buttons);
    }
    // With room for all, four icons keep every button too.
    await letGo(app);
    set({ work: { st: 'work', ...many }, need: { st: 'need', ...many }, fail: { st: 'fail', ...many }, done: { st: 'shut', ...many } });
    await expect(row.locator('.hb')).toHaveCount(4, { timeout: 15_000 });
    await app.evaluate(() => document.querySelectorAll<HTMLElement>('aside.sbar.l').forEach((e) => (e.style.width = '400px')));
    expect(await shown()).toBe(5);
  });

// Pictures on request (PW_OPT_IN=shots ... --project shots): SHOTS_OUT names the folder.
for (const scheme of ['light', 'dark'] as const)
  for (const w of [240, 0])
    test(`tree_head_menu_pictures ${scheme} ${w || 'default'} @shots`, async ({ app, core }) => {
      const out = process.env.SHOTS_OUT ?? path.resolve(import.meta.dirname, '../../.scratch/shots-tree-heads');
      await app.emulateMedia({ colorScheme: scheme });
      const { row, name } = await narrowHead(app, core, w);
      const shot = async (state: string) => (await app.waitForTimeout(300), app.screenshot({ path: path.join(out, `${scheme}-${w || 'default'}-${state}.png`), clip: { x: 0, y: 0, width: 640, height: 620 } }));
      await shot('menu-rest');
      await row.hover({ position: { x: 30, y: 8 } });
      await shot('menu-pointer');
      await name.click({ button: 'right' });
      await shot('menu-open');
      await menu(app).locator('[data-command="project.location"]').click();
      await shot('menu-location');
    });
