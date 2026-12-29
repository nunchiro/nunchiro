// Settings > Projects > a project: its settings stand on tabs. A search result opens the tab that holds the setting, and
// a search shows the matches of every tab.
import { execFileSync } from 'node:child_process';
import { expect, openWindow, test, type Core } from './fixtures';
import type { Page } from '@playwright/test';
import { mates, owner } from './leader-990';
import { localProject, mockMachines, row as machine } from './machines-mock';
import { TABLES } from './i18n-tables';
import { goPage, projectTab } from './settings-nav';
import { openSettings } from './settings-modal';
import { harness } from './tree-harness';
import { seed } from './tree-seed';

const one = (app: Page) => app.locator('.settings .pj-one');
const tab = (app: Page, name: string) => one(app).getByRole('tab', { name, exact: true });
const titles = (app: Page) => one(app).locator('section h2:visible');

async function openProject(app: Page, core: Core) {
  const dir = core.project('alpha');
  core.shell(dir, 'a');
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'projects');
  await app.locator(`.pj-row[data-project="${dir}"] .pj-open`).click();
  await expect(one(app)).toBeVisible();
  return dir;
}

test('project_tabs_split_the_page: General opens first, each tab shows its own cards, and the arrow keys move between tabs', async ({ app, core }) => {
  await openProject(app, core);
  await expect(tab(app, 'General')).toHaveAttribute('aria-selected', 'true');
  await expect(titles(app)).toHaveText(['Project', 'Sessions you start', 'Remove']);
  // The tabs stand on a line of their own under the project's name, at the left edge of the page.
  const [name, tabs, page] = await Promise.all([one(app).locator('.pj-head h2'), one(app).getByRole('tablist'), one(app)].map(async (l) => (await l.boundingBox())!));
  expect(tabs.y).toBeGreaterThanOrEqual(name.y + name.height);
  expect(Math.abs(tabs.x - page.x)).toBeLessThanOrEqual(1);
  expect(Math.min(...(await one(app).getByRole('tab').evaluateAll((l) => l.map((b) => b.getBoundingClientRect().width))))).toBeGreaterThanOrEqual(68);
  expect(await one(app).locator('.pj-head h2').evaluate((e) => [getComputedStyle(e).fontSize, getComputedStyle(e).fontWeight])).toEqual(['22px', '600']);
  await tab(app, 'General').focus();
  await app.keyboard.press('ArrowRight');
  await expect(tab(app, 'Worktrees')).toBeFocused();
  await expect(tab(app, 'Worktrees')).toHaveAttribute('aria-selected', 'true');
  await expect(titles(app)).toHaveText(['Branch and merging', 'Setup', 'Files']);
  await app.keyboard.press('End');
  await expect(tab(app, 'Lead and rules')).toBeFocused();
  await expect(titles(app)).toHaveText(['Lead', 'Checks', 'While it works']);
  // The page list did not move with the arrow key.
  await expect(app.locator('.settings > nav button[data-page="projects"]')).toHaveAttribute('aria-current', 'page');
  await app.keyboard.press('Home');
  await expect(tab(app, 'General')).toBeFocused();
  await expect(titles(app)).toHaveText(['Project', 'Sessions you start', 'Remove']);
});

test('project_cards_look_alike: the Remove card has the colour of the other cards and Copy path the look of the other buttons', async ({ app, core }) => {
  await openProject(app, core);
  const look = (el: Element) => [getComputedStyle(el).backgroundColor, getComputedStyle(el).color];
  const card = (name: string) => one(app).getByRole('region', { name, exact: true }).locator('.scard');
  expect(await card('Remove').evaluate(look)).toEqual(await card('Project').evaluate(look));
  const button = (name: string) => card('Project').getByRole('button', { name, exact: true });
  expect(await button('Copy path').evaluate(look)).toEqual(await button('Choose image…').evaluate(look));
});

test('project_remove_reason_is_a_sentence: the reason why Remove is off ends with a full stop, on the page and in its dialog', async ({ app, core }) => {
  const set = await harness(app);
  const dir = await openProject(app, core);
  const row = one(app).locator('[data-row="projects.remove"]');
  await row.locator('.pj-x').click();
  const dialog = app.getByRole('alertdialog');
  await expect(dialog).toBeVisible();
  // The project gets a session of another Mac while the dialog is open.
  set({ far: { st: 'idle', machine: 'macbook' } });
  core.shell(dir, 'far');
  await expect(dialog.getByText('It has sessions on another machine.', { exact: true })).toBeVisible();
  await dialog.getByRole('button', { name: 'Close', exact: true }).click();
  await expect(row.locator('.sds')).toHaveText('It has sessions on another machine.');
  await expect(row.locator('.pj-x')).toBeDisabled();
  for (const [language, words] of Object.entries(TABLES)) expect((words as Record<string, string>)['projectsPage.removeFar'], language).toMatch(/[.。]$/);
});

test('project_long_name_stays_on_the_page: a long name without a space breaks beside its icon', async ({ app, core }) => {
  await app.setViewportSize({ width: 760, height: 700 });
  const dir = await openProject(app, core);
  seed(core, { op: 'project_name', project: dir, name: 'W'.repeat(64) });
  await app.evaluate(() => window.dispatchEvent(new Event('focus')));
  const title = one(app).locator('.pj-head h2');
  await expect(title).toHaveText('W'.repeat(64));
  const [name, icon, page] = await Promise.all([title, one(app).locator('.pj-head .pj-mark'), one(app)].map(async (l) => (await l.boundingBox())!));
  expect(await title.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(0);
  expect(name.x + name.width).toBeLessThanOrEqual(page.x + page.width + 1);
  expect(name.x).toBeGreaterThanOrEqual(icon.x + icon.width);
});

test('project_tabs_follow_a_search_result: the tab of the setting opens and the setting takes the focus', async ({ app, core }) => {
  await openProject(app, core);
  await expect(tab(app, 'General')).toHaveAttribute('aria-selected', 'true');
  const search = app.getByRole('searchbox', { name: 'Search settings' });
  await search.fill('cleanup script');
  // While the search stands, its match shows although General is the open tab.
  await expect(one(app).getByLabel('Cleanup script', { exact: true })).toBeVisible();
  // Settings keeps the whole card of a match, and no other card of any tab.
  await expect(titles(app)).toHaveText(['Setup']);
  await app.getByRole('list', { name: 'Matching settings' }).getByRole('button', { name: /Cleanup script/ }).click();
  await expect(tab(app, 'Worktrees')).toHaveAttribute('aria-selected', 'true');
  await expect(one(app).getByLabel('Cleanup script', { exact: true })).toBeFocused();
  // Another project opens at General again.
  await one(app).locator('.pj-crumb').click();
  await app.locator('.pj-row .pj-open').first().click();
  await expect(tab(app, 'General')).toHaveAttribute('aria-selected', 'true');
});

test('project_rules_are_found_by_their_own_row: each word of a rule lists the row it names, shows it, and the result opens it', async ({ app, core }) => {
  await openProject(app, core);
  const search = app.getByRole('searchbox', { name: 'Search settings' });
  const cases = [
    ['strict', 'Reviews'],
    ['way of working', 'Reviews'],
    ['judge', 'Test command'],
    ['test command', 'Test command'],
    ['seats', 'What workers may do'],
    ['what workers may do', 'What workers may do'],
    ['unattended', 'Before an unattended run'],
    ['small fixes', 'Small fixes by the Lead'],
    ['auto-advance', 'Auto-advance'],
    ['one writer per task', 'Writers'],
  ];
  for (const [words, name] of cases) {
    await tab(app, 'General').click();
    await search.fill(words);
    const row = one(app).locator('.srow').filter({ has: app.getByText(name, { exact: true }) });
    await expect(row, words).toBeVisible();
    await app.getByRole('list', { name: 'Matching settings' }).getByRole('button', { name: `${name} · Projects`, exact: true }).click();
    await expect(tab(app, 'Lead and rules'), words).toHaveAttribute('aria-selected', 'true');
    await expect.poll(() => row.evaluate((r) => r.contains(document.activeElement)), words).toBe(true);
    await expect(row, words).toHaveAttribute('data-found', '');
  }
  // The word of a limit that is gone finds nothing.
  await search.fill('safety limit');
  await expect(app.getByRole('list', { name: 'Matching settings' })).toHaveCount(0);
});

test('project_tabs_fit_a_narrow_window: the tab row stays inside the page', async ({ app, core }) => {
  await app.setViewportSize({ width: 760, height: 700 });
  await openProject(app, core);
  await projectTab(app, 'Worktrees');
  const over = await one(app).evaluate((el) => {
    const page = el.getBoundingClientRect();
    return [...el.querySelectorAll('[role="tab"]')].filter((b) => b.getBoundingClientRect().right > page.right + 1 || b.getBoundingClientRect().height < 24).length;
  });
  expect(over).toBe(0);
});

test('project_tabs_old_rules_link: a link to the rules at their old page opens the rules of the chosen project', async ({ app, core }) => {
  await openProject(app, core);
  await expect(tab(app, 'General')).toHaveAttribute('aria-selected', 'true');
  await app.evaluate(() => window.dispatchEvent(new CustomEvent('nunchiro:settings.field', { detail: { page: 'team', key: 'place' } })));
  await expect(app.locator('.settings .phd h1')).toHaveText('Projects');
  await expect(tab(app, 'Lead and rules')).toHaveAttribute('aria-selected', 'true');
  await expect(one(app).getByRole('radiogroup', { name: 'Reviews' }).getByRole('radio', { name: 'Auto', exact: true })).toBeFocused();
});

test('project_lead_card_opens_bots: the Lead card names no Lead yet and its button opens the Bots view', async ({ app, core }) => {
  await openProject(app, core);
  const lead = (await projectTab(app, 'Lead and rules')).getByRole('region', { name: 'Lead', exact: true });
  await expect(lead).toContainText('No Lead yet');
  await lead.getByRole('button').click();
  await expect(app.locator('.botsv')).toBeVisible();
});

test('project_lead_card_names_the_lead: the face, the project, the model of its next session and its open tasks', async ({ app, core }) => {
  const dir = core.project('alpha');
  mates(core, [{ id: 'l1', name: 'Ada', project: dir, lead: true, model: 'opus', effort: 'medium' }]);
  await openProject(app, core);
  const lead = (await projectTab(app, 'Lead and rules')).getByRole('region', { name: 'Lead', exact: true });
  await expect(lead.getByRole('img', { name: /Ada/ })).toBeVisible();
  await expect(lead.locator('.snm')).toHaveText('Adaalpha');
  await expect(lead.locator('.sds')).toHaveText(/^Opus.* · medium next · 0 tasks now$/i);
});

test('project_lead_card_counts_only_what_was_read: with a refused list of tasks the card shows no number, and the number comes with the read', async ({ app, core }) => {
  const dir = core.project('alpha');
  mates(core, [{ id: 'l1', name: 'Ada', project: dir, lead: true, model: 'opus', effort: 'medium' }]);
  let refuse = true;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (refuse && f?.request?.op === 'task' && f.request.operation === 'list') return void ws.send(JSON.stringify({ id: f.id, response: { Err: 'too many requests in flight; try again' } }));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await openProject(app, core);
  const lead = (await projectTab(app, 'Lead and rules')).getByRole('region', { name: 'Lead', exact: true });
  await expect(lead.locator('.sds')).toHaveText(/^Opus.* · medium next$/i);
  refuse = false;
  await expect(lead.locator('.sds')).toHaveText(/ next · 0 tasks now$/, { timeout: 10_000 });
});

test('project_merge_ask_is_one_control: a choice sets both stored rules, the note follows the branch, and a stored Custom stays until a choice', async ({ app, core }) => {
  const dir = core.project('alpha');
  execFileSync('git', ['init', '-q', '-b', 'main', dir]);
  execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-q', '--allow-empty', '-m', 'first']);
  const rules = () => {
    const p = owner(core, { op: 'task', operation: 'list', project: dir }).Ok.place;
    return [p.ask_main !== false, p.ask_merge === true];
  };
  owner(core, { op: 'task', operation: 'main-ask', project: dir, text: 'off' });
  owner(core, { op: 'task', operation: 'merge-ask', project: dir, text: 'on' });
  await openProject(app, core);
  const wt = await projectTab(app, 'Worktrees');
  const row = wt.locator('[data-row="projects.mergeAsk"]');
  await expect(row.getByRole('radio', { name: 'Custom' })).toBeChecked();
  expect(rules()).toEqual([false, true]);
  await row.getByRole('radio', { name: 'Default branch' }).click();
  await expect.poll(rules).toEqual([true, false]);
  await expect(row.getByRole('radio', { name: 'Custom' })).toHaveCount(0);
  await expect(row).toContainText('With an automatic branch, every merge asks you.');
  await wt.getByRole('combobox', { name: 'Default branch', exact: true }).selectOption('main');
  await expect(row).toContainText('Reviewed task work joins the branch of the Lead without a card.', { timeout: 5_000 });
  await row.getByRole('radio', { name: 'Every merge' }).click();
  await expect.poll(rules).toEqual([true, true]);
  await row.getByRole('button', { name: /Reset/ }).click();
  await expect.poll(rules).toEqual([true, false]);
});

/** A project whose stored choice is "Every merge", open at Worktrees. `hold` gets each change of the merge rules, as
 *  "operation text", and its way to the core. */
async function everyMerge(app: Page, core: Core, hold: (change: string, send: () => void, refuse: () => void) => void) {
  const dir = core.project('alpha');
  owner(core, { op: 'task', operation: 'merge-ask', project: dir, text: 'on' });
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (['merge-rule', 'main-ask', 'merge-ask'].includes(f?.request?.operation)) hold(`${f.request.operation} ${f.request.text}`, () => server.send(m), () => ws.send(JSON.stringify({ id: f.id, response: { Err: 'refused' } })));
      else server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await openProject(app, core);
  await projectTab(app, 'Worktrees');
  await expect(mergeRow(app).getByRole('radio', { name: 'Every merge' })).toBeChecked();
  const rules = () => {
    const p = owner(core, { op: 'task', operation: 'list', project: dir }).Ok.place;
    return [p.ask_main !== false, p.ask_merge === true];
  };
  return { dir, rules };
}
const mergeRow = (app: Page) => one(app).locator('[data-row="projects.mergeAsk"]');

test('project_merge_ask_is_one_request: a choice sends exactly one request, and a refused one says that it did not change', async ({ app, core }) => {
  const sent: string[] = [];
  const { rules } = await everyMerge(app, core, (change, send, refuse) => (sent.push(change), change.endsWith('never') ? refuse() : send()));
  await mergeRow(app).getByRole('radio', { name: 'Default branch' }).click();
  await expect.poll(rules).toEqual([true, false]);
  await expect(mergeRow(app).getByRole('radio', { name: 'Default branch' })).toBeChecked();
  await mergeRow(app).getByRole('radio', { name: 'Never' }).click();
  await expect(mergeRow(app).getByRole('status')).toHaveText('That did not change. Try again.');
  await expect(mergeRow(app).getByRole('radio', { name: 'Default branch' })).toBeChecked();
  expect(rules()).toEqual([true, false]);
  expect(sent).toEqual(['merge-rule default', 'merge-rule never']);
});

test('project_merge_ask_two_windows: choices of two windows at the same moment leave one whole choice', async ({ app, core }) => {
  let held: (() => void) | null = null;
  const { dir, rules } = await everyMerge(app, core, (change, send) => (/^(merge-rule|main-ask)/.test(change) ? (held = send) : send()));
  owner(core, { op: 'task', operation: 'merge-ask', project: dir, text: 'off' });
  const other = await app.context().newPage();
  await other.addInitScript((boot) => (window.__NUNCHIRO__ = boot), core.boot());
  await openWindow(other, {}, core);
  await openSettings(other);
  await goPage(other, 'projects'); // it opens at the project that the first window chose
  await projectTab(other, 'Worktrees');
  // A window reads a change of another one when it gets the focus.
  const bothShow = async (name: string) => {
    for (const page of [app, other]) {
      await page.evaluate(() => window.dispatchEvent(new Event('focus')));
      await expect(mergeRow(page).getByRole('radio', { name })).toBeChecked();
    }
  };
  await bothShow('Default branch');
  // This window's last write is on its way while the other window makes its whole choice.
  await mergeRow(app).getByRole('radio', { name: 'Never' }).click();
  await expect.poll(() => !!held).toBe(true);
  await mergeRow(other).getByRole('radio', { name: 'Every merge' }).click();
  await expect.poll(rules).toEqual([true, true]);
  held!();
  await expect.poll(rules).toEqual([false, false]);
  await bothShow('Never');
});

for (const answer of ['taken', 'refused'])
  test(`project_merge_ask_newest_choice_wins: an older write that is ${answer} late does not end the choice made after the page was opened again`, async ({ app, core }) => {
    core.shell(core.project('beta'), 'b');
    let held: (() => void) | null = null;
    let holds = true;
    const { dir, rules } = await everyMerge(app, core, (_, send, refuse) => (holds ? ((holds = false), (held = answer === 'taken' ? send : refuse)) : send()));
    await mergeRow(app).getByRole('radio', { name: 'Never' }).click();
    await expect.poll(() => !!held).toBe(true);
    // The rule changes outside this window, so that the page that opens again shows another choice.
    owner(core, { op: 'task', operation: 'merge-ask', project: dir, text: 'off' });
    await one(app).locator('.pj-crumb').click();
    await app.locator('.pj-row').filter({ hasText: 'beta' }).locator('.pj-open').click();
    await expect(one(app).getByRole('heading', { level: 2, name: 'beta' })).toBeVisible();
    await one(app).locator('.pj-crumb').click();
    await app.locator(`.pj-row[data-project="${dir}"] .pj-open`).click();
    await projectTab(app, 'Worktrees');
    await expect(mergeRow(app).getByRole('radio', { name: 'Default branch' })).toBeChecked();
    await mergeRow(app).getByRole('radio', { name: 'Every merge' }).click();
    held!();
    await expect.poll(rules).toEqual([true, true]);
    await expect(mergeRow(app).getByRole('radio', { name: 'Every merge' })).toBeChecked();
    await app.waitForTimeout(500); // the older save would write on now
    expect(rules()).toEqual([true, true]);
    await expect(mergeRow(app).locator('.place-err')).toHaveCount(0);
  });

test('project_merge_ask_outlives_settings: closing Settings while a save runs loses no newer choice', async ({ app, core }) => {
  let held: (() => void) | null = null;
  const { rules } = await everyMerge(app, core, (_, send) => (held ? send() : (held = send)));
  await mergeRow(app).getByRole('radio', { name: 'Never' }).click();
  await expect.poll(() => !!held).toBe(true);
  await mergeRow(app).getByRole('radio', { name: 'Default branch' }).click();
  await app.getByRole('button', { name: 'Close Settings' }).click();
  await expect(one(app)).toHaveCount(0);
  held!();
  await expect.poll(rules).toEqual([true, false]);
});

test('project_page_reads_again_when_the_core_is_busy: a refused read of the default branch, the branches or the Lead does not leave a wrong value', async ({ app, core }) => {
  const dir = core.project('alpha');
  execFileSync('git', ['init', '-q', '-b', 'main', dir]);
  execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', 'commit', '-q', '--allow-empty', '-m', 'first']);
  owner(core, { op: 'task', operation: 'default-branch', project: dir, text: 'main' });
  // Each of these reads in the half second after the page opens is refused, as the core refuses one past its limit.
  let open = 0;
  const refused = new Set<string>();
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      const read = [f?.request?.op, f?.request?.operation].filter(Boolean).join(' ');
      if (open && Date.now() < open + 500 && ['task list', 'worktree branches', 'team_list'].includes(read)) return void (refused.add(read), ws.send(JSON.stringify({ id: f.id, response: { Err: 'too many requests in flight; try again' } })));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  core.shell(dir, 'a');
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'projects');
  await expect(app.locator('.pj-row')).toHaveCount(1);
  open = Date.now();
  await app.locator('.pj-row .pj-open').click();
  const branch = (await projectTab(app, 'Worktrees')).getByRole('combobox', { name: 'Default branch', exact: true });
  await expect(branch).toHaveValue('main', { timeout: 4_000 });
  await expect(branch.locator('option')).toHaveCount(2);
  expect([...refused].sort()).toEqual(['task list', 'team_list', 'worktree branches']);
});

test('project_test_command_says_what_runs: not read yet, none found, a stored None, and the old word in the search', async ({ app, core }) => {
  const dir = core.project('alpha');
  let hold = true;
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (hold && f?.request?.op === 'task' && f.request.operation === 'list') return void ws.send(JSON.stringify({ id: f.id, response: { Err: 'too many requests in flight; try again' } }));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await openProject(app, core);
  const rules = await projectTab(app, 'Lead and rules');
  const command = rules.getByRole('combobox', { name: 'Test command' });
  const shown = () => command.evaluate((el: HTMLSelectElement) => el.selectedOptions[0].text);
  await expect(command).toBeDisabled();
  expect(await shown()).toBe('Loading…');
  hold = false;
  await expect(command).toBeEnabled({ timeout: 10_000 });
  await expect.poll(shown).toBe('Automatic (no command found)');
  await expect(rules).toContainText('Nunchiro runs this before it merges without asking you, and when a goal run ends.');
  // None stays the shown value also when there is no command to turn off.
  await command.selectOption('none');
  await expect.poll(() => owner(core, { op: 'task', operation: 'list', project: dir }).Ok.place.judge).toBe('');
  await expect.poll(shown).toBe('None');
  await tab(app, 'General').click();
  await app.getByRole('searchbox', { name: 'Search settings' }).fill('judge');
  await expect(command).toBeVisible();
});

const cutOff = (app: Page) =>
  one(app).evaluate((el) => {
    const out: string[] = [];
    for (const card of el.querySelectorAll<HTMLElement>('.scard')) {
      const c = card.getBoundingClientRect();
      if (!c.width) continue;
      for (const part of card.querySelectorAll<HTMLElement>('.snm, .sds, button, select, input:not([hidden]), textarea')) {
        const text = document.createRange(); // a long word may run out of its own box
        text.selectNodeContents(part);
        const [box, words] = [part.getBoundingClientRect(), text.getBoundingClientRect()];
        const r = part.matches('.snm, .sds') ? words : box;
        if (r.width && (r.left < c.left - 1 || r.right > c.right + 1)) out.push(part.getAttribute('aria-label') ?? part.textContent ?? '');
      }
      // A row's name and its control never share a place.
      for (const row of card.querySelectorAll<HTMLElement>('.srow')) {
        const name = document.createRange();
        name.selectNodeContents(row.querySelector('.snm > span')!);
        const [a, b] = [name.getBoundingClientRect(), row.querySelector(':scope > .sctl')?.getBoundingClientRect()];
        const parts = b ? [...row.querySelectorAll<HTMLElement>(':scope > .sctl *')].map((x) => x.getBoundingClientRect()).filter((r) => r.width && r.height) : [];
        if (parts.some((r) => r.left < a.right && r.right > a.left && r.top < a.bottom && r.bottom > a.top)) out.push(`over ${row.dataset.row}`);
      }
    }
    return out;
  });

for (const width of [1440, 700])
  test(`project_page_cuts_nothing_off at ${width}: with a linked machine the folder of this Mac is in the Machines card, its rows start where the other rows start, and every control stays in its card`, async ({ app, core }) => {
    await app.setViewportSize({ width, height: 900 });
    const dir = localProject(core);
    await mockMachines(app, [machine('macbook', 'up', { projects: { [dir]: '/srv/a-long-folder-name/for-the-projects/of-this-machine/demo' } }), machine('studio')]);
    await openWindow(app);
    await openSettings(app);
    await goPage(app, 'projects');
    await app.locator('.pj-open').first().click();
    const card = one(app).getByRole('region', { name: 'Machines', exact: true });
    await expect(card.locator('[data-row="projects.folder.home"]').getByRole('button', { name: 'Copy path' })).toBeVisible();
    await expect(one(app).locator('[data-row="projects.folder"]')).toHaveCount(0);
    await expect(card.getByRole('button', { name: 'Choose… studio' })).toBeVisible();
    await card.getByRole('button', { name: 'Edit Needs' }).click();
    await expect(card.locator('.mach-labels input')).toBeVisible();
    const starts = await card.evaluate((el) => [...el.querySelectorAll('.srow .snm, .srow .sds, .mach-labels')].map((x) => Math.round(x.getBoundingClientRect().left)));
    expect(new Set(starts).size, starts.join()).toBe(1);
    await sessionsRow(app).getByRole('button').click();
    for (const name of ['General', 'Worktrees', 'Lead and rules'] as const) {
      await projectTab(app, name);
      expect(await cutOff(app), name).toEqual([]);
    }
  });

/** What the window stored before it opened; `raw` is the text of the whole store. */
const seedStore = (app: Page, raw: string) => app.addInitScript((v) => sessionStorage.getItem('seeded') || (localStorage.setItem('nunchiro.settings.v1', v), sessionStorage.setItem('seeded', '1')), raw);
const sessionsCard = (app: Page) => one(app).getByRole('region', { name: 'Sessions you start', exact: true });
const sessionsRow = (app: Page) => sessionsCard(app).locator('[data-row="projects.sessions"]');

test('project_sessions_are_one_row: the closed row says what is in force, and its button opens and closes the rows with the keyboard', async ({ app, core }) => {
  await openProject(app, core);
  const card = sessionsCard(app);
  const button = card.getByRole('button', { name: 'Change Sessions you start' });
  const model = card.getByRole('combobox', { name: 'Default model and effort · Claude' });
  await expect(card.locator('.srow:visible')).toHaveCount(1);
  await expect(sessionsRow(app).locator('.snm')).toHaveText('Same as all projects');
  await expect(button).toHaveText('Change');
  await expect(button).toHaveAttribute('aria-expanded', 'false');
  await button.focus();
  await app.keyboard.press('Enter');
  await expect(button).toHaveAttribute('aria-expanded', 'true');
  await expect(button).toBeFocused();
  await expect(card.locator('.srow:visible .snm')).toHaveText(['Same as all projects', 'Claude', 'Codex']);
  await model.selectOption('opus');
  await expect(sessionsRow(app).locator('.snm')).toHaveText('Claude: Opus');
  await button.focus();
  await app.keyboard.press('Space');
  await expect(button).toHaveAttribute('aria-expanded', 'false');
  await expect(button).toBeFocused();
  await expect(model).toBeHidden();
  await expect(sessionsRow(app).locator('.snm')).toHaveText('Claude: Opus');
});

test('project_sessions_name_an_agent_that_is_off: its stored model has no open row and still shows', async ({ app, core }) => {
  const dir = core.project('alpha');
  await seedStore(app, JSON.stringify({ features: { 'agents.off': ['codex'], 'agents.new_session_defaults': { all: {}, projects: { [dir]: { codex: { model: 'gpt-gone', effort: 'low' } } } } } }));
  await openProject(app, core);
  await expect(sessionsRow(app).locator('.snm')).toHaveText('Codex (off): gpt-gone · low');
});

for (const [what, raw] of [['the whole store', '{broken'], ['the map of values', '{"features":["x"]}'], ['this value', '{"features":{"agents.new_session_defaults":"x"}}']])
  test(`project_sessions_say_that_the_read_failed: ${what} cannot be read`, async ({ app, core }) => {
    await seedStore(app, raw);
    await openProject(app, core);
    await expect(sessionsRow(app).locator('.snm')).toHaveText('Saved values could not be read');
  });

test('project_script_boxes_have_no_scroll_bars_when_empty', async ({ app, core }) => {
  await openProject(app, core);
  const wt = await projectTab(app, 'Worktrees');
  for (const name of ['Setup script', 'Cleanup script']) {
    const box = wt.getByLabel(name, { exact: true });
    await expect(box).toHaveValue('');
    await expect(box).toHaveCSS('overflow', 'hidden');
    expect(await box.evaluate((el) => el.scrollHeight <= el.clientHeight && el.scrollWidth <= el.clientWidth), name).toBe(true);
  }
});
