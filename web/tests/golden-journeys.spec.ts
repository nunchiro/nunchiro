// The short ways a person reaches a thing and gets back to it: the sidebar's menus at a narrow width, the Bots group's own
// buttons, the main bot's title, the Digest after Mark read, and Bots from the Settings search. One real core each.
import type { Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { digestLine } from './digest-seed';
import { mates } from './leader-990';
import { add } from './schedules-seed';
import { closeModal, openSettings } from './settings-modal';
import { goPage } from './settings-nav';

const group = (app: Page) => app.locator('.tree .home-grp');
const chiefRow = (app: Page) => group(app).locator('.home-mate[data-mate="mate-chief"]');
const chief = (core: Core) => mates(core, [{ id: 'mate-chief', name: 'Kuvis', lead: true }]);
const bots = (app: Page) => app.getByRole('dialog', { name: 'Bots' });

/** The window sees a second linked machine, so the machine filter and `Group by` show. */
async function twoMachines(app: Page) {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => ws.send(m));
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? (JSON.parse(m) as { id: number; request?: { op: string; label?: string } }) : null;
      if (frame?.request?.op !== 'machine_status' || frame.request.label) return server.send(m);
      ws.send(JSON.stringify({ id: frame.id, response: { Ok: { type: 'machines', machines: [{ machine: 'macbook', status: 'x', channel: { state: 'up' }, access: 'full' }] } } }));
    });
  });
}

/** Whether the point just inside each side of every line of `menu` is that line: a box can sit inside the window and still
 *  be cut by a scrolling ancestor, which a visibility check does not see. */
const unclipped = (menu: ReturnType<Page['getByRole']>) =>
  menu.evaluate((el) => {
    const view = { w: window.innerWidth, h: window.innerHeight };
    return [el, ...el.querySelectorAll('button, .tvcap')].every((line) => {
      const r = line.getBoundingClientRect();
      const y = r.top + r.height / 2;
      return r.left >= 0 && r.right <= view.w && r.top >= 0 && r.bottom <= view.h && [r.left + 2, r.right - 2].every((x) => el.contains(document.elementFromPoint(x, y)));
    });
  });

test('narrow_sidebar_menus: View options and All machines are drawn whole beside a narrow sidebar', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  await twoMachines(app);
  await openWindow(app, {}, core);
  await app.setViewportSize({ width: 1024, height: 700 });
  const side = app.locator('.sbar.l');
  await side.getByRole('separator').press('ArrowLeft');
  await expect.poll(() => side.evaluate((e) => e.getBoundingClientRect().width)).toBeLessThanOrEqual(240);

  const view = app.getByRole('button', { name: 'View options' });
  await view.click();
  const menu = app.getByRole('menu', { name: 'View options' });
  await expect(menu.getByText('Group by')).toBeVisible();
  expect(await unclipped(menu), 'View options is cut').toBe(true);
  // Escape gives the button its focus back; a press outside closes the menu.
  await app.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(view).toBeFocused();
  await view.click();
  await app.mouse.click(700, 400);
  await expect(menu).toHaveCount(0);

  await app.locator('.mfilter').click();
  const machines = app.getByRole('menu', { name: 'Machines' });
  await expect(machines.getByRole('menuitemradio', { name: /macbook/ })).toBeVisible();
  expect(await unclipped(machines), 'All machines is cut').toBe(true);
  // A resize would leave the menu beside nothing: it closes.
  await app.setViewportSize({ width: 1100, height: 700 });
  await expect(machines).toHaveCount(0);
});

test('bots_group_head: the Bots head makes a bot and opens Bots, and the main bot shows its own face', async ({ app, core }) => {
  chief(core);
  await openWindow(app, {}, core);
  const row = chiefRow(app);
  await expect(row.locator('.lface .face')).toBeVisible();
  await expect(row.locator('.row.wt2 > .pm')).toHaveCount(0);

  const head = group(app).locator('.row.head');
  await head.hover();
  await head.getByRole('button', { name: 'New bot', exact: true }).click();
  const made = app.getByRole('dialog', { name: 'New bot' });
  await expect(made).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(made).toHaveCount(0);
  await head.hover();
  await head.getByRole('button', { name: 'Open Bots', exact: true }).click();
  await expect(bots(app)).toBeVisible();
});

test('set_up_makes_the_chief: with no bot, Set up opens New bot with the office notes chosen, in Home', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  await openWindow(app, {}, core);
  await group(app).locator('[data-home-setup]').click();
  const made = app.getByRole('dialog', { name: 'Set up Chief' });
  await expect(made.locator('[data-template="chief"]')).toHaveAttribute('aria-pressed', 'true');
  // A project session is in front, and the main bot still works in Home.
  await expect(made.locator('[data-new-runs] span')).toHaveText('Runs on Claude Code · follows its newest model');
});

test('chief_title: the main bot is Chief until the user says otherwise, on its Bot page, and the sidebar follows', async ({ app, core }) => {
  chief(core);
  await openWindow(app, {}, core);
  const tag = chiefRow(app).locator('.lead-tag');
  await expect(tag).toHaveText('Chief');
  await group(app).locator('.row.head').hover();
  await group(app).getByRole('button', { name: 'Open Bots', exact: true }).click();
  await expect(bots(app).locator('.bot-row [data-seat="chief"]')).toHaveText('Chief');
  await bots(app).locator('.bot-row[data-bot="mate-chief"]').click();

  const chip = bots(app).locator('[data-chief-title]');
  await expect(chip).toHaveAttribute('title', 'Rename role title');
  await expect(chip).toHaveAttribute('data-tip', 'Rename role title');
  await expect(chip.locator('svg[data-icon="pencil"]')).toHaveCount(1);
  const field = bots(app).getByRole('textbox', { name: 'Role title' });
  await chip.click();
  await field.fill('  Partner  ');
  await field.press('Enter');
  await expect(chip).toHaveText('Partner');
  await expect(chip).toBeFocused();
  await expect(tag).toHaveText('Partner');
  // Escape keeps the saved title, and the view stays open.
  await chip.click();
  await field.fill('Other');
  await field.press('Escape');
  await expect(chip).toHaveText('Partner');
  await expect(bots(app)).toBeVisible();
  // Tab out of an unchanged field ends the edit.
  await chip.click();
  await field.press('Tab');
  await expect(field).toHaveCount(0);
  await expect(chip).toHaveText('Partner');
  // Leaving the field saves; an empty field is the default again; no more than 24 characters are taken.
  await chip.click();
  await expect(field).toHaveAttribute('maxlength', '24');
  await field.fill('');
  await field.blur();
  await expect(chip).toHaveText('Chief');
  await expect(tag).toHaveText('Chief');

  await chip.click();
  await field.fill('Right hand');
  await field.press('Enter');
  await bots(app).getByRole('button', { name: 'Back to all bots' }).or(bots(app).locator('.bot-back')).first().click();
  await expect(bots(app).locator('.bot-row [data-seat="chief"]')).toHaveText('Right hand');
  await closeModal(app);
  await openSettings(app);
  await goPage(app, 'approvals');
  await expect(app.locator('.settings #h-home-chief')).toHaveText('Right hand');
});

test('chief_title_first_run: the naming step offers the usual titles and a field of its own', async ({ app, core }) => {
  core.project('alpha');
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'onboarding');
  await app.locator('.ob-step[data-step="assistant"]').click();
  const pick = app.locator('.ob-panel [data-chief-pick]');
  await expect(pick.getByRole('button', { name: 'Chief', exact: true })).toHaveAttribute('aria-pressed', 'true');
  await expect(pick.getByRole('button')).toHaveText(['Chief', 'Lead', 'Partner', 'Manager']);
  const own = pick.getByRole('textbox', { name: 'Role title' });
  await pick.getByRole('button', { name: 'Partner', exact: true }).click();
  await expect(own).toHaveValue('Partner');
  await own.fill('Right hand');
  // Enter keeps the title and does not send the form that names the bot.
  await own.press('Enter');
  await expect(app.locator('.ob-panel [data-go="assistant"]')).toBeVisible();
  await expect(pick.getByRole('button', { name: 'Partner', exact: true })).toHaveAttribute('aria-pressed', 'false');
  await app.locator('.ob-panel').getByRole('button', { name: 'Save name', exact: true }).click();
  await closeModal(app);
  await expect(group(app).locator('.lead-tag')).toHaveText('Right hand');
});

test('digest_reopen: after Mark read and a closed tab, the palette opens the Digest and its Undo is there', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  const off = await digestLine(app);
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.response?.Ok?.type === 'daily')
        msg.response.Ok.digest.receipts = [{ id: 'r1', at: Date.now() - 120_000, group: 'notes', kind: 'tidy', text: 'Tidied the notes', undoable: true, undo_until: Date.now() + 3_600_000 }];
      ws.send(msg ? JSON.stringify(msg) : m);
    });
    ws.onMessage((m) => server.send(m));
  });
  await openWindow(app, {}, core);
  await app.locator('[data-digest-row]').click();
  off();
  await app.locator('.dgv [data-act="mark-read"]').click();
  await app.locator('[data-digest-tab]').hover();
  await app.getByRole('button', { name: 'Close tab Digest', exact: true }).click();
  await expect(app.locator('.dgv')).toHaveCount(0);

  const palette = app.getByRole('dialog', { name: 'Command palette' });
  await app.keyboard.press('Meta+KeyK');
  await palette.getByRole('combobox').fill('Open Digest');
  await palette.locator('[data-command="digest.open"]').click();
  await expect(app.locator('[data-digest-tab]')).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('.dgv [data-act="undo"]')).toBeVisible();
});

test('digest_and_bots_from_settings_and_bots_view: Open Digest closes the window over the tabs; a schedule row opens its schedule', async ({ app, core }) => {
  chief(core);
  core.shell(core.project('alpha'), 'a1');
  const brief = add(core, { teammate: 'mate-chief', task: 'Morning brief' }, '09:00');
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'alerts');
  await app.locator('.settings [data-open-digest]').click();
  await expect(app.getByRole('dialog', { name: 'Settings' })).toHaveCount(0);
  await expect(app.locator('[data-digest-tab]')).toHaveAttribute('aria-selected', 'true');
  await group(app).locator('.row.head').hover();
  await group(app).getByRole('button', { name: 'Open Bots', exact: true }).click();
  await bots(app).getByRole('button', { name: 'Digest', exact: true }).click();
  await expect(bots(app)).toHaveCount(0);
  await expect(app.locator('.dgv')).toBeVisible();

  await group(app).locator('.row.head').hover();
  await group(app).getByRole('button', { name: 'Open Bots', exact: true }).click();
  await bots(app).locator('.bot-row[data-bot="mate-chief"]').click();
  await bots(app).locator(`[data-bot-schedule="${brief.id}"]`).click();
  await expect(app.locator(`.schedv [data-schedule="${brief.id}"] .sched-go`)).toBeFocused();
  await expect(bots(app)).toHaveCount(0);
});

test('no_bot_yet: the empty Bots view offers the templates and a new bot where its words are', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  await openWindow(app, {}, core);
  await group(app).locator('.row.head').hover();
  await group(app).getByRole('button', { name: 'Open Bots', exact: true }).click();
  const none = bots(app).locator('.bots-none');
  await none.getByRole('button', { name: 'New bot', exact: true }).click();
  const made = app.getByRole('dialog', { name: 'New bot' });
  await expect(made).toBeVisible();
  await app.keyboard.press('Escape');
  await none.getByRole('button', { name: 'Browse starter templates' }).click();
  await expect(app.locator('[data-templates-gallery]')).toBeVisible();
});

test('settings_search_bots: "bots" in the Settings search offers Open Bots', async ({ app }) => {
  await openWindow(app);
  for (const word of ['bots', '봇', 'ボット', '机器人']) {
    await openSettings(app);
    await app.getByRole('searchbox', { name: 'Search settings' }).fill(word);
    const found = app.locator('.smatches [data-match="bots"]');
    await expect(found, word).toContainText('Open Bots');
    await found.click();
    await expect(app.getByRole('dialog', { name: 'Settings' })).toHaveCount(0);
    await expect(bots(app)).toBeVisible();
    await closeModal(app);
  }
});

/** What the window sends the core as `bot_new`, kept in order. */
async function botsAsked(app: Page) {
  const asked: Record<string, unknown>[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => ws.send(m));
    ws.onMessage((m) => {
      const r = typeof m === 'string' ? (JSON.parse(m) as { request?: Record<string, unknown> }).request : undefined;
      if (r?.op === 'bot_new') asked.push(r);
      server.send(m);
    });
  });
  return asked;
}

test('menus_close_under_settings: a sidebar menu closes when Settings opens over it, and does not float above', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  await twoMachines(app);
  await openWindow(app, {}, core);
  const settings = app.getByRole('dialog', { name: 'Settings' });
  for (const [button, name] of [[app.getByRole('button', { name: 'View options' }), 'View options'], [app.locator('.mfilter'), 'Machines']] as const) {
    await button.click();
    const menu = app.getByRole('menu', { name });
    await expect(menu.locator('button').first()).toBeFocused();
    await app.keyboard.press('Meta+Comma');
    await expect(settings).toBeVisible();
    await expect(menu, name).toHaveCount(0);
    await closeModal(app);
  }
});

test('chief_title_store_full: a title the browser cannot keep is still the title in this window', async ({ app, core }) => {
  chief(core);
  await app.addInitScript(() => {
    const set = Storage.prototype.setItem;
    set.call(localStorage, 'nunchiro.chiefTitle', 'Partner');
    Storage.prototype.setItem = function (key: string, value: string) {
      if (key === 'nunchiro.chiefTitle') throw new DOMException('full', 'QuotaExceededError');
      set.call(this, key, value);
    };
    (window as unknown as { otherWindowSets: (v: string) => void }).otherWindowSets = (v) => {
      set.call(localStorage, 'nunchiro.chiefTitle', v);
      window.dispatchEvent(new StorageEvent('storage', { key: 'nunchiro.chiefTitle' }));
    };
  });
  await openWindow(app, {}, core);
  const tag = chiefRow(app).locator('.lead-tag');
  await expect(tag).toHaveText('Partner');
  await group(app).locator('.row.head').hover();
  await group(app).getByRole('button', { name: 'Open Bots', exact: true }).click();
  await bots(app).locator('.bot-row[data-bot="mate-chief"]').click();
  const chip = bots(app).locator('[data-chief-title]');
  await chip.click();
  const field = bots(app).getByRole('textbox', { name: 'Role title' });
  await field.fill('Manager');
  await field.press('Enter');
  await expect(chip).toHaveText('Manager');
  await expect(tag).toHaveText('Manager');
  // Another window's saved choice is newer than the one this window could not keep.
  await app.evaluate(() => (window as unknown as { otherWindowSets: (v: string) => void }).otherWindowSets('Lead'));
  await expect(chip).toHaveText('Lead');
  await expect(tag).toHaveText('Lead');
});

test('set_up_keeps_the_chief_seat: edited starting notes still ask for the chief seat; another template drops it', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  const asked = await botsAsked(app);
  await openWindow(app, {}, core);
  const chiefDlg = app.getByRole('dialog', { name: 'Set up Chief' });
  await group(app).locator('[data-home-setup]').click();
  await chiefDlg.getByRole('textbox', { name: 'Name', exact: true }).fill('Kuvis');
  const chiefNotes = chiefDlg.locator('textarea');
  await chiefNotes.fill(`${await chiefNotes.inputValue()} Include Friday planning.`);
  await chiefDlg.locator('[data-new-create]').click();
  await expect.poll(() => asked.length).toBe(1);
  expect(asked[0]).toMatchObject({ name: 'Kuvis', seat: 'chief' });

  await expect(chiefDlg).toHaveCount(0);
  await group(app).locator('.row.head').hover();
  await group(app).getByRole('button', { name: 'New bot', exact: true }).click();
  const made = app.getByRole('dialog', { name: 'New bot' });
  await made.locator('[data-template="chief"]').click();
  await app.getByRole('dialog', { name: 'Set up Chief' }).locator('[data-template="docs"]').click();
  await made.getByRole('textbox', { name: 'Name', exact: true }).fill('Dori');
  const notes = made.locator('textarea');
  await notes.fill(`${await notes.inputValue()} Weekly.`);
  await made.locator('[data-new-create]').click();
  await expect.poll(() => asked.length).toBe(2);
  expect(asked[1]).not.toHaveProperty('seat');
});

test('chief_role_title_discoverable_in_setup_approvals_and_chip', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  await openWindow(app, {}, core);

  // Sidebar Chief -> Set up opens a Chief-specific setup dialog with ChiefTitlePick.
  await group(app).locator('[data-home-setup]').click();
  const dlg = app.getByRole('dialog', { name: 'Set up Chief' });
  await expect(dlg).toBeVisible();
  await expect(dlg.locator('h2')).toHaveText('Set up Chief');
  const setupPick = dlg.locator('[data-chief-pick]');
  await expect(setupPick).toBeVisible();
  const labBox = (await dlg.locator('.nb-role .nb-lab').boundingBox())!;
  const pickBox = (await setupPick.boundingBox())!;
  expect(Math.abs(labBox.x - pickBox.x), 'Role title label aligns with buttons').toBeLessThanOrEqual(1);
  await setupPick.getByRole('button', { name: 'Partner', exact: true }).click();
  const partnerDlg = app.getByRole('dialog', { name: 'Set up Partner' });
  await expect(partnerDlg.locator('h2')).toHaveText('Set up Partner');
  // Switching to another template leaves Chief setup mode and returns to normal New bot.
  await partnerDlg.locator('[data-template="docs"]').click();
  const normalDlg = app.getByRole('dialog', { name: 'New bot' });
  await expect(normalDlg.locator('h2')).toHaveText('New bot');
  await expect(normalDlg.locator('[data-chief-pick]')).toHaveCount(0);
  await normalDlg.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(group(app).locator('[data-home-setup] .nm')).toHaveText('Partner');

  // Settings > Permissions & Approvals surfaces ChiefTitlePick under the Chief section.
  await openSettings(app);
  await goPage(app, 'approvals');
  const sec = app.locator('.settings section[aria-labelledby="h-home-chief"]');
  const settingsPick = sec.locator('[data-chief-pick]');
  await expect(settingsPick).toBeVisible();
  await settingsPick.getByRole('button', { name: 'Manager', exact: true }).click();
  await expect(app.locator('.settings #h-home-chief')).toHaveText('Manager');
  await closeModal(app);
  await expect(group(app).locator('[data-home-setup] .nm')).toHaveText('Manager');
});
