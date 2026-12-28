// The windows that open centred (New bot, Hand to a bot, Templates) resize by hand through the one shared frame
// (chrome/ResizeHandles.tsx), as Settings and the Board do. Overlay and the file preview have their own specs.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { type Core, expect, openWindow, test } from './fixtures';
import { mates, repo, tokenClaude } from './leader-990';
import { item } from './pr-shim';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';
import { added, openQuiet } from './tree-seed';
import { repo as gitRepo } from './worktree-seed';

const MARGIN = 16;
const EDGES = ['n', 's', 'e', 'w', 'ne', 'nw', 'se', 'sw'];
const handle = (app: Page, edge: string) => app.locator(`.rzf > .ovl-rz[data-edge="${edge}"]`);
const rect = async (dlg: Locator) => {
  const b = (await dlg.boundingBox())!;
  return { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) };
};
async function drag(app: Page, edge: string, dx: number, dy: number) {
  const b = (await handle(app, edge).boundingBox({ timeout: 3000 }))!;
  const [x, y] = [b.x + b.width / 2, b.y + b.height / 2];
  await app.mouse.move(x, y);
  await app.mouse.down();
  await app.mouse.move(x + dx, y + dy, { steps: 4 });
  await app.mouse.up();
}
/** Its centre answers to the control itself: on screen, scrolled into view by nobody, under nothing. */
const reachable = (el: Locator) =>
  el.evaluate((e) => {
    const r = e.getBoundingClientRect();
    return e.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
  });

/** What answers 1 px inside each edge (the round corners left out): the window itself, never a handle over its content. */
const edgesFree = (dlg: Locator) =>
  dlg.evaluate((d) => {
    const r = d.getBoundingClientRect();
    const at: [number, number][] = [];
    for (let x = r.left + 14; x <= r.right - 14; x += 6) at.push([x, r.top + 1], [x, r.bottom - 1]);
    for (let y = r.top + 14; y <= r.bottom - 14; y += 6) at.push([r.left + 1, y], [r.right - 1, y]);
    return at.every(([x, y]) => {
      const el = document.elementFromPoint(x, y);
      return d.contains(el) && !el!.closest('.ovl-rz'); // a native dialog is its own frame: the handles are in it
    });
  });
const kept = (app: Page, name: string) => app.evaluate((n) => JSON.parse(localStorage.getItem(`nunchiro.window.size.${n}`) ?? 'null'), name);

async function office(app: Page, core: Core) {
  tokenClaude(core);
  const project = repo(core, 'nunchiro');
  mates(core, [
    { id: 'bot-dalsu', name: 'Dalsu', job: 'Splits goals into tasks, staffs and reviews them.', project, lead: true },
    { id: 'bot-ori', name: 'Ori', job: "Reviews every lead's work before it lands.", project },
  ]);
  const wt = (core.cli('worktree', 'create', '--project', project, '--branch', 'tab-strip', '--no-focus').worktrees as { path: string; branch: string }[]).find((w) => w.branch === 'tab-strip')!;
  await openWindow(app, {}, core);
  return wt.path;
}
async function openBots(app: Page) {
  await openSettings(app);
  await goPage(app, 'team');
  await app.locator('.settings [data-open-bots]').click();
}

/** What every window of the frame does. `foot`: the controls that stay in reach at the smallest size. `scroll`: what
 *  scrolls then (in a native dialog the window in it); null where this test has too little content for it. */
async function resizes(app: Page, name: string, dlg: Locator, open: () => Promise<void>, min: { w: number; h: number }, foot: Locator[], scroll: Locator | null = dlg) {
  await open();
  await expect(dlg).toBeVisible();
  const first = await rect(dlg);
  await expect(app.locator('.rzf > .ovl-rz')).toHaveCount(8);
  expect(await edgesFree(dlg), 'no handle over the content').toBe(true);

  // An edge, then a corner: the dragged side stays under the pointer and the opposite side mirrors it.
  await drag(app, 'e', 30, 0);
  await expect.poll(() => rect(dlg)).toMatchObject({ x: first.x - 30, w: first.w + 60 });
  const wide = await rect(dlg); // the height is still the content's own: a wider text can take one line less
  await drag(app, 'nw', -20, -10);
  const big = { x: first.x - 50, y: wide.y - 10, w: first.w + 100, h: wide.h + 20 };
  // Half a pixel of an odd height can round either way, so the top may differ by 1.
  const isBig = async () => {
    await expect.poll(() => rect(dlg)).toMatchObject({ x: big.x, w: big.w, h: big.h });
    expect(Math.abs((await rect(dlg)).y - big.y)).toBeLessThanOrEqual(1);
  };
  await isBig();

  // The focus is still in the window, so Esc closes it; it opens again at the kept size.
  expect(await dlg.evaluate((d) => d.contains(document.activeElement))).toBe(true);
  await app.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
  await open();
  await isBig();

  // The smallest size: the buttons stay in reach, and the handles stay at the edges when the content scrolls.
  await drag(app, 'se', -700, -450);
  await expect.poll(() => rect(dlg)).toMatchObject(min);
  for (const f of foot) expect(await reachable(f)).toBe(true);
  expect(await edgesFree(dlg), 'no handle over the content, smallest').toBe(true);
  const before = await handle(app, 'se').boundingBox();
  if (scroll) {
    await scroll.evaluate((d) => (d.scrollTop = 60));
    expect(await scroll.evaluate((d) => d.scrollTop)).toBeGreaterThan(0);
  }
  expect(await handle(app, 'se').boundingBox()).toEqual(before);

  // Past the app window: it stops inside it.
  const view = app.viewportSize()!;
  await drag(app, 'n', 0, -440);
  await drag(app, 'w', -700, 0);
  await expect.poll(() => rect(dlg)).toEqual({ x: MARGIN, y: MARGIN, w: view.width - 2 * MARGIN, h: view.height - 2 * MARGIN });

  // A kept size that no longer fits is made to fit, and is not lost.
  await app.setViewportSize({ width: 900, height: 600 });
  await expect.poll(() => rect(dlg)).toEqual({ x: MARGIN, y: MARGIN, w: 900 - 2 * MARGIN, h: 600 - 2 * MARGIN });
  await app.setViewportSize(view);
  await expect.poll(() => rect(dlg)).toMatchObject({ w: view.width - 2 * MARGIN, h: view.height - 2 * MARGIN });

  // A double click on any handle: the first size again, and nothing kept.
  for (const edge of EDGES) {
    await handle(app, edge).dblclick();
    await expect.poll(() => rect(dlg), { message: edge }).toEqual(first);
    await drag(app, 'se', 10, 10);
  }
  await handle(app, 'e').dblclick();
  expect(await kept(app, name)).toBeNull();
}

test('window_resize_new_bot', async ({ app, core }) => {
  await office(app, core);
  await openBots(app);
  const dlg = app.getByRole('dialog', { name: 'New bot' });
  await resizes(app, 'new-bot', dlg, () => app.locator('[data-bots] [data-bots-new]').click(), { w: 372, h: 240 }, [dlg.getByRole('button', { name: 'Cancel' }), dlg.locator('[data-new-create]')]);
});

test('window_resize_templates', async ({ app, core }) => {
  await office(app, core);
  await openBots(app);
  const dlg = app.locator('[data-templates-gallery]');
  await resizes(app, 'templates', dlg, async () => {
    await app.locator('[data-bots] [data-bots-templates]').click();
    await expect(dlg.locator('[data-template-card]').first()).toBeVisible();
  }, { w: 420, h: 300 }, [dlg.getByRole('button', { name: 'Close' })]);
  // The form of one template is drawn in the same window: its buttons stay in reach too.
  await drag(app, 'se', -700, -450);
  // A button that the bottom edge cuts takes a click on its last visible pixel.
  const cut = await dlg.evaluate((d) => {
    const pick = d.querySelector('[data-template-pick]')!;
    d.scrollTop += pick.getBoundingClientRect().top + 10 - d.getBoundingClientRect().bottom;
    const [p, r] = [pick.getBoundingClientRect(), d.getBoundingClientRect()];
    return { x: p.left + p.width / 2, y: r.bottom - 1 };
  });
  await app.mouse.click(cut.x, cut.y);
  const foot = dlg.locator('.nb-foot button');
  await expect(foot.first()).toBeVisible();
  for (const b of await foot.all()) expect(await reachable(b)).toBe(true);
  const bottom = (r: { y: number; h: number }) => r.y + r.h;
  expect(bottom(await rect(dlg.locator('.nb-foot'))), 'nothing shows below the buttons').toBe(bottom(await rect(dlg)));
});

test('window_resize_hand_to_a_bot', async ({ app, core }) => {
  const path = await office(app, core);
  const dlg = app.getByRole('dialog', { name: 'Hand tab-strip to a bot' });
  await resizes(app, 'hand-bot', dlg, async () => {
    await app.locator(`.tree [data-wt="${path}"] [data-menu="worktree"]`).first().click({ button: 'right' });
    await app.getByRole('menuitem', { name: 'Hand to a bot…' }).click();
    await expect(dlg.locator('[data-hand-to]')).toHaveCount(2);
  }, { w: 340, h: 200 }, [dlg.getByRole('button', { name: 'Cancel' }), dlg.locator('[data-hand-go]')]);
});

test('window_resize_hand_to_a_bot_keeps_the_picked_bot_clear_of_the_buttons', async ({ app, core }) => {
  const path = await office(app, core);
  const dlg = app.getByRole('dialog', { name: 'Hand tab-strip to a bot' });
  const radio = (id: string) => dlg.locator(`[data-hand-to="${id}"] input`);
  await app.locator(`.tree [data-wt="${path}"] [data-menu="worktree"]`).first().click({ button: 'right' });
  await app.getByRole('menuitem', { name: 'Hand to a bot…' }).click();
  await radio('bot-ori').click();
  await drag(app, 'se', -700, -450);
  await expect.poll(() => rect(dlg)).toMatchObject({ w: 340, h: 200 });
  await expect.poll(() => reachable(radio('bot-ori')), { message: 'after the drag' }).toBe(true);
  // The keys bring each radio button clear of the buttons too.
  await radio('bot-ori').focus();
  for (const [key, id] of [['ArrowUp', 'bot-dalsu'], ['ArrowDown', 'bot-ori']]) {
    await app.keyboard.press(key);
    await expect(radio(id)).toBeChecked();
    await expect.poll(() => reachable(radio(id)), { message: key }).toBe(true);
  }
  await dlg.evaluate((d) => (d.scrollTop = 0));
  await dlg.locator('[data-hand-go]').focus();
  for (const _ of ['Cancel', 'the text', 'the bots']) await app.keyboard.press('Shift+Tab');
  await expect(radio('bot-ori')).toBeFocused();
  expect(await reachable(radio('bot-ori')), 'Shift+Tab').toBe(true);
  // A smaller app window makes the window smaller without a drag.
  await drag(app, 'n', 0, -200);
  await expect.poll(() => rect(dlg)).toMatchObject({ w: 340, h: 600 });
  await dlg.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)))); // drawn at that size
  await app.setViewportSize({ width: 700, height: 232 });
  await expect.poll(() => reachable(radio('bot-ori')), { message: 'smaller app window' }).toBe(true);
});

test('window_resize_a_drag_keeps_the_side_that_it_does_not_change', async ({ app, core }) => {
  await office(app, core);
  await openBots(app);
  await app.locator('[data-bots] [data-bots-new]').click();
  const dlg = app.getByRole('dialog', { name: 'New bot' });
  // A first drag of one edge keeps that side only.
  await drag(app, 'e', 114, 0);
  expect(await kept(app, 'new-bot')).toEqual({ w: 600 });
  await drag(app, 's', 0, 20);
  const { h } = await rect(dlg);
  expect(await kept(app, 'new-bot')).toEqual({ w: 600, h });
  // The app window is narrower than the smallest width: an edge and a corner change the height alone.
  await app.setViewportSize({ width: 380, height: 700 });
  await expect.poll(() => rect(dlg)).toMatchObject({ w: 348, h });
  await drag(app, 's', 0, 10);
  expect(await kept(app, 'new-bot')).toEqual({ w: 600, h: h + 20 });
  await drag(app, 'se', -8, 10);
  expect(await kept(app, 'new-bot')).toEqual({ w: 600, h: h + 40 });
  // Room for the smallest width again: a corner that goes outwards shows no other width, one that goes inwards does.
  await app.setViewportSize({ width: 480, height: 700 });
  await drag(app, 'se', 10, 5);
  expect(await kept(app, 'new-bot')).toEqual({ w: 600, h: h + 50 });
  await drag(app, 'se', -200, 0);
  expect(await kept(app, 'new-bot')).toEqual({ w: 372, h: h + 50 });
});

test('templates_preview_opens_the_form_at_its_top', async ({ app, core }) => {
  await office(app, core);
  await openBots(app);
  await app.locator('[data-bots] [data-bots-templates]').click();
  const dlg = app.locator('[data-templates-gallery]');
  await app.setViewportSize({ width: 1000, height: 480 }); // low enough that the list and the form both scroll
  const last = dlg.locator('[data-template-pick]').last();
  await last.scrollIntoViewIfNeeded(); // waits for the list
  expect(await dlg.evaluate((d) => d.scrollTop)).toBeGreaterThan(0);
  await last.click();
  await expect(dlg.locator('[data-template-back]')).toBeVisible();
  expect(await dlg.evaluate((d) => d.scrollTop)).toBe(0);
  for (const b of [dlg.locator('[data-template-back]'), dlg.getByRole('button', { name: 'Close' })]) expect(await reachable(b)).toBe(true);
});

const button = (dlg: Locator, name: string) => dlg.getByRole('button', { name, exact: true });

test('window_resize_add_a_lead', async ({ app, core }) => {
  added(core);
  await openWindow(app, {}, core);
  const dlg = app.locator('form.ldlg');
  await resizes(app, 'add-lead', dlg, async () => {
    await app.locator('.grp[data-project="beta"] .head .n').click({ button: 'right' });
    await app.locator('[data-command="lead.add"]').click();
  }, { w: 340, h: 200 }, [button(dlg, 'Cancel'), dlg.locator('button[type="submit"]')]);
});

/** These requests get a fixed answer; the core answers the others. */
async function answer(app: Page, answers: Record<string, unknown>) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => {
      const m = JSON.parse(String(raw)) as { id: number; request?: { op: string } };
      const body = m.request && answers[m.request.op];
      if (body) ws.send(JSON.stringify({ id: m.id, response: { Ok: body } }));
      else server.send(raw);
    });
    server.onMessage((raw) => ws.send(raw));
  });
}

/** One linked machine and one that can be linked, as the core would list them. */
async function fleet(app: Page) {
  const channel = { state: 'up', since_ms: 0, local_protocol: 2, latency_ms: 25 };
  await answer(app, {
    machine_status: { type: 'machines', machines: [{ machine: 'macbook', status: 'x', error: null, channel, access: 'auto', projects: {}, active_workers: 0, folders: {} }], local: { label: 'This Mac', active_workers: 0, max_workers: null } },
    machine_details: { type: 'machine_details', machines: [{ machine: 'macbook', host: 'macbook', user: null, port: null, keys: [], fingerprint: null, channel, access: 'auto', projects: {} }], local: { label: 'This Mac', active_workers: 0 } },
    machine_aliases: { type: 'machine_aliases', aliases: [{ name: 'mini', host: 'mini.local', source: 'tailscale' }] },
  });
}

async function openBoard(app: Page, core: Core) {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app, {}, core);
  await app.locator('.ib.r').getByRole('button', { name: /^Board( · |$)/ }).click();
  return app.locator('.board');
}

test('window_resize_card', async ({ app, core }) => {
  const board = await openBoard(app, core);
  const dlg = app.getByRole('dialog', { name: 'New card' });
  await resizes(app, 'card', dlg, () => board.getByRole('button', { name: '+ Card' }).first().click(), { w: 340, h: 180 }, [button(dlg, 'Cancel'), button(dlg, 'Save')]);
});

test('window_resize_two_windows_keep_two_sizes', async ({ app, core }) => {
  const board = await openBoard(app, core);
  const [card, columns] = [app.getByRole('dialog', { name: 'New card' }), app.getByRole('dialog', { name: 'Columns' })];
  const open = { card: () => board.getByRole('button', { name: '+ Card' }).first().click(), columns: () => board.getByRole('button', { name: 'Columns', exact: true }).click() };
  await open.card();
  await drag(app, 'se', 60, 40);
  const a = await rect(card);
  await app.keyboard.press('Escape');
  await open.columns();
  await drag(app, 'se', 20, 10);
  const b = await rect(columns);
  expect([b.w, b.h]).not.toEqual([a.w, a.h]);
  await app.keyboard.press('Escape');
  await open.card();
  await expect.poll(() => rect(card)).toEqual(a);
  await app.keyboard.press('Escape');
  await open.columns();
  await expect.poll(() => rect(columns)).toEqual(b);
});

test('window_resize_columns', async ({ app, core }) => {
  const board = await openBoard(app, core);
  const dlg = app.getByRole('dialog', { name: 'Columns' });
  await resizes(app, 'columns', dlg, () => board.getByRole('button', { name: 'Columns', exact: true }).click(), { w: 380, h: 220 }, [button(dlg, 'Close'), button(dlg, '+ Add column')]);
});

test('window_resize_link_machine', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await fleet(app);
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'machines');
  const dlg = app.getByRole('dialog', { name: /^Link This Mac to/ });
  await resizes(app, 'link-machine', dlg, () => app.locator('[data-quick-link="this-mac"]').click(), { w: 380, h: 200 }, [button(dlg, 'Cancel'), button(dlg, 'Link')]);
  // The field with the focus stays in sight; the picked access level does not push it away.
  await dlg.locator('select').first().selectOption({ index: 1 });
  const search = dlg.locator('input[type="search"]');
  await search.focus();
  await drag(app, 'se', -700, -450);
  await expect.poll(() => rect(dlg)).toMatchObject({ w: 380, h: 200 });
  await dlg.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  await expect(search).toBeFocused();
  expect(await reachable(search)).toBe(true);
});

test('window_resize_pull_request', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app, {}, core);
  const dlg = app.getByRole('dialog', { name: 'Pull request' });
  await resizes(app, 'pull-request', dlg, async () => {
    await app.getByRole('button', { name: 'Open command palette' }).click();
    await app.getByRole('dialog', { name: 'Command palette' }).getByRole('combobox').fill('Open the PR list');
    await app.keyboard.press('Enter');
  }, { w: 420, h: 240 }, [dlg.locator('header .btn')], null);
});

test('window_resize_merge_queue', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await answer(app, {
    pr_live: { type: 'pr_live', on: true, offered: true, watched: false, live: null, hint: null },
    pr_list: { type: 'pr_list', prs: Array.from({ length: 30 }, (_, i) => item(i + 1, {})), hint: null },
  });
  await openWindow(app, {}, core);
  const dlg = app.getByRole('dialog', { name: 'Pull requests & merge queue' });
  await resizes(app, 'merge-queue', dlg, async () => {
    await app.locator('.titleprs').click();
    await expect(dlg.locator('.prq-body li')).toHaveCount(30);
  }, { w: 460, h: 400 }, [dlg.locator('header .btn.q')], dlg.locator('.prq-body'));
});

test('window_resize_merge_queue_keeps_room_for_its_list', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.addInitScript(() => {
    localStorage.setItem('nunchiro.window.size.merge-queue', '{"w":460,"h":400}');
    const lang = sessionStorage.getItem('lang'); // set below, before each reload
    if (lang) localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ ...JSON.parse(localStorage.getItem('nunchiro.settings.v1') ?? '{}'), language: lang }));
  });
  await openWindow(app, {}, core);
  await app.setViewportSize({ width: 900, height: 560 }); // the smallest app window
  const rooms: Record<string, number> = {};
  for (const lang of ['en', 'ko', 'ja', 'zh-Hans', 'zh-Hant', 'es', 'fr', 'pt']) {
    await app.evaluate((l) => sessionStorage.setItem('lang', l), lang);
    await app.reload();
    await app.locator('.titleprs').click();
    await expect(app.locator('.prq-config')).toBeVisible();
    await expect(app.locator('.prq-empty')).toBeVisible();
    rooms[lang] = await app.locator('.prq-body').evaluate((e) => e.clientHeight);
  }
  expect(Math.min(...Object.values(rooms)), JSON.stringify(rooms)).toBeGreaterThanOrEqual(100);
});

test('window_resize_add_project', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app, {}, core);
  const dlg = app.getByRole('dialog', { name: 'Add project', exact: true });
  const open = () => app.getByRole('button', { name: '+ Project' }).click();
  await resizes(app, 'add-project', dlg, open, { w: 380, h: 180 }, [button(dlg, 'Cancel')], dlg.locator('> .modal'));
  // The form of a new project is the same window; its buttons stay in reach too.
  await drag(app, 'se', -700, -450);
  for (const b of await dlg.getByRole('button').all()) expect(await b.evaluate((e) => e.scrollWidth <= e.clientWidth), 'its text fits in the row').toBe(true);
  await dlg.getByRole('button', { name: /^Create/ }).click();
  const form = app.getByRole('dialog', { name: 'New project' });
  await expect.poll(() => rect(form)).toMatchObject({ w: 380, h: 180 });
  for (const b of await form.locator('.row button').all()) expect(await reachable(b)).toBe(true);
});

test('window_resize_clone', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await openWindow(app, {}, core);
  const dlg = app.getByRole('dialog', { name: 'Clone a repository' });
  await resizes(app, 'clone', dlg, async () => {
    await app.getByRole('button', { name: '+ Project' }).click();
    await app.getByRole('dialog', { name: 'Add project', exact: true }).getByRole('button', { name: /^Clone/ }).click();
  }, { w: 340, h: 180 }, [button(dlg, 'Cancel'), button(dlg, 'Clone')], dlg.locator('> .modal'));
});

// Two windows open at a place of their own. The sides that are fixed have no handle and never move.
const place = async (dlg: Locator) => (({ x, y }) => ({ x, y }))(await rect(dlg));
const edges = (app: Page) => app.locator('.rzf > .ovl-rz').evaluateAll((all) => all.map((e) => (e as HTMLElement).dataset.edge).sort());

test('window_resize_tidy_worktrees_keeps_its_top', async ({ app, core }) => {
  const p = gitRepo(core);
  for (const branch of ['one', 'two', 'three', 'four', 'five', 'six']) {
    const w = (core.cli('worktree', 'create', '--project', p, '--branch', branch, '--no-focus').worktrees as { path: string; branch: string }[]).find((x) => x.branch === branch)!;
    fs.writeFileSync(path.join(w.path, 'new.txt'), 'x');
  }
  await openWindow(app, {}, core);
  const dlg = app.getByRole('dialog', { name: /^Tidy/ });
  const open = async () => {
    await app.getByRole('button', { name: 'Open command palette' }).click();
    await app.getByRole('dialog', { name: 'Command palette' }).getByRole('combobox').fill('Tidy worktrees');
    await app.keyboard.press('Enter');
    await expect(dlg.locator('li')).toHaveCount(6);
  };
  await open();
  const first = await rect(dlg);
  expect(await edges(app)).toEqual(['e', 's', 'se', 'sw', 'w']);
  await drag(app, 'e', 40, 0);
  await expect.poll(() => rect(dlg)).toEqual({ ...first, x: first.x - 40, w: first.w + 80 });
  await drag(app, 'sw', -10, 50);
  const big = { x: first.x - 50, y: first.y, w: first.w + 100, h: first.h + 50 };
  await expect.poll(() => rect(dlg)).toEqual(big);
  await app.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
  await open();
  await expect.poll(() => rect(dlg)).toEqual(big);
  await drag(app, 's', 0, 900);
  const { y, h } = await rect(dlg);
  expect([y, y + h]).toEqual([first.y, app.viewportSize()!.height - 8]);
  await app.setViewportSize({ width: 900, height: 560 });
  await expect.poll(async () => (await rect(dlg)).h).toBe(560 - 8 - first.y);
  await drag(app, 'se', -400, -500);
  await expect.poll(() => rect(dlg)).toMatchObject({ y: first.y, w: 340, h: 200 });
  for (const b of await dlg.locator('.wtacts button').all()) expect(await reachable(b)).toBe(true);
  await handle(app, 's').dblclick();
  await expect.poll(() => rect(dlg)).toMatchObject({ y: first.y, w: first.w });
  expect(await kept(app, 'tidy')).toBeNull();
});

test('window_resize_new_worktree_stays_under_its_button', async ({ app, core }) => {
  const p = gitRepo(core);
  core.shell(p, 'main-shell');
  openQuiet(core);
  await openWindow(app, {}, core);
  const dlg = app.getByRole('dialog', { name: 'New worktree', exact: true });
  const open = async () => {
    await app.locator('.grp[data-project="repo"] .row.head').hover();
    await app.getByRole('button', { name: 'New worktree in repo', exact: true }).click();
    await expect(dlg).toBeVisible();
  };
  await open();
  const first = await rect(dlg);
  expect(await edges(app)).toEqual(['e', 's', 'se']);
  await drag(app, 'e', 60, 0); // a press on a handle is no press outside the card
  await expect.poll(() => rect(dlg)).toEqual({ ...first, w: first.w + 60 });
  await app.keyboard.press('Alt+Enter');
  await dlg.getByRole('checkbox').check();
  const text = dlg.getByRole('textbox').last();
  const before = (await rect(text)).h;
  const tall = (await rect(dlg)).h;
  await drag(app, 'se', 20, 120);
  await expect.poll(() => rect(dlg)).toEqual({ ...first, w: first.w + 80, h: tall + 120 });
  expect((await rect(text)).h, 'the message gets the room').toBeGreaterThan(before + 80);
  const size = { w: first.w + 80, h: tall + 120 };
  await app.keyboard.press('Escape');
  await expect(dlg).toHaveCount(0);
  await open();
  await expect.poll(() => rect(dlg)).toEqual({ ...(await place(dlg)), ...size });
  expect(await place(dlg)).toEqual({ x: first.x, y: first.y });
  // Too low an app window: the card ends in it, and its smallest size keeps the buttons in reach.
  await app.setViewportSize({ width: 900, height: 560 });
  await expect.poll(async () => { const r = await rect(dlg); return r.y + r.h; }).toBe(552);
  await drag(app, 'se', -400, -500);
  await expect.poll(() => rect(dlg)).toMatchObject({ x: first.x, w: 340, h: 220 });
  await app.setViewportSize({ width: 1440, height: 900 });
  await app.keyboard.press('Escape');
  // By key it opens in the middle, at the same kept size, with every handle.
  await app.mouse.move(1400, 4);
  await app.keyboard.press('Meta+KeyN');
  await expect.poll(() => rect(dlg)).toEqual({ x: 550, y: 340, w: 340, h: 220 });
  expect(await edges(app)).toHaveLength(8);
  await handle(app, 'e').dblclick();
  expect(await kept(app, 'new-worktree')).toBeNull();
});

// Both open lower than the smallest height a drag gives a higher window (220 and 200 px).
for (const [name, label] of [['new-worktree', 'New worktree'], ['tidy', 'Tidy worktrees']] as const)
  test(`window_resize_${name}_opened_low_never_grows_on_a_drag_up`, async ({ app, core }) => {
    const p = gitRepo(core);
    core.shell(p, 'main-shell');
    openQuiet(core);
    await openWindow(app, {}, core);
    const dlg = app.getByRole('dialog', { name: name === 'tidy' ? /^Tidy/ : label, exact: name !== 'tidy' });
    if (name === 'tidy') {
      await app.getByRole('button', { name: 'Open command palette' }).click();
      await app.getByRole('dialog', { name: 'Command palette' }).getByRole('combobox').fill(label);
      await app.keyboard.press('Enter');
      await expect(dlg.locator('.wthint')).toBeVisible();
    } else {
      await app.locator('.grp[data-project="repo"] .row.head').hover();
      await app.getByRole('button', { name: 'New worktree in repo', exact: true }).click();
      await expect(dlg).toBeVisible();
    }
    const first = await rect(dlg);
    expect(first.h).toBeLessThan(200);
    for (const up of [-1, -60]) {
      await drag(app, 's', 0, up);
      expect(await rect(dlg)).toEqual(first);
    }
    expect(await kept(app, name)).toBeNull();
    // Down, it follows the pointer from the first pixel.
    for (const down of [1, 9]) {
      const { h } = await rect(dlg);
      await drag(app, 's', 0, down);
      await expect.poll(() => rect(dlg)).toEqual({ ...first, h: h + down });
    }
  });
