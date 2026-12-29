// The skills found in the agents' folders stand on the Skills tab, eight at first; the style of Auto is one control under the accounts, and Advanced follows it.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { type Core, expect, openWindow, test } from './fixtures';
import { repo } from './leader-990';
import { closeSettings, openRouting, openSettings } from './settings-modal';
import { addSkill, extTab, goPage } from './settings-nav';

/** Eleven skills in the project's folder for Claude and one for Codex, with the Extensions page open. */
async function openFound(app: Page, core: Core) {
  const project = repo(core, 'library');
  const add = (folder: string, name: string) => {
    fs.mkdirSync(path.join(project, folder, name), { recursive: true });
    fs.writeFileSync(path.join(project, folder, name, 'SKILL.md'), 'Read ' + name);
  };
  for (let i = 0; i < 11; i++) add('.claude/skills', `skill-${String(i).padStart(2, '0')}`);
  add('.codex/skills', 'tidy');
  core.shell(project, 'library'); // Extensions lists skills from the active project.
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'extensions');
  const section = app.getByRole('region', { name: /^Found in your agents/ });
  return { project, section, rows: section.locator('.srow:has(.snm)') };
}

test('found_skills_stand_on_the_skills_tab: eight rows until asked, inside the tab, and on no other tab', async ({ app, core }) => {
  const { section, rows } = await openFound(app, core);
  await expect(section.getByRole('heading')).toHaveText('Found in your agents');
  await expect(section.locator('.lede')).toHaveText('Skills in the folders that your agents read: 12. The original stays where it is.');
  await expect(rows).toHaveCount(8);
  await expect(app.getByRole('tabpanel').locator('.skill-lib')).toHaveCount(1);
  await section.getByRole('button', { name: 'Show all 12' }).click();
  await expect(rows).toHaveCount(12);
  await section.getByRole('button', { name: 'Show fewer' }).click();
  await expect(rows).toHaveCount(8);
  for (const name of ['Hooks', 'Agent plugins', 'MCP servers'] as const) {
    await extTab(app, name);
    await expect(section, name).toBeHidden();
  }
  await extTab(app, 'Skills');
  await expect(section).toBeVisible();
});

test('tab_counts_match_the_rows: the tabs stand in the order of the design, and each number is the number of its rows', async ({ app, core }) => {
  const hook = path.join(core.home, 'extensions/my-hooks/hooks');
  fs.mkdirSync(hook, { recursive: true });
  fs.writeFileSync(path.join(hook, 'hooks.json'), JSON.stringify({ hooks: { Stop: [{ hooks: [{ type: 'command', command: './done.sh' }] }] } }));
  await openFound(app, core);
  // Skills: two of Nunchiro and twelve found. Hooks: the one of Nunchiro and my-hooks.
  await expect(app.locator('.settings').getByRole('tab')).toHaveText(['Skills 14', 'MCP servers 0', 'Hooks 2', 'Agent plugins 0']);
  await extTab(app, 'Hooks');
  await expect(app.getByRole('tabpanel').locator('[data-row^="ext:"]:visible')).toHaveCount(2);
});

test('tab_counts_only_shown_rows: when a read fails, its tab says no number', async ({ app, core }) => {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op === 'quit_settings') return ws.send(JSON.stringify({ id: msg.id, response: { Err: 'settings unreadable' } }));
      server.send(m);
    });
  });
  await openFound(app, core);
  await expect(app.locator('.settings').getByRole('tab')).toHaveText(['Skills', 'MCP servers 0', 'Hooks', 'Agent plugins 0']);
  await expect(app.locator('[data-row="ext:nunchiro-hooks"]')).toHaveCount(0);
});

test('found_skills_search: a name or a folder finds rows past the first eight, and no match says so', async ({ app, core }) => {
  const { section, rows } = await openFound(app, core);
  const search = app.getByRole('searchbox', { name: 'Search skills' });
  await search.fill('SKILL-10');
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText('skill-10');
  await search.fill('.codex');
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText('tidy');
  await search.fill('nothing-here');
  await expect(rows).toHaveCount(0);
  await expect(section.getByRole('status')).toHaveText('Nothing here has these words.');
  await search.fill('');
  await expect(rows).toHaveCount(8);
});

test('found_skills_search_can_be_cleared: the search stays while it filters, also when few skills are left', async ({ app, core }) => {
  const { project, section, rows } = await openFound(app, core);
  const search = app.getByRole('searchbox', { name: 'Search skills' });
  await search.fill('skill-10');
  await expect(rows).toHaveCount(1);
  for (const n of ['07', '08', '09', '10']) fs.rmSync(path.join(project, '.claude/skills', `skill-${n}`), { recursive: true });
  // An inspected folder, a refused one too, reads the list again.
  const own = app.locator('section[aria-labelledby="h-ext-skills"]');
  await addSkill(app, 'Add a skill from a folder');
  await own.getByLabel('Local skill folder path').fill('/no/such/folder');
  await own.getByRole('button', { name: 'Inspect folder' }).click();
  await expect(section.getByRole('status')).toHaveText('Nothing here has these words.');
  await search.fill('');
  await expect(rows).toHaveCount(8);
  await expect(search).toBeVisible();
});

test('found_skills_say_their_folder: each row names its real folder, and the searched folders are folded', async ({ app, core }) => {
  const { section, rows } = await openFound(app, core);
  await expect(rows.first().locator('.lib-from')).toHaveText('library/.claude/skills');
  await expect(rows.first().getByRole('switch')).toHaveCount(0);
  const folders = section.locator('details');
  await expect(folders).not.toHaveAttribute('open', '');
  await folders.locator('summary').click();
  await expect(folders.locator('[data-menu="path"]').first()).toBeVisible();
});

test('found_skills_say_what_they_do: a row has the description of its skill, and the search finds its words', async ({ app, core }) => {
  const { project, rows } = await openFound(app, core);
  const say = (name: string, text: string) => {
    fs.mkdirSync(path.join(project, '.claude/skills', name), { recursive: true });
    fs.writeFileSync(path.join(project, '.claude/skills', name, 'SKILL.md'), text);
  };
  say('alpha', '---\nname: alpha\ndescription: Compares two <b>screens</b>\n---\nCompare');
  say('beta', '');
  await closeSettings(app);
  await openSettings(app);
  await goPage(app, 'extensions');
  const row = (name: string) => rows.filter({ has: app.locator('.snm', { hasText: name }) });
  await expect(row('alpha').locator('.sds')).toHaveText('Compares two <b>screens</b>'); // text of a file, never markup
  await expect(row('beta').locator('.sds')).toHaveText('No description');
  await app.getByRole('searchbox', { name: 'Search skills' }).fill('two screens');
  await expect(rows).toHaveCount(1);
  await expect(rows).toContainText('alpha');
});

test('found_skills_say_when_their_folder_is_a_link: only such a row has the words, and the sign beside the text says what it means', async ({ app, core, browserName }) => {
  const { project, section, rows } = await openFound(app, core);
  const sign = section.getByRole('button', { name: 'About Linked folder' });
  await expect(section).not.toContainText('Scoped');
  await expect(section).not.toContainText('Linked folder');
  await expect(sign).toHaveCount(0);
  fs.symlinkSync(path.join(project, '.claude/skills/skill-03'), path.join(project, '.claude/skills/alias'));
  await closeSettings(app);
  await openSettings(app);
  await goPage(app, 'extensions');
  await expect(rows.filter({ hasText: 'Linked folder' }).locator('.snm')).toHaveText(['alias']);
  await expect(sign).toHaveAccessibleDescription(/is a link to another place\. A session that starts with chosen skills only cannot get it\./);
  await sign.scrollIntoViewIfNeeded(); // a scroll closes a tooltip
  await section.getByRole('combobox', { name: 'Folder' }).focus();
  await app.keyboard.press(browserName === 'webkit' ? 'Alt+Shift+Tab' : 'Shift+Tab'); // WebKit's Tab skips buttons, as Safari's does
  await expect(sign).toBeFocused();
  await expect(app.locator('.apptip')).toContainText('is a link to another place');
});

/** `shared` and `mixed` in both folders of the project: a real folder in one, a link in the other. */
async function inTwoFolders(app: Page, core: Core) {
  const found = await openFound(app, core);
  const dir = (folder: string, name: string) => path.join(found.project, folder, name);
  const say = (at: string, about: string) => {
    fs.mkdirSync(at, { recursive: true });
    fs.writeFileSync(path.join(at, 'SKILL.md'), `---\ndescription: ${about}\n---\nDo it`);
  };
  say(dir('.claude/skills', 'shared'), 'First text');
  say(dir('.codex/skills', 'other'), 'Second text');
  fs.symlinkSync(dir('.codex/skills', 'other'), dir('.codex/skills', 'shared'));
  fs.symlinkSync(dir('.claude/skills', 'shared'), dir('.claude/skills', 'mixed'));
  say(dir('.codex/skills', 'mixed'), 'Third text');
  await closeSettings(app);
  await openSettings(app);
  await goPage(app, 'extensions');
  const row = (name: string) => found.rows.filter({ has: app.locator('.snm', { hasText: name }) });
  return { ...found, row, folder: found.section.getByRole('combobox', { name: 'Folder' }), search: app.getByRole('searchbox', { name: 'Search skills' }) };
}

test('found_skills_search_in_the_chosen_folder: the search reads the folder and the text that the row shows', async ({ app, core }) => {
  const { rows, folder, search } = await inTwoFolders(app, core);
  await folder.selectOption({ label: 'library/.codex/skills' });
  await search.fill('.codex shared');
  await expect(rows.locator('.snm')).toHaveText(['shared']);
  await expect(rows.locator('.sds')).toHaveText(['Second text']);
  await search.fill('.claude');
  await expect(rows).toHaveCount(0);
  await search.fill('second text');
  await expect(rows.locator('.snm')).toHaveText(['other', 'shared']);
});

test('found_skills_link_of_the_chosen_folder: "Linked folder" and its sign follow the chosen folder, in both directions', async ({ app, core }) => {
  const { section, row, folder, search } = await inTwoFolders(app, core);
  const sign = section.getByRole('button', { name: 'About Linked folder' });
  await search.fill('d'); // all rows, not the first eight
  await folder.selectOption({ label: 'library/.codex/skills' });
  await expect(row('shared')).toContainText('Linked folder');
  await expect(row('mixed')).not.toContainText('Linked folder');
  await expect(sign).toHaveCount(1);
  await folder.selectOption({ label: 'library/.claude/skills' });
  await expect(row('shared')).not.toContainText('Linked folder');
  await expect(row('mixed')).toContainText('Linked folder');
});

test('found_skills_of_the_home_folder: when the project is the home folder, each folder and each of its skills stands there once', async ({ app, core }) => {
  // The core reads the folders of the project and of the user: here they are the same.
  const home = fs.realpathSync(path.join(core.home, 'sentinel-home'));
  for (const at of ['.claude/skills/one', '.claude/skills/two', '.codex/skills/three']) {
    fs.mkdirSync(path.join(home, at), { recursive: true });
    fs.writeFileSync(path.join(home, at, 'SKILL.md'), 'Do it');
  }
  core.shell(home, 'home');
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'extensions');
  const section = app.getByRole('region', { name: /^Found in your agents/ });
  const folder = section.getByRole('combobox', { name: 'Folder' });
  await expect.soft(folder.locator('option')).toHaveText(['All folders', 'sentinel-home/.claude/skills', 'sentinel-home/.codex/skills']);
  await folder.selectOption({ label: 'sentinel-home/.claude/skills' });
  await expect(section.locator('.srow:has(.snm) .snm')).toHaveText(['one', 'two']);
});

test('found_skills_filter_by_folder: one folder shows every skill that lies in it, together with the search', async ({ app, core }) => {
  const { project, section, rows } = await openFound(app, core);
  // The same name in two folders: the list has it once, and both folders have it.
  fs.mkdirSync(path.join(project, '.codex/skills/skill-03'), { recursive: true });
  fs.writeFileSync(path.join(project, '.codex/skills/skill-03/SKILL.md'), 'Read skill-03');
  await closeSettings(app);
  await openSettings(app);
  await goPage(app, 'extensions');
  const folder = section.getByRole('combobox', { name: 'Folder' });
  // Only folders that hold a found skill.
  await expect(folder.locator('option')).toHaveText(['All folders', 'library/.claude/skills', 'library/.codex/skills']);
  await folder.selectOption({ label: 'library/.codex/skills' });
  await expect(rows.locator('.snm')).toHaveText(['skill-03', 'tidy']);
  // Each row names the chosen folder, also a skill that the list takes from another one.
  await expect(rows.locator('.lib-from')).toHaveText(['library/.codex/skills', 'library/.codex/skills']);
  const [choice, card] = [(await folder.boundingBox())!, (await section.locator('.scard').boundingBox())!];
  expect(card.y - (choice.y + choice.height), 'the choice does not touch the card').toBeGreaterThanOrEqual(6);
  await expect(app.locator('.settings').getByRole('tab').first()).toHaveText('Skills 14'); // the number of the tab does not follow the choice
  await app.getByRole('searchbox', { name: 'Search skills' }).fill('skill-0');
  await expect(rows.locator('.snm')).toHaveText(['skill-03']);
  await app.getByRole('searchbox', { name: 'Search skills' }).fill('');
  await folder.selectOption({ label: 'All folders' });
  await expect(rows).toHaveCount(8);
});

test('found_skills_of_an_older_core: without descriptions and folders a row shows its folder, and there is no choice', async ({ app, core }) => {
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      const msg = typeof m === 'string' && m.includes('folders') ? JSON.parse(m) : null;
      const text = msg?.response?.Ok?.text;
      if (typeof text !== 'string') return ws.send(m);
      const list = JSON.parse(text);
      for (const s of list.skills ?? []) (delete s.description, delete s.folders);
      msg.response.Ok.text = JSON.stringify(list);
      ws.send(JSON.stringify(msg));
    });
  });
  const { section, rows } = await openFound(app, core);
  await expect(rows.first().locator('.sds')).toHaveText('library/.claude/skills');
  await expect(section.getByRole('combobox')).toHaveCount(0);
});

test('added_skills_stand_beside_your_own: a folder is inspected from the card of your own skills, waits, and then has a row there', async ({ app, core }) => {
  const { project, section } = await openFound(app, core);
  const own = app.locator('section[aria-labelledby="h-ext-skills"]');
  const input = own.getByLabel('Local skill folder path');
  const button = own.getByRole('button', { name: 'Inspect folder' });
  await expect(input).toHaveCount(0);
  await addSkill(app, 'Add a skill from a folder');
  await expect(input).toBeFocused();
  await expect(section.getByLabel('Local skill folder path')).toHaveCount(0);
  const [a, b] = [(await input.boundingBox())!, (await button.boundingBox())!];
  expect(a.width, 'room for a path').toBeGreaterThan(300);
  expect(b.x - (a.x + a.width)).toBeGreaterThanOrEqual(8);
  const folder = path.join(project, 'notes-helper');
  fs.mkdirSync(folder);
  fs.writeFileSync(path.join(folder, 'SKILL.md'), '---\nname: notes-helper\ndescription: Reads notes\n---\nRead notes');
  await input.fill(folder);
  await button.click();
  await expect(own.getByRole('status')).toContainText('notes-helper');
  await expect(input).toHaveCount(0); // done: the form closes, and the line above says what waits
  await expect(app.locator('.ext-bar').getByRole('button', { name: 'Add skill' })).toBeFocused();
  await closeSettings(app);
  await app.locator('#icon-decisions').click();
  await app.locator('.dw').getByRole('button', { name: 'Approve & install' }).click();
  await expect(app.locator('.dw').getByRole('button', { name: 'Approve & install' })).toHaveCount(0);
  await openSettings(app);
  await goPage(app, 'extensions');
  await expect(own.locator('.srow', { hasText: 'notes-helper' })).toContainText('Added from a folder. Read-only');
  await expect(own).not.toContainText('You have not added any skills yet.');
  // The copy keeps its source, and the text over the card is true for it as well.
  const copy = own.locator('.srow', { hasText: 'Added from a folder.' });
  await expect(copy.locator('[title*="/library/vault/"]')).toBeVisible();
  await expect(own).not.toContainText('Scoped');
  await expect(copy.getByRole('switch')).toHaveCount(0);
  await expect(own.getByRole('button', { name: 'About Skills' })).toHaveAccessibleDescription(/is an approved copy that Nunchiro keeps in its own place\. It has no switch\./);
  await expect(section.locator('.lede')).toContainText('that your agents read: 12.');
  await addSkill(app, 'Add a skill from a folder');
  await input.fill('/no/such/folder');
  await button.click();
  await expect(own.getByRole('alert')).toBeVisible();
  await expect(section.getByRole('alert')).toHaveCount(0);
});

for (const scheme of ['light', 'dark'] as const)
  test(`skill_library_layout_${scheme}: found skills stand in line with your own, and nothing leaves its card at each width`, async ({ app, core }) => {
    await app.emulateMedia({ colorScheme: scheme });
    const { section, rows } = await openFound(app, core);
    const own = app.locator('section[aria-labelledby="h-ext-skills"]');
    const box = async (l: Locator) => (await l.boundingBox())!;
    await addSkill(app, 'Add a skill from a folder');
    // 640: at less, the Settings menu leaves almost no room for any page.
    for (const width of [1440, 1024, 640]) {
      await app.setViewportSize({ width, height: 900 });
      const [mine, found] = [await box(own.locator('.scard')), await box(section.locator('.scard'))];
      expect(found.x, `${width}: cards start in line`).toBeCloseTo(mine.x, 0);
      expect(found.width, `${width}: cards are equally wide`).toBeCloseTo(mine.width, 0);
      expect(found.y, `${width}: found skills come after your own`).toBeGreaterThan(mine.y + mine.height);
      expect((await box(rows.first().locator('.snm'))).x).toBeCloseTo((await box(own.locator('.lib-add .snm'))).x, 0);
      for (const part of await app.locator('.lib-add input, .lib-add button, .skill-lib .srow .snm, .skill-lib .srow .sds, .skill-lib .lib-from').all()) {
        const b = await box(part);
        expect(b.x + b.width, `${width}: ${await part.textContent()}`).toBeLessThanOrEqual(found.x + found.width + 0.5);
      }
    }
  });

/** A hook item and a skill item in the extensions folder. */
function addItems(core: Core) {
  const put = (file: string, text: string) => {
    fs.mkdirSync(path.dirname(path.join(core.home, 'extensions', file)), { recursive: true });
    fs.writeFileSync(path.join(core.home, 'extensions', file), text);
  };
  put('my-hooks/hooks/hooks.json', JSON.stringify({ hooks: { Stop: [{ hooks: [{ type: 'command', command: './done.sh' }] }] } }));
  put('my-skill/skills/my-skill/SKILL.md', '---\nname: my-skill\ndescription: Writes notes\n---\nWrite notes');
}

test('in_nunchiro_is_one_section: the skills and hooks of Nunchiro stand in one card with your own, on each tab its rows', async ({ app, core }) => {
  addItems(core);
  await openFound(app, core);
  const own = app.getByRole('region', { name: /^In Nunchiro/ });
  const names = own.locator('.srow:visible:has([role="switch"]) .snm > span:first-child');
  await expect(own.locator('.scard')).toHaveCount(1);
  await expect(names).toHaveText(['Nunchiro skill', 'Orchestration skill for new sessions', 'my-skill']);
  await expect(app.locator('.ext-bar').getByRole('button', { name: 'Add skill' })).toBeVisible();
  await expect(app.getByRole('button', { name: 'New hook' })).toHaveCount(0);
  await expect(own.locator('.lib-add')).toHaveCount(0);
  await expect(app.getByRole('heading', { name: 'Your extensions' })).toHaveCount(0);
  await extTab(app, 'Hooks');
  await expect(names).toHaveCount(2);
  await expect(names.last()).toHaveText('my-hooks');
  await expect(own.getByText('A hook runs a command by itself at a fixed moment')).toBeVisible();
  await expect(app.getByRole('button', { name: 'New hook' })).toBeVisible();
  await expect(app.locator('.ext-bar').getByRole('button', { name: 'Add skill' })).toHaveCount(0);
  await extTab(app, 'MCP servers');
  await expect(own).toBeHidden();
});

test('add_skill_menu: one button beside the search opens both ways to add a skill, also by keyboard', async ({ app, core }) => {
  await openFound(app, core);
  const own = app.getByRole('region', { name: /^In Nunchiro/ });
  const add = app.locator('.ext-bar').getByRole('button', { name: 'Add skill', exact: true });
  const menu = app.getByRole('menu', { name: 'Add skill' });
  await expect(add).toHaveAttribute('aria-haspopup', 'menu');
  await add.press('Enter');
  await expect(menu.getByRole('menuitem')).toHaveText(['New skill', 'Add a skill from a folder']);
  await expect(menu.getByRole('menuitem').first()).toBeFocused();
  // Escape closes the menu only, not Settings.
  await app.keyboard.press('Escape');
  await expect(menu).toHaveCount(0);
  await expect(add).toBeFocused();
  await add.press('Enter');
  await app.keyboard.press('ArrowDown');
  await app.keyboard.press('Enter');
  const folder = own.getByRole('form', { name: 'Add a skill from a folder' });
  await expect(folder.getByRole('textbox', { name: 'Local skill folder path' })).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(folder).toHaveCount(0);
  await expect(add).toBeFocused();
  await add.press('Enter');
  await app.keyboard.press('Enter');
  const made = own.getByRole('form', { name: 'New skill' });
  await expect(made.getByRole('textbox', { name: 'Name' })).toBeFocused();
  await made.getByRole('button', { name: 'Cancel' }).click();
  await expect(made).toHaveCount(0);
  await expect(add).toBeFocused();
});

test('each_way_to_add_keeps_its_draft: another way to add closes the form and not its words; Cancel ends them', async ({ app, core }) => {
  await openFound(app, core);
  const own = app.getByRole('region', { name: /^In Nunchiro/ });
  const [name, about, folder] = ['Name', 'What it is for, in one line', 'Local skill folder path'].map((label) => own.getByRole('textbox', { name: label }));
  await addSkill(app, 'New skill');
  await name.fill('my-notes');
  await about.fill('Writes notes');
  await addSkill(app, 'Add a skill from a folder');
  await folder.fill('/some/folder');
  await addSkill(app, 'New skill');
  await expect(name).toHaveValue('my-notes');
  await expect(about).toHaveValue('Writes notes');
  await addSkill(app, 'Add a skill from a folder');
  await expect(folder).toHaveValue('/some/folder');
  await own.getByRole('button', { name: 'Cancel' }).click();
  await addSkill(app, 'New skill');
  await expect(name).toHaveValue('my-notes');
  await own.getByRole('button', { name: 'Cancel' }).click();
  await addSkill(app, 'New skill');
  await expect(name).toHaveValue('');
  await expect(about).toHaveValue('');
});

/** Keeps the answers to the window's requests that hold `words`, until `release`. */
async function holdAnswers(app: Page, words: string) {
  const held: (() => void)[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const ids = new Set<unknown>();
    ws.onMessage((m) => {
      if (typeof m === 'string' && m.includes(words)) ids.add(JSON.parse(m).id);
      server.send(m);
    });
    server.onMessage((m) => {
      const id = typeof m === 'string' && ids.size ? JSON.parse(m).id : undefined;
      if (id !== undefined && ids.has(id)) held.push(() => ws.send(m));
      else ws.send(m);
    });
  });
  return { held, release: () => held.splice(0).forEach((send) => send()) };
}

test('late_answer_of_an_inspection: after Cancel it closes no other form, clears no words, and the skill still waits', async ({ app, core }) => {
  const { held, release } = await holdAnswers(app, '"stage"');
  const { project } = await openFound(app, core);
  const own = app.getByRole('region', { name: /^In Nunchiro/ });
  const [name, folder] = ['Name', 'Local skill folder path'].map((label) => own.getByRole('textbox', { name: label }));
  const inspect = async (skill: string) => {
    fs.mkdirSync(path.join(project, skill));
    fs.writeFileSync(path.join(project, skill, 'SKILL.md'), `---\nname: ${skill}\ndescription: Reads notes\n---\nRead notes`);
    await addSkill(app, 'Add a skill from a folder');
    await folder.fill(path.join(project, skill));
    await own.getByRole('button', { name: 'Inspect folder' }).click();
    await expect.poll(() => held.length).toBe(1);
    await own.getByRole('button', { name: 'Cancel' }).click();
  };
  await inspect('one-helper');
  await addSkill(app, 'New skill');
  await name.fill('my-notes');
  release();
  await expect(own.getByRole('status').filter({ hasText: 'one-helper' })).toBeVisible();
  await expect(name).toHaveValue('my-notes');
  await expect(name).toBeFocused();
  // The same form, opened again, is another one.
  await inspect('two-helper');
  await addSkill(app, 'Add a skill from a folder');
  await folder.fill('/another/folder');
  release();
  await expect(own.getByRole('status').filter({ hasText: 'two-helper' })).toBeVisible();
  await expect(folder).toHaveValue('/another/folder');
  await expect(folder).toBeFocused();
});

test('late_answer_of_a_new_skill: after Cancel it closes no other form and opens no row', async ({ app, core }) => {
  const { held, release } = await holdAnswers(app, '"extensions_skill_new"');
  await openFound(app, core);
  const own = app.getByRole('region', { name: /^In Nunchiro/ });
  const folder = own.getByRole('textbox', { name: 'Local skill folder path' });
  await addSkill(app, 'New skill');
  await own.getByRole('textbox', { name: 'Name' }).fill('my-notes');
  await own.getByRole('textbox', { name: 'What it is for, in one line' }).fill('Writes notes');
  await own.getByRole('button', { name: 'Create' }).click();
  await expect.poll(() => held.length).toBe(1);
  await own.getByRole('button', { name: 'Cancel' }).click();
  await addSkill(app, 'Add a skill from a folder');
  await folder.fill('/some/folder');
  release();
  await expect(app.locator('[data-row="ext:custom:my-notes"]')).toBeVisible();
  await expect(folder).toHaveValue('/some/folder');
  await expect(folder).toBeFocused();
  await expect(own.locator('.extv')).toHaveCount(0);
});

test('in_nunchiro_says_one_sentence: the rest stands behind the info sign, which opens by keyboard', async ({ app, core, browserName }) => {
  await openFound(app, core);
  const own = app.getByRole('region', { name: /^In Nunchiro/ });
  const lede = own.locator('.lede:not([role="status"])'); // not the line that says that the settings are read
  await expect(lede).toHaveText('What you turn on here goes into new sessions.');
  const info = own.getByRole('button', { name: 'About Skills' });
  await expect(info).toHaveAccessibleDescription(/^Skills in the extensions folder: .* Codex sessions do not load them\.$/);
  await app.locator('.ext-bar').getByRole('button', { name: 'Add skill' }).focus();
  await app.keyboard.press(browserName === 'webkit' ? 'Alt+Tab' : 'Tab'); // WebKit's Tab skips buttons, as Safari's does
  await expect(info).toBeFocused();
  await expect(app.locator('.apptip')).toContainText('is an approved copy that Nunchiro keeps in its own place');
  await extTab(app, 'Hooks');
  await expect(lede).toHaveText('A hook runs a command by itself at a fixed moment, for example before the agent uses a tool. The agent does not decide about it.');
  await expect(own.getByRole('button', { name: 'About Hooks' })).toHaveAccessibleDescription(/^Each hook you add here is a folder of plain files/);
});

test('tab_search_keeps_an_open_row: the search looks at the shown tab only, keeps its words, and hides no open row', async ({ app, core }) => {
  addItems(core);
  await openFound(app, core);
  const row = (id: string) => app.locator(`[data-row="ext:${id}"]`);
  const tabs = app.locator('.settings').getByRole('tab');
  // A number appears when its list has been read; without the wait, `before` could be the names alone.
  await expect(tabs).toHaveText([/\d$/, /\d$/, /\d$/, /\d$/]);
  const before = await tabs.allTextContents();
  await app.getByRole('searchbox', { name: 'Search skills' }).fill('writes notes');
  await expect(row('custom:my-skill')).toBeVisible();
  await expect(row('nunchiro')).toBeHidden();
  await expect(tabs).toHaveText(before);
  // The open files of a skill stay, whatever the words are.
  await row('custom:my-skill').getByRole('button', { name: 'Edit the files of my-skill' }).click();
  await app.getByRole('searchbox', { name: 'Search skills' }).fill('nothing-here');
  await expect(row('custom:my-skill')).toBeVisible();
  await expect(app.locator('.extv textarea')).toBeVisible();
  await row('custom:my-skill').getByRole('button', { name: 'Edit the files of my-skill' }).click();
  await expect(row('custom:my-skill')).toBeHidden();
  await expect(app.getByRole('region', { name: /^In Nunchiro/ }).getByRole('status')).toHaveText('Nothing here has these words.');
  // Another tab has its own words; a hook is found by its command.
  await extTab(app, 'Hooks');
  const hooks = app.getByRole('searchbox', { name: 'Search hooks' });
  await expect(hooks).toHaveValue('');
  await hooks.fill('done.sh');
  await expect(row('custom:my-hooks')).toBeVisible();
  await expect(row('nunchiro-hooks')).toBeHidden();
  await extTab(app, 'Skills');
  await expect(app.getByRole('searchbox', { name: 'Search skills' })).toHaveValue('nothing-here');
  await extTab(app, 'Agent plugins');
  await expect(app.locator('.ext-page').getByRole('searchbox')).toHaveCount(0);
});

test('mcp_search_keeps_the_add_form: servers are found by name or command, and the form and the server just added stay', async ({ app, core }) => {
  await openFound(app, core);
  await extTab(app, 'MCP servers');
  const own = app.locator('[data-mcp="own"]');
  const add = async (name: string, command: string) => {
    await own.getByRole('textbox', { name: 'Command', exact: true }).fill(command);
    await own.getByRole('textbox', { name: 'Server name' }).fill(name);
    await own.locator('button[type="submit"]').click();
    await expect(own.locator('.srow .mono', { hasText: name }).first()).toBeVisible();
  };
  await add('first', 'node one.js');
  await add('second', 'node two.js');
  const row = (name: string) => own.locator('.srow').filter({ has: app.locator('.snm', { hasText: name }) });
  const search = app.getByRole('searchbox', { name: 'Search servers' });
  await search.fill('one.js');
  await expect(row('first')).toBeVisible();
  await expect(row('second')).toBeVisible(); // just added: its line offers the restart
  await search.fill('two.js');
  await expect(row('first')).toBeHidden();
  await search.fill('nothing-here');
  await expect(own.locator('form')).toBeVisible();
  await expect(own.locator('.ext-added')).toBeVisible();
  await search.fill('');
  await expect(row('first')).toBeVisible();
});

test('reset_waits_for_the_search: while the search hides rows, the reset of the card is off and says what to do', async ({ app, core }) => {
  addItems(core);
  await openFound(app, core);
  await extTab(app, 'Hooks');
  const own = app.getByRole('region', { name: /^In Nunchiro/ });
  const hooks = app.locator('[data-row="ext:nunchiro-hooks"]').getByRole('switch');
  const reset = own.getByRole('button', { name: 'Reset Nunchiro defaults to defaults' });
  const search = app.getByRole('searchbox', { name: 'Search hooks' });
  await hooks.click();
  await expect(reset).toBeEnabled();
  await search.fill('done.sh');
  await expect(hooks).toBeHidden();
  await expect(reset).toBeDisabled();
  await expect(reset).toHaveAccessibleDescription('Clear search');
  await own.getByRole('button', { name: 'Clear search' }).click();
  await expect(search).toHaveValue('');
  await expect(search).toBeFocused();
  await expect(hooks).not.toBeChecked();
  await reset.click();
  await expect(hooks).toBeChecked();
});

/** Keeps the requests of one kind from the core until they are released. */
async function holdRequests(app: Page) {
  let hold = '';
  let kept: (() => void)[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const op = typeof m === 'string' && JSON.parse(m)?.request?.op;
      if (hold && op === hold) kept.push(() => server.send(m));
      else server.send(m);
    });
  });
  return {
    /** `press` sends a request of this kind, and the core does not get it yet. */
    during: async (op: string, press: () => Promise<void>) => {
      hold = op;
      await press();
      await expect.poll(() => kept.length).toBe(1);
    },
    release: () => ((hold = ''), kept.forEach((f) => f()), (kept = [])),
  };
}

test('search_keeps_a_pressed_switch: a row stays until the core has answered its switch', async ({ app, core }) => {
  addItems(core);
  const { during, release } = await holdRequests(app);
  await openFound(app, core);
  await extTab(app, 'Hooks');
  const search = app.getByRole('searchbox', { name: 'Search hooks' });
  // A custom hook: the list is read again before the question.
  const mine = app.locator('[data-row="ext:custom:my-hooks"]');
  await during('extensions_list', () => mine.getByRole('switch').click());
  await search.fill('nothing-here');
  await expect(app.locator('[data-row="ext:nunchiro-hooks"]')).toBeHidden();
  await expect(mine).toBeVisible();
  release();
  await app.getByRole('alertdialog', { name: 'Turn on the hook “my-hooks”?' }).getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(mine).toBeHidden();
  // Nunchiro's own hooks: the save itself is slow.
  await search.fill('');
  const hooks = app.locator('[data-row="ext:nunchiro-hooks"]');
  await during('quit_settings', () => hooks.getByRole('switch').click());
  await search.fill('nothing-here');
  await expect(mine).toBeHidden();
  await expect(hooks).toBeVisible();
  release();
  await expect(hooks).toBeHidden();
});

for (const close of ['Cancel', 'Escape'] as const)
  test(`search_keeps_a_hook_that_is_saved_${close.toLowerCase()}: the question can close before the core has answered, and the row still waits for the answer`, async ({ app, core }) => {
    addItems(core);
    const { during, release } = await holdRequests(app);
    await openFound(app, core);
    await extTab(app, 'Hooks');
    const search = app.getByRole('searchbox', { name: 'Search hooks' });
    const mine = app.locator('[data-row="ext:custom:my-hooks"]');
    await during('extensions_list', () => mine.getByRole('switch').click());
    await search.fill('nothing-here');
    release();
    const question = app.getByRole('alertdialog', { name: 'Turn on the hook “my-hooks”?' });
    await during('quit_settings', () => question.getByRole('button', { name: 'Turn on', exact: true }).click());
    if (close === 'Escape') await app.keyboard.press('Escape');
    else await question.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(question).toBeHidden();
    await expect(mine).toBeVisible();
    release();
    await expect(mine).toBeHidden();
    await search.fill('');
    await expect(mine.getByRole('switch')).toBeChecked();
  });

test('search_keeps_a_row_that_is_removed: Cancel does not hide the row before the core has answered', async ({ app, core }) => {
  addItems(core);
  const { during, release } = await holdRequests(app);
  await openFound(app, core);
  await extTab(app, 'Hooks');
  const mine = app.locator('[data-row="ext:custom:my-hooks"]');
  await mine.getByRole('button', { name: /^Remove/ }).click();
  const question = app.locator('.ext-remove');
  await app.getByRole('searchbox', { name: 'Search hooks' }).fill('nothing-here');
  await during('extensions_item_remove', () => question.getByRole('button', { name: 'Remove', exact: true }).click());
  await question.getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(question).toHaveCount(0);
  await expect(mine).toBeVisible();
  release();
  await expect(mine).toHaveCount(0);
});

test('skill_library_has_the_sizes_of_its_design: the rows and the place of the buttons', async ({ app, core }) => {
  addItems(core);
  await app.setViewportSize({ width: 1440, height: 900 });
  const { section, rows } = await openFound(app, core);
  const own = app.getByRole('region', { name: /^In Nunchiro/ });
  const row = (id: string) => app.locator(`[data-row="ext:${id}"]`);
  const box = async (l: Locator) => (await l.boundingBox())!;
  const height = async (l: Locator) => (await box(l)).height;
  const bar = await box(app.locator('.ext-bar'));
  expect(bar.width, 'the column of every Settings page').toBeCloseTo(760, 0);
  // A closed row is a name and one line; an open one shows its whole text.
  for (const l of [rows.first(), row('nunchiro'), own.locator('.srow', { hasText: 'Orchestration skill for new sessions' }), row('custom:my-skill')]) {
    expect(await height(l)).toBeGreaterThanOrEqual(50);
    expect(await height(l)).toBeLessThanOrEqual(56);
  }
  for (const l of await own.locator('.srow:visible:has([role="switch"])').all()) {
    const [r, s] = [await box(l), await box(l.getByRole('switch'))];
    expect(Math.abs(r.y + r.height / 2 - s.y - s.height / 2), 'the switch stands in the middle of its row').toBeLessThanOrEqual(1);
  }
  await expect(row('nunchiro').locator('.ext-meta')).toBeHidden();
  await row('nunchiro').getByRole('button', { name: /^View/ }).click();
  await expect(row('nunchiro').locator('.ext-meta')).toBeVisible();
  expect(await height(row('nunchiro'))).toBeGreaterThan(70);
  await row('nunchiro').getByRole('button', { name: /^View/ }).click();
  await expect(row('nunchiro')).toContainText('· Built in');
  await expect(own.locator('.chip.tag:visible')).toHaveCount(0);
  // Every row of a card starts at the same place.
  expect((await box(own.locator('.ext-dir:visible'))).x).toBeCloseTo((await box(row('nunchiro').locator('.snm'))).x, 0);
  expect((await box(section)).y, 'the found skills begin in the first window').toBeLessThan(800);
  const inBar = async (name: string) => {
    const b = await box(app.locator('.ext-bar').getByRole('button', { name, exact: true }));
    const line = await box(app.locator('.ext-bar'));
    expect(b.y).toBeGreaterThanOrEqual(line.y - 1);
    expect(b.x + b.width).toBeCloseTo(line.x + line.width, 0);
  };
  await inBar('Add skill');
  await extTab(app, 'Hooks');
  await expect(row('nunchiro-hooks')).toContainText('· Built in');
  await inBar('New hook');
  await extTab(app, 'MCP servers');
  await inBar('Add a server');
  await app.locator('.ext-bar').getByRole('button', { name: 'Add a server', exact: true }).click();
  await expect(app.locator('[data-mcp="own"]').getByRole('textbox', { name: 'Command', exact: true })).toBeFocused();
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
  // The design book's segmented control (docs/design/design-book, Controls): parts 24 high, 2 px apart.
  const parts = await Promise.all((await choices.locator('label').all()).map(box));
  expect(parts).toHaveLength(5);
  for (const [i, part] of parts.entries()) {
    expect(part.height).toBeCloseTo(24, 1);
    if (i) expect(part.x - (parts[i - 1]!.x + parts[i - 1]!.width)).toBeCloseTo(2, 1);
  }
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

test('weekly_use_reset_keeps_the_pattern: after the reset the focus is on the switch, so Space never forgets the pattern, and the state is announced', async ({ app, core }) => {
  const forgot: unknown[] = [];
  app.on('websocket', (ws) => ws.on('framesent', (f) => void (String(f.payload).includes('forget_pace') && forgot.push(f.payload))));
  await openWindow(app, {}, core);
  const row = (await openRouting(app)).locator('[data-row="weekly-use"]');
  const learn = row.getByRole('switch', { name: 'Learn my weekly use' });
  const state = row.getByRole('status');
  await expect(state).toContainText('Baseline pace');
  await learn.click();
  await expect(learn).not.toBeChecked();
  await expect(state).not.toContainText('Baseline pace');
  await row.getByRole('button', { name: 'Reset Learn my weekly use to default' }).press('Enter');
  await expect(learn).toBeChecked();
  await expect(learn).toBeFocused();
  await app.keyboard.press('Space');
  await expect(learn).not.toBeChecked();
  expect(forgot).toEqual([]);
});
