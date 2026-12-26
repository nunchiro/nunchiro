// Settings > Extensions > Skills > Roles: the user chooses the skills of each role. The core is real, and the skills are
// folders in the test's own home; only the loading and the failed read are answered here.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { makeT, mergeAreas } from '../src/i18n';
import * as area from '../src/i18n/areas/role-skills';
import { expect, openWindow, test, type Core } from './fixtures';
import { openSettings } from './settings-modal';
import { extTab, goPage } from './settings-nav';

type Pin = { name: string; sha256: string };
type Sent = { operation: string; role: string; skills: Record<string, Pin[]>; seen: Record<string, Pin[]> };
const HASH = /^[0-9a-f]{64}$/;
const folder = (core: Core, name: string) => path.join(core.home, 'library/skills', name);
/** A skill in the user's own folder of this data folder (a test core reads no `~/.agents`); `kib` is the length of its text. */
function skill(core: Core, name: string, line = `About ${name}`, kib = 1) {
  fs.mkdirSync(folder(core, name), { recursive: true });
  fs.writeFileSync(path.join(folder(core, name), 'SKILL.md'), `---\nname: ${name}\ndescription: ${line}\n---\n${'word '.repeat(kib * 204)}\n`);
}
/** Another window gives Builder these skills; the pins that the core keeps. */
function give(core: Core, always: string[], needed: string[], seen: object = {}) {
  const pick = (names: string[]) => names.map((name) => ({ name }));
  const reply = core.windowAsk({ op: 'role_skills', operation: 'set', role: 'Builder', skills: { skills_always: pick(always), skills_when_needed: pick(needed) }, seen });
  expect(reply.Ok, JSON.stringify(reply)).toBeTruthy();
  return Object.fromEntries((reply.Ok.skills as Pin[]).map(({ name, sha256 }) => [name, { name, sha256 }]));
}
/** The visible way to the view; the list gets each `role_skills` request that saves. */
async function openRoles(app: Page, open = true) {
  const saves: Sent[] = [];
  app.on('websocket', (ws) =>
    ws.on('framesent', ({ payload }) => {
      const request = String(payload).includes('"role_skills"') && JSON.parse(String(payload)).request;
      if (request?.operation === 'set') saves.push(request);
    }),
  );
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'extensions');
  await app.getByRole('group', { name: 'View' }).getByRole('button', { name: 'Roles' }).click();
  if (open) await role(app).click();
  return saves;
}
/** Stands between the window and the core: the test sends each request on, holds it or refuses it. */
const between = (app: Page, on: (request: { op: string; operation?: string }, send: () => void, fail: () => void) => void) =>
  app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      const send = () => server.send(m);
      if (msg?.request) on(msg.request, send, () => ws.send(JSON.stringify({ id: msg.id, response: { Err: 'roles.json cannot be read' } })));
      else send();
    });
  });
const role = (app: Page, name = 'Builder') => app.locator(`.rs button[data-role="${name}"]`);
const row = (app: Page, name: string) => app.locator(`.rs [data-skill="${name}"]`);
const how = (app: Page, name: string) => row(app, name).locator('.rs-how');
/** The space between the top of the note and the box around it: a margin that falls out of the box leaves 0. */
const space = (app: Page, box: string) => app.locator(`${box} > .rs-note`).evaluate((e) => Math.round(e.getBoundingClientRect().top - e.parentElement!.getBoundingClientRect().top));
const pick = async (app: Page, name: string, item: string | RegExp) => (await how(app, name).click(), app.getByRole('menu').getByRole(item === 'Remove from Builder' ? 'menuitem' : 'menuitemradio', { name: item }).click());

test('role_skills_first_look: three roles without skills, no coordinator, and what they are for', async ({ app }) => {
  await openRoles(app, false);
  await expect(app.locator('.rs button[data-role]')).toHaveText([/^Builder\s*Makes the change\s*No skills$/, /^Reviewer\s*Checks the change\s*No skills$/, /^Scout\s*Reads and reports\s*No skills$/]);
  await expect(app.locator('.rs')).toContainText('A skill never changes what a worker may do. Workers on another Mac do not get them.');
  await role(app, 'Scout').click();
  await expect(role(app, 'Scout')).toHaveAttribute('aria-expanded', 'true');
  await expect(app.locator('.rs')).toContainText('No skills yet. Workers in this role work without one.');
  await expect(app.locator('.rs')).toContainText('At most three skills in total are advised for each role.');
  await expect(app.locator('.rs')).not.toContainText('Text at each start');
});

test('role_skills_menu: each press saves the lists that the screen shows, by keys as well', async ({ app, core }) => {
  for (const name of ['tdd', 'unslop']) skill(core, name);
  const { tdd, unslop } = give(core, ['tdd'], ['unslop']);
  const saves = await openRoles(app);
  await expect(role(app)).toContainText('2 skills');
  await expect(app.locator('.rs')).toContainText(/Text at each start\s*1\.\d KB of 24 KB/);
  await how(app, 'unslop').click();
  const menu = app.getByRole('menu', { name: 'When Builder gets unslop' });
  await expect(menu.getByRole('menuitemradio', { name: 'When needed' })).toBeFocused();
  await app.keyboard.press('Escape');
  await expect(menu).toBeHidden();
  await expect(how(app, 'unslop')).toBeFocused();
  await app.keyboard.press('Enter');
  await app.keyboard.press('ArrowUp');
  await expect(menu.getByRole('menuitemradio', { name: 'Always' })).toBeFocused();
  await app.keyboard.press('Enter');
  await expect(how(app, 'unslop')).toHaveAccessibleName('When Builder gets unslop: Always');
  await expect(how(app, 'unslop')).toBeFocused();
  expect(saves.at(-1)).toMatchObject({ role: 'Builder', skills: { skills_always: [tdd, unslop], skills_when_needed: [] }, seen: { skills_always: [tdd], skills_when_needed: [unslop] } });
  await pick(app, 'tdd', 'Remove from Builder');
  await expect(row(app, 'tdd')).toHaveCount(0);
  await expect(app.getByRole('button', { name: 'Add a skill' })).toBeFocused();
  expect(saves.map((s) => s.skills.skills_always)).toEqual([[tdd, unslop], [unslop]]);
});

test('role_skills_full: a full list is no choice, and the menu says why', async ({ app, core }) => {
  for (const name of ['a1', 'a2', 'a3', 'b1']) skill(core, name);
  give(core, ['a1', 'a2', 'a3'], ['b1']);
  await openRoles(app);
  await how(app, 'b1').click();
  const always = app.getByRole('menuitemradio', { name: 'Always is full (3 of 3)' });
  await expect(always).toBeDisabled();
});

test('role_skills_add: a new skill starts as When needed; one that a role cannot take has its reason and no button', async ({ app, core }) => {
  for (const name of ['tdd', 'unslop', 'a-found']) skill(core, name);
  fs.mkdirSync(path.join(core.home, 'library/vault/a-found'), { recursive: true });
  const saves = await openRoles(app);
  await app.getByRole('button', { name: 'Add a skill' }).click();
  const search = app.getByRole('searchbox', { name: 'Search your skills' });
  await expect(search).toBeFocused();
  const rows = app.locator('.rs-pick .rs-row');
  await expect(rows).toHaveText([/^tdd/, /^unslop/, /^a-foundAdded from outside\. A role takes only your own skills\.Not for roles$/]);
  await expect(rows.last().getByRole('button')).toHaveCount(0);
  await app.getByRole('button', { name: 'Add tdd' }).click();
  await expect(how(app, 'tdd')).toHaveText('When needed');
  await expect(rows).toHaveCount(2);
  await expect(search).toBeFocused();
  expect(saves).toHaveLength(1);
  expect(saves[0]).toMatchObject({ skills: { skills_always: [], skills_when_needed: [{ name: 'tdd', sha256: expect.stringMatching(HASH) }] }, seen: { skills_always: [], skills_when_needed: [] } });
  // The text changed after the list was read: the core refuses the old hash, and the new list takes the next press.
  skill(core, 'unslop', 'A new line');
  await app.getByRole('button', { name: 'Add unslop' }).click();
  await expect(app.locator('.rs').getByRole('alert')).toHaveText('Not saved: unslop changed after you opened the list. Choose it again.');
  await expect(rows.first()).toContainText('A new line');
  await app.getByRole('button', { name: 'Add unslop' }).click();
  await expect(how(app, 'unslop')).toBeVisible();
  await search.press('Escape');
  await expect(app.getByRole('button', { name: 'Add a skill' })).toBeFocused();
});

test('role_skills_nothing_found: the search reads names and lines, and says what it did not find', async ({ app, core }) => {
  skill(core, 'tdd', 'Write the failing test first');
  await openRoles(app);
  await app.getByRole('button', { name: 'Add a skill' }).click();
  const search = app.getByRole('searchbox', { name: 'Search your skills' });
  await search.fill(' FAILING ');
  await expect(app.locator('.rs-pick .rs-row')).toHaveCount(1);
  await search.fill('kubernetes');
  await expect(app.locator('.rs-pick').getByRole('status')).toHaveText('No skill found for “kubernetes”. The list shows the skills in your own skill folders.');
});

test('role_skills_changed: the chosen text stays until the user takes the new one', async ({ app, core }) => {
  skill(core, 'tdd');
  const { tdd } = give(core, ['tdd'], []);
  skill(core, 'tdd', 'A new line', 2);
  const saves = await openRoles(app);
  await expect(role(app)).toContainText('1 changed · 1 skill');
  await expect(row(app, 'tdd')).toContainText('The original changed since you chose it. New workers still get the text you chose.');
  skill(core, 'tdd', 'A newer line', 2); // nobody saw this one, and the picker's own reading is not the row's
  skill(core, 'unslop');
  await app.getByRole('button', { name: 'Add a skill' }).click();
  await expect(app.getByRole('button', { name: 'Add unslop' })).toBeVisible();
  await app.getByRole('button', { name: 'Done', exact: true }).click();
  await app.getByRole('button', { name: 'Use the new text' }).click();
  await expect(app.locator('.rs').getByRole('alert')).toHaveText('Not saved: tdd changed after you opened the list. Choose it again.');
  await expect(row(app, 'tdd')).toContainText('About tdd');
  saves.length = 0;
  await app.getByRole('button', { name: 'Use the new text' }).click();
  await expect(row(app, 'tdd')).toContainText('A newer line');
  await expect(row(app, 'tdd')).not.toContainText('The original changed');
  await expect(how(app, 'tdd')).toBeFocused();
  expect(saves.map((s) => [s.skills.skills_always, s.seen.skills_always])).toEqual([[[{ name: 'tdd', sha256: expect.stringMatching(HASH) }], [tdd]]]);
});

test('role_skills_closed_folder: a new text that cannot be read has the reason of the core', async ({ app, core }) => {
  skill(core, 'tdd');
  give(core, ['tdd'], []);
  const own = path.dirname(folder(core, 'tdd'));
  fs.chmodSync(own, 0o000);
  try {
    await openRoles(app);
    await app.getByRole('button', { name: 'Use the new text' }).click();
    await expect(app.locator('.rs').getByRole('alert')).toHaveText('A folder of your own skills cannot be read.');
  } finally {
    fs.chmodSync(own, 0o755);
  }
});

test('role_skills_gone: a skill without its original can move and be removed, and has no other button', async ({ app, core }) => {
  skill(core, 'tdd');
  give(core, ['tdd'], []);
  fs.rmSync(folder(core, 'tdd'), { recursive: true });
  await openRoles(app);
  await expect(role(app)).toContainText('1 without original · 1 skill');
  await expect(row(app, 'tdd')).toContainText('The original is gone. New workers still get the text you chose. You cannot choose it again after you remove it.');
  await expect(row(app, 'tdd').getByRole('button')).toHaveCount(1);
  await pick(app, 'tdd', /^When needed/);
  await expect(how(app, 'tdd')).toHaveText('When needed');
  await pick(app, 'tdd', 'Remove from Builder');
  await expect(role(app)).toContainText('No skills');
});

test('role_skills_broken: a damaged copy is chosen again, or only removed when its original is gone', async ({ app, core }) => {
  for (const name of ['tdd', 'unslop']) skill(core, name);
  const pins = give(core, ['tdd'], ['unslop']);
  for (const { name, sha256 } of Object.values(pins)) fs.writeFileSync(path.join(core.home, 'role-skills', sha256, name, 'SKILL.md'), 'damaged');
  fs.rmSync(folder(core, 'unslop'), { recursive: true });
  await openRoles(app);
  await expect(role(app)).toContainText('2 cannot be read · 2 skills');
  await expect(row(app, 'unslop')).toContainText('The saved copy cannot be read. New workers in this role get no task until you remove it.');
  await expect(row(app, 'unslop').getByRole('button')).toHaveCount(1);
  await expect(row(app, 'tdd')).toContainText('New workers in this role get no task until you choose the skill again or remove it.');
  await expect(row(app, 'tdd')).toContainText('About tdd');
  await expect(row(app, 'tdd')).not.toContainText('KB');
  await app.getByRole('button', { name: 'Choose again' }).click();
  await expect(app.locator('.rs').getByRole('alert')).toHaveText('Not saved: the saved copy of unslop cannot be read. Choose it again or remove it first.');
  await pick(app, 'unslop', 'Remove from Builder');
  await expect(role(app)).toHaveText(/Makes the change\s*1 skill$/); // the refused press had already repaired tdd's copy
  await expect(app.locator('.rs').getByRole('alert')).toHaveCount(0);
  // A damaged copy, and an original that changed after the window read it.
  fs.writeFileSync(path.join(core.home, 'role-skills', pins.tdd.sha256, 'tdd', 'SKILL.md'), 'damaged');
  for (const name of ['All skills', 'Roles']) await app.getByRole('button', { name, exact: true }).click();
  await role(app).click();
  await expect(role(app)).toContainText('1 cannot be read');
  skill(core, 'tdd', 'A newer line');
  await app.getByRole('button', { name: 'Choose again' }).click();
  await expect(app.locator('.rs').getByRole('alert')).toHaveText('Not saved: tdd changed after you opened the list. Choose it again.');
  await app.getByRole('button', { name: 'Choose again' }).click();
  await expect(role(app)).toHaveText(/Makes the change\s*1 skill$/);
  await expect(row(app, 'tdd')).toContainText('A newer line');
});

test('role_skills_too_long: a refused press leaves the lists as they were', async ({ app, core }) => {
  for (const name of ['tdd', 'implement']) skill(core, name, undefined, 14);
  give(core, ['tdd'], ['implement']);
  const saves = await openRoles(app);
  await pick(app, 'implement', /^Always/);
  await expect(app.locator('.rs').getByRole('alert')).toHaveText('Not saved: the text would be too long. The full texts together would pass the limit of 24 KB. implement stays as it was. Use When needed for one of them.');
  expect(await space(app, '.rs-in')).toBeGreaterThanOrEqual(12);
  await expect(how(app, 'implement')).toHaveText('When needed');
  expect(saves).toHaveLength(1);
});

test('role_skills_other_window: the new list shows, and the press is not repeated', async ({ app, core }) => {
  for (const name of ['tdd', 'unslop']) skill(core, name);
  const { tdd } = give(core, ['tdd'], []);
  let blind = false;
  await between(app, (request, send, refuse) => (blind && request.operation === 'preview' ? refuse() : send()));
  const saves = await openRoles(app);
  const { unslop } = give(core, ['tdd'], ['unslop'], { skills_always: [tdd] });
  await pick(app, 'tdd', /^When needed/);
  await expect(app.locator('.rs').getByRole('alert')).toHaveText('Not saved: the skills of this role changed in another window. You see the new list now. Choose again.');
  await expect(how(app, 'unslop')).toBeVisible();
  await expect(how(app, 'tdd')).toHaveText('Always');
  expect(saves).toHaveLength(1);
  // The next conflict comes with a read that fails: no old list, and no word of a new one.
  give(core, ['tdd', 'unslop'], [], { skills_always: [tdd], skills_when_needed: [unslop] });
  blind = true;
  await pick(app, 'tdd', /^When needed/);
  await expect(app.locator('.rs').getByRole('alert')).toHaveText(/^The roles cannot be read\.\s*Try again$/); // the save may have gone in
  await expect(app.locator('.rs button[data-role]')).toHaveCount(0);
  await expect(app.getByRole('button', { name: 'Try again' })).toBeFocused();
  blind = false;
  await app.keyboard.press('Enter');
  await expect(how(app, 'unslop')).toHaveText('Always');
});

test('role_skills_one_save: while a save runs, no other button takes a change', async ({ app, core }) => {
  for (const name of ['tdd', 'unslop', 'ship']) skill(core, name);
  give(core, ['tdd'], []);
  let go = () => {};
  await between(app, (request, send) => (request.operation === 'set' ? (go = send) : send()));
  await openRoles(app);
  await app.getByRole('button', { name: 'Add a skill' }).click();
  await app.getByRole('button', { name: 'Add unslop' }).click();
  const others = [how(app, 'tdd'), app.getByRole('button', { name: 'Add ship' })];
  for (const other of others) await expect(other).toHaveAttribute('aria-disabled', 'true');
  await how(app, 'tdd').click({ force: true });
  await expect(app.getByRole('menu')).toHaveCount(0);
  go();
  await expect(how(app, 'unslop')).toBeVisible();
  for (const other of others) await expect(other).not.toHaveAttribute('aria-disabled');
});

test('role_skills_loading_and_cannot_read: no empty list stands for a read that is open or failed', async ({ app }) => {
  let answer: 'wait' | 'fail' | 'pass' = 'wait';
  let fail = () => {};
  await between(app, (request, send, refuse) => {
    if (answer === 'pass' || request.op !== 'role') return send();
    fail = refuse;
    if (answer === 'fail') fail();
  });
  await openRoles(app, false);
  await expect(app.locator('.rs').getByRole('status')).toHaveText('Reading the roles…');
  answer = 'fail';
  fail();
  await expect(app.locator('.rs').getByRole('alert')).toContainText('The roles cannot be read. Nothing was changed.');
  await expect(app.locator('.rs button[data-role]')).toHaveCount(0);
  expect(await space(app, '.rs .scard')).toBeGreaterThanOrEqual(12);
  answer = 'pass';
  await app.getByRole('button', { name: 'Try again' }).click();
  await expect(role(app)).toBeFocused();
});

test('role_skills_other_mac: its real lists without a button; with no answer the words of Extensions and no role', async ({ app }) => {
  const skill = (name: string, always: boolean, state = 'ok', bytes = 2048) => ({ name, always, state, line: `About ${name}`, bytes });
  const builder = { role: 'Builder', head_bytes: 6144, skills: [skill('tdd', true, 'source_changed'), skill('ship', true, 'gone'), skill('unslop', false, 'broken', 0)] };
  const real = { Ok: { type: 'role_skills_seen', roles: [builder, { role: 'Reviewer', head_bytes: 0, skills: [] }] } }; // its user removed Scout
  let answer: object = real;
  const sent = new Set<string>();
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const { id, request } = typeof m === 'string' ? JSON.parse(m) : ({} as never);
      const reply = (response: object) => ws.send(JSON.stringify({ id, response }));
      if (request?.op === 'role_skills' || request?.inner?.op.startsWith('role')) sent.add(`${request.machine} ${(request.inner ?? request).op}`);
      if (request?.op === 'machine_details') return reply({ Ok: { type: 'machine_details', local: { label: 'This Mac', max_workers: 2, active_workers: 0 }, machines: [{ machine: 'macbook', host: 'macbook.local', user: 'me', port: 22, keys: [], fingerprint: null, max_workers: 4, active_workers: 0, channel: { state: 'up' } }] } });
      if (request?.op !== 'machine_settings') return server.send(m);
      if (request.inner.op === 'role_skills_seen') return reply(answer);
      server.send(JSON.stringify({ id, request: request.inner })); // this core plays the other Mac for the rest of the page
    });
  });
  const mac = async (name: RegExp) => (await app.locator('.settings [data-machine-trigger]').click(), app.getByRole('listbox', { name: 'Machine' }).getByRole('option', { name }).click());
  const view = app.locator('.rs');
  const rolesView = () => app.getByRole('group', { name: 'View' }).getByRole('button', { name: 'Roles' }).click();
  await openRoles(app);
  sent.clear();
  await mac(/^macbook/);
  await rolesView(); // Settings draws a page anew for each Mac
  await expect(view.getByRole('status').first()).toHaveText('Read only. You can change the skills of a role only on the Mac itself. Open Nunchiro on macbook to change them.');
  await expect(view.locator('button[data-role]')).toHaveText([/1 changed · 1 without original · 1 cannot be read · 3 skills$/, /No skills$/]);
  await role(app).click();
  await expect(row(app, 'tdd')).toContainText(/About tdd\s*2\.0 KB\s*Always\s*The original changed since you chose it\./);
  await expect(row(app, 'unslop')).toContainText(/About unslop\s*When needed\s*The saved copy cannot be read\./);
  await expect(view).toContainText(/Text at each start\s*6\.0 KB of 24 KB/);
  await expect(view.locator('.rs-in button')).toHaveCount(0);
  expect([...sent]).toEqual(['macbook role_skills_seen']);
  for (const [bad, words] of [
    [{ Err: 'offline: remote macbook unreachable' }, /remote macbook unreachable/],
    [{ Err: 'unsupported_version: macbook runs an older Nunchiro that does not support remote settings. Update Nunchiro there.' }, /^macbook runs an older Nunchiro that does not support remote settings\. Update Nunchiro there\./],
    [{ Err: 'the answer of macbook cannot be read' }, /^The roles cannot be read\./],
    [{ Ok: { type: 'role_skills_seen', roles: [] } }, /^The roles cannot be read\. Nothing was changed\./],
  ] as const) {
    answer = bad;
    for (const name of ['All skills', 'Roles']) await app.getByRole('group', { name: 'View' }).getByRole('button', { name }).click();
    await expect(view.getByRole('alert')).toContainText(words);
    await expect(app.locator('[data-scope-pill="offline"]')).toBeVisible(); // it stays until the user reads again
    await expect(view.locator('.scard'), 'no role and no empty list').toHaveCount(0);
  }
  answer = real;
  await view.getByRole('alert').getByRole('button', { name: 'Try again' }).click();
  await expect(role(app)).toBeFocused();
  await mac(/^This Mac/);
  await rolesView();
  await role(app).click();
  await expect(app.getByRole('button', { name: 'Add a skill' })).toBeVisible();
});

test('role_skills_all_skills: the page of today is one press away, and the other tabs have no switch', async ({ app }) => {
  await openRoles(app, false);
  const today = [app.locator('.ext-legend'), app.getByRole('region', { name: 'Nunchiro defaults' }), app.locator('.skill-lib')];
  for (const part of today) await expect(part).toBeHidden();
  await app.getByRole('button', { name: 'All skills' }).click();
  for (const part of today) await expect(part).toBeVisible();
  await expect(app.locator('.rs')).toHaveCount(0);
  await extTab(app, 'Hooks');
  await expect(app.getByRole('group', { name: 'View' })).toHaveCount(0);
});

test('role_skills_reasons: each reason of the core has its line, a project by its name only', async () => {
  const { explainError } = await import('../src/errors');
  const t = makeT<string>('en', 'en', mergeAreas({ en: {}, ko: {}, ja: {}, 'zh-Hans': {}, 'zh-Hant': {}, es: {}, fr: {}, pt: {} }, { area }) as never);
  const said = (reason: string) => (({ what, todo }) => `${what} ${todo}`)(explainError(t as never, `skill "x" ${reason}`));
  expect(said('lies inside the project /work/some dir/atlas; a role takes only your own skills')).toBe('Lies inside the project atlas. A role takes only your own skills.');
  expect(said('is too large: a role takes one of at most 64 files and 1024 KiB')).toBe('Too large. A role takes a skill of at most 64 files and 1 MB.');
  expect(said('holds text that looks like a secret').trim()).toBe('Holds text that looks like a secret.');
  expect(said('cannot be read as a skill').trim()).toBe('Cannot be read as a skill.');
});

for (const scheme of ['light', 'dark'] as const)
  test(`role_skills_layout_${scheme}: names, sizes and buttons stand in line, and the menu is whole`, async ({ app, core }) => {
    await app.emulateMedia({ colorScheme: scheme });
    for (const name of ['tdd', 'a-skill-with-a-long-name', 'unslop', 'ship']) skill(core, name, 'A long line about this skill '.repeat(8));
    give(core, ['tdd'], ['a-skill-with-a-long-name', 'unslop']);
    await openRoles(app);
    await app.getByRole('button', { name: 'Add a skill' }).click();
    await expect(app.locator('.rs-pick .rs-row')).toHaveCount(1);
    const edges = (selector: string, side: 'left' | 'right') => app.locator(selector).evaluateAll((els, s) => [...new Set(els.map((e) => Math.round(e.getBoundingClientRect()[s])))], side);
    for (const list of ['.rs-skill .rs-row', '.rs-pick .rs-row']) expect(await edges(`${list} .rs-name`, 'left'), list).toHaveLength(1);
    expect(await edges('.rs-skill .rs-how', 'right')).toHaveLength(1);
    expect(await edges('.rs-skill .rs-how, .rs-meter', 'right'), 'the size bar ends where the buttons end').toHaveLength(1);
    expect(await app.locator('.rs').evaluate((e) => e.scrollWidth <= e.clientWidth)).toBe(true);
    await how(app, 'unslop').click();
    const menu = app.getByRole('menu');
    await expect(menu.getByRole('menuitem')).toBeInViewport({ ratio: 1 });
    expect(await menu.evaluate((e) => { const b = e.getBoundingClientRect(); return e.contains(document.elementFromPoint(b.left + b.width / 2, b.bottom - 12)); })).toBe(true);
  });
