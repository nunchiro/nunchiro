// A card shows all of what its yes applies. Reviews found, one card at a time, a card that showed less than what was
// stored or applied: hidden tag characters and a cut task on a trigger card, lines missing from a send card, a cut rule
// list on a yes. This spec holds the rule for every kind of owner card: ROWS has one row per kind of the API schema's
// OwnerAsk, so a new kind fails until someone decides its row. A real core, real lead seats and the real command line;
// only the last test answers a card (a schedule, which sends nothing). The rows are in card-fidelity-rows.ts; card-kinds.spec.ts
// checks them against the schema without a core.
import { openSettings } from './settings-modal';
import { addSkill, goPage } from './settings-nav';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, nunchiro, openWindow, stripOnTop, test } from './fixtures';
import { GAPS, INPUTS, INSTALL, numbered, type Raised, ROWS, type Seat, SKILL_DIFF } from './card-fidelity-rows';
import { cardsInThisFile } from './digest-cards';
import { mates, openSeat, owner, repo, roster, tokenClaude, tokenOf } from './leader-990';

cardsInThisFile(test);

// The core's hidden set (crates/nunchiro-core/src/board/rights.rs `hidden`).
const HIDDEN = /[\u{61C}\u{200B}-\u{200F}\u{2028}-\u{202E}\u{2060}-\u{206F}\u{FEFF}\u{E0000}-\u{E007F}]/u;

type Item = { id: string; owner: { type: string } & Record<string, unknown> };
const dig = (v: unknown, keys: string[]) => keys.reduce<unknown>((x, k) => (x as Record<string, unknown> | undefined)?.[k], v);
const strings = (v: unknown): string[] => (typeof v === 'string' ? [v] : v && typeof v === 'object' ? Object.entries(v).flat().flatMap(strings) : []);

/** F2: '' when the card shows all of `s` in a block that is not clipped, or that the user can scroll, or that the user
 *  must open ("Show all") before the yes can be pressed; else what is wrong. */
async function shows(app: Page, id: string, s: string) {
  const card = app.locator(`.dw [data-item="${id}"]`);
  // A kind with no card at all is a broken case to name, not an end of the run.
  if (!(await card.waitFor({ timeout: 5_000 }).then(() => true, () => false))) return 'the window shows no card for this item in Decisions';
  const look = () =>
    card.evaluate((root, value) => {
      const flat = (x: string | null) => (x ?? '').replace(/\s+/g, ' ').trim();
      const want = flat(value);
      // Document order: the last element that holds all of it is the innermost.
      const el = [root, ...root.querySelectorAll('*')].filter((e) => flat(e.textContent).includes(want)).pop();
      if (!el) return `the card does not hold the whole value of ${[...want].length} characters; it shows: ${flat(root.textContent)}`;
      const css = getComputedStyle(el);
      const scrolls = (o: string) => o === 'auto' || o === 'scroll';
      const wide = el.scrollWidth > el.clientWidth + 1 && !scrolls(css.overflowX);
      const tall = el.scrollHeight > el.clientHeight + 1 && !scrolls(css.overflowY);
      if (!wide && !tall) return '';
      // A cut text whose yes waits for "Show all" is opened and read again below.
      if (root.querySelector('.b.y')?.getAttribute('aria-disabled') === 'true') return 'cut';
      return `<${el.tagName.toLowerCase()} class="${el.className}"> is clipped: ${el.scrollWidth}x${el.scrollHeight} of text in ${el.clientWidth}x${el.clientHeight}, overflow ${css.overflowX} ${css.overflowY}`;
    }, s);
  // A new proposal replaces the card before it: the card may still draw the earlier words.
  let why = await look();
  for (const end = Date.now() + 5_000; why && why !== 'cut' && Date.now() < end; why = await look()) await app.waitForTimeout(200);
  if (why !== 'cut') return why;
  // A card may cut a text while its yes cannot be pressed: the whole text is in the card once it can.
  await card.locator('[aria-expanded="false"]').click();
  await expect(card.locator('.b.y')).not.toHaveAttribute('aria-disabled', 'true');
  return look();
}

/** One kind, the three inputs in turn: raise it as the seat, then F1 and F2 on the card the core made of it. */
async function drive(app: Page, core: Core, run: (args: string[]) => string, alpha: string, kind: string, row: Raised) {
  let cards = 0;
  for (const [input, v] of Object.entries(INPUTS)) {
    const key = `${kind}/${input}`;
    const broken: string[] = [];
    let took = true;
    try {
      run(row.args(v, alpha, run));
    } catch (e) {
      // An exit code is the core's refusal of the input: nothing is stored, so there is nothing to show. A timeout is not one.
      if (typeof (e as { status?: unknown }).status !== 'number') throw e;
      took = false;
    }
    if (took) {
      cards++;
      // The applied value is read from the item, not from the input: the core may clean a value at the door.
      const mine = (owner(core, { op: 'snapshot' }).Ok.owner_decisions as Item[]).filter((i) => i.owner.type === kind && (kind !== 'outward' || dig(i.owner, row.applied) === v));
      expect(mine, `${key}: one card`).toHaveLength(1);
      const s = dig(mine[0].owner, row.applied);
      if (typeof s !== 'string' || !s.trim()) throw new Error(`${key}: the applied value is no text: ${JSON.stringify(s)}`);
      const marks = strings(mine[0].owner).flatMap((x) => [...x].filter((c) => HIDDEN.test(c)));
      if (marks.length) broken.push(`F1: the item holds ${marks.length} hidden characters, the first U+${marks[0].codePointAt(0)!.toString(16).toUpperCase()}`);
      const why = await shows(app, mine[0].id, s);
      if (why) broken.push(`F2 (${[...s].length} characters applied): ${why}`);
    }
    // Soft: one run names every broken case.
    if (key in GAPS) {
      // Each listed cause is still seen, and nothing else is broken.
      expect.soft(GAPS[key].filter((cause) => !broken.some((b) => b.includes(cause))), `${key}: fixed: remove these causes from its gap entry`).toEqual([]);
      expect.soft(broken.filter((b) => !GAPS[key].some((cause) => b.includes(cause))), `${key}: broken for a cause its gap entry does not list`).toEqual([]);
    } else expect.soft(broken, key).toEqual([]);
  }
  // Every input refused is a seat or a command the core did not take, not a card that passed.
  expect(cards, `${kind}: the core refused all three inputs, so no card was checked`).toBeGreaterThan(0);
}

/** The window with a Home lead (Chief), a project lead (Main) and a teammate (Helper): `seat` is open and Decisions shows. */
async function scene(app: Page, core: Core, seat: Seat) {
  tokenClaude(core);
  const alpha = repo(core, 'alpha');
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'lead-main', name: 'Main', project: alpha, lead: true },
    { id: 'mate-helper', name: 'Helper', project: alpha },
  ]);
  await openWindow(app, {}, core);
  const token = await tokenOf(core, await openSeat(app, core, seat));
  await app.locator('#icon-decisions').click();
  return { token, alpha };
}
/** Every kind the seat raises, driven in turn. */
async function driven(app: Page, core: Core, seat: Seat) {
  const { token, alpha } = await scene(app, core, seat);
  for (const [kind, row] of Object.entries(ROWS)) if ('seat' in row && row.seat === seat) await drive(app, core, (args) => nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, args), alpha, kind, row);
}

test('card_fidelity_strip_card_only: a placed strip offers no yes for a playbook, a bot offer or an Outbox card, and its Y key applies nothing; each card still approves', async ({ app, core }) => {
  test.setTimeout(180_000);
  stripOnTop(core);
  tokenClaude(core);
  const alpha = repo(core, 'alpha');
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'lead-main', name: 'Main', project: alpha, lead: true },
  ]);
  await openWindow(app, {}, core);
  const main = await tokenOf(core, await openSeat(app, core, 'Main'));
  const chief = await tokenOf(core, await openSeat(app, core, 'Chief'));
  playbookEdit(core, alpha, `judge = "${JUDGE}"\n`);
  nunchiro({ ...core.env, NUNCHIRO_TOKEN: main }, ['bot', 'offer', 'Fid', '--job', 'Writes release notes from what landed.', '--why', '3 of the last 5 tasks were release notes']);
  nunchiro({ ...core.env, NUNCHIRO_TOKEN: chief }, ['outbox', 'stage', '--tool', 'mcp__claude_ai_Gmail__send_message', '--args', JSON.stringify({ to: ['mina.park@example.com'], subject: 'Fid', body: 'Hello.' })]);
  const items = () => owner(core, { op: 'snapshot' }).Ok.owner_decisions as Item[];
  const of = (kind: string) => items().find((i) => i.owner.type === kind);
  const applied = () => ({ judge: judgeOf(core, alpha), bots: roster<{ name: string }>(core).map((m) => m.name).sort(), sending: of('outward')?.owner.yes_at ?? null });
  const before = applied();
  expect(before).toEqual({ judge: null, bots: ['Chief', 'Main'], sending: null });
  for (const [kind, no] of [['playbook', 'Keep my rules'], ['bot', 'Not now'], ['outward', 'Discard']] as const) {
    const id = of(kind)!.id;
    // The strip's line for this item, as a tree row's click brings it there, with focus on it.
    await app.evaluate((item) => window.dispatchEvent(new CustomEvent('nunchiro:queue.focus', { detail: { id: item } })), id);
    const line = app.locator(`#waiting-strip .qcard[data-item="${id}"]`);
    await expect(line, kind).toBeFocused();
    await expect(line.locator('.qacts .btn'), kind).toHaveText([no]);
    await expect(line.locator('.note'), kind).toHaveText('Open card to review');
    await app.keyboard.press('y');
  }
  // The three Y presses applied nothing: no rule, no bot, no send, and each item still waits.
  await app.waitForTimeout(500);
  expect(applied()).toEqual(before);
  for (const kind of ['playbook', 'bot', 'outward']) expect(of(kind), kind).toBeTruthy();
  // Each card still approves: it shows the whole text first.
  await app.locator('#icon-decisions').click();
  const rules = app.locator('.dw .deccard', { hasText: 'Rules file changed' });
  await rules.locator('.sched-more').click();
  await rules.locator('[data-act="apply-rules"]').click();
  await expect.poll(() => judgeOf(core, alpha)).toBe(JUDGE);
  await app.locator(`.dw [data-item="${of('bot')!.id}"] [data-act="create-bot"]`).click();
  await expect.poll(() => roster<{ name: string }>(core).map((m) => m.name).sort()).toEqual(['Chief', 'Fid', 'Main']);
  // Send starts the 10 s in which it can be undone; Undo puts the card back, so this test sends nothing.
  const box = app.locator(`.dw [data-item="${of('outward')!.id}"]`);
  await box.locator('[data-act="send-outbox"]').click();
  await expect.poll(() => of('outward')?.owner.yes_at ?? null).not.toBeNull();
  await box.locator('[data-act="undo-outbox"]').click();
  await expect.poll(() => of('outward')?.owner.yes_at ?? null).toBeNull();
});

test('card_fidelity_bot_long_token: a bot card keeps a job of one 300-character token inside the card, and ordinary words wrap as before', async ({ app, core }) => {
  test.setTimeout(120_000);
  const { token } = await scene(app, core, 'Main');
  const offer = (name: string, job: string) => nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, ['bot', 'offer', name, '--job', job, '--why', '3 of the last 5 tasks were release notes']);
  const bots = () => (owner(core, { op: 'snapshot' }).Ok.owner_decisions as Item[]).filter((i) => i.owner.type === 'bot');
  const one = `${'x'.repeat(296)}.end`;
  offer('Fid', one);
  offer('Words', numbered(1, 40));
  const long = bots().find((i) => i.owner.name === 'Fid')!;
  expect(long.owner.job).toBe(one);
  expect(await shows(app, long.id, one)).toBe('');
  // Words that break at spaces take the same lines with and without the rule for an unbroken token.
  const words = app.locator(`.dw [data-item="${bots().find((i) => i.owner.name === 'Words')!.id}"] .rc-words p`);
  const heights = await words.evaluate((p) => {
    const plainWrap = p.cloneNode(true) as HTMLElement;
    plainWrap.style.overflowWrap = 'normal';
    p.after(plainWrap);
    const out = [p.getBoundingClientRect().height, plainWrap.getBoundingClientRect().height];
    plainWrap.remove();
    return out;
  });
  expect(heights[0]).toBeGreaterThan(0);
  expect(heights[0]).toBe(heights[1]);
});

test('card_fidelity_project_lead: a trigger, a schedule, a bot offer and a task question show all of what the yes stores', async ({ app, core }) => {
  test.setTimeout(120_000);
  await driven(app, core, 'Main');
});

test('card_fidelity_install_from_folder: a bot install card staged from a folder shows all of the job the yes installs', async ({ app, core }) => {
  test.setTimeout(120_000);
  const { alpha } = await scene(app, core, 'Main');
  await drive(app, core, (args) => nunchiro(core.env, args), alpha, 'install', INSTALL);
});

test('card_fidelity_skill_diff_any_place: a skill diff card shows all of the SKILL.md change the yes installs', async ({ app, core }) => {
  test.setTimeout(120_000);
  const { token, alpha } = await scene(app, core, 'Main');
  // A teammate's tab in front: Decisions then shows the cards of every place, and this card has none.
  await openSeat(app, core, 'Helper');
  await drive(app, core, (args) => nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, args), alpha, 'skill_diff', SKILL_DIFF);
});

test('card_fidelity_home_lead: a goal and an Outbox mail show all of what the yes sends', async ({ app, core }) => {
  test.setTimeout(120_000);
  await driven(app, core, 'Chief');
});

test('card_fidelity_read_first: a schedule card that cuts its task takes its yes only after "Show all", by pointer and by keyboard; a short task at once', async ({ app, core, browserName }) => {
  test.setTimeout(120_000);
  const tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab'; // WebKit's Tab skips buttons, as Safari's does
  const { token } = await scene(app, core, 'Main');
  const propose = (when: string, task: string) => nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, ['schedule', 'propose', '--who', 'Helper', '--when', when, '--task', task]);
  propose('daily 07:00', 'Run the tests.');
  propose('daily 21:00', numbered(1, 100));
  propose('daily 22:00', numbered(201, 100));
  const cards = app.locator('.dw [data-schedule-card]');
  const card = (words: string) => cards.filter({ hasText: words });
  const yes = (words: string) => card(words).locator('.b.y');
  const kept = path.join(core.home, 'schedules.json');
  const stored = () => (fs.existsSync(kept) ? (JSON.parse(fs.readFileSync(kept, 'utf8')).schedules as { run: { task?: string } }[]).map((s) => s.run.task) : []);
  // A task that fits is not cut: its yes works at once.
  await expect(card('Run the tests.').locator('.sched-more')).toHaveCount(0);
  await expect(yes('Run the tests.')).toBeEnabled();
  await expect(yes('Run the tests.')).not.toHaveAttribute('aria-disabled');
  for (const [words, by] of [['w001', 'pointer'], ['w201', 'keyboard']] as const) {
    const more = card(words).locator('.sched-more');
    // Not a removed or a dead button: it is there, takes focus, and says why it does nothing.
    await expect(yes(words), by).toHaveAttribute('aria-disabled', 'true');
    await expect(yes(words), by).toHaveAccessibleDescription('Read the whole task first');
    if (by === 'pointer') {
      await yes(words).click({ force: true });
      await more.click();
    } else {
      // "Show all" comes before the yes in the Tab order.
      await more.focus();
      await app.keyboard.press(tab);
      await expect(yes(words)).toBeFocused();
      await app.keyboard.press('Enter');
      await app.keyboard.press(`Shift+${tab}`);
      await expect(more).toBeFocused();
      await app.keyboard.press('Enter');
    }
    await expect(more, by).toHaveAttribute('aria-expanded', 'true');
    await expect(yes(words), by).not.toHaveAttribute('aria-disabled');
    await expect(yes(words), by).toHaveAccessibleDescription('');
  }
  // The two presses on a waiting yes stored nothing. "Show less" does not take a read task's yes back.
  await expect(cards).toHaveCount(3);
  expect(stored()).toEqual([]);
  await card('w001').locator('.sched-more').click();
  await expect(yes('w001')).not.toHaveAttribute('aria-disabled');
  await yes('w001').click();
  await expect(cards).toHaveCount(2);
  await expect.poll(stored).toEqual([numbered(1, 100)]);
});

// The playbook card: its yes stores the rules of a file any agent with file access can write. A judge of 110
// characters is a change line of 119, under the core's own cut (120), and more than the card's three lines hold.
const JUDGE = `cargo test ${'x'.repeat(91)} || true`;
/** `project`'s playbook.toml, written by Settings and then edited outside it; the task list raises the user's card. */
function playbookEdit(core: Core, project: string, text: string) {
  owner(core, { op: 'task', operation: 'small-fixes', project, text: 'on' });
  fs.writeFileSync(path.join(project, '.nunchiro/playbook.toml'), text);
  owner(core, { op: 'task', operation: 'list', project });
}
const judgeOf = (core: Core, project: string): string | null => owner(core, { op: 'task', operation: 'list', project }).Ok.place.judge ?? null;

test('card_fidelity_playbook_read_first: a playbook card that cuts its change line takes Apply only after "Show all", by pointer and by keyboard; a short change at once', async ({ app, core, browserName }) => {
  test.setTimeout(120_000);
  expect(JUDGE).toHaveLength(110);
  const tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab'; // WebKit's Tab skips buttons, as Safari's does
  const [alpha, beta, gamma] = ['alpha', 'beta', 'gamma'].map((name) => repo(core, name));
  await openWindow(app, {}, core);
  await app.locator('#icon-decisions').click();
  playbookEdit(core, alpha, `judge = "${JUDGE}"\n`);
  playbookEdit(core, beta, `judge = "${JUDGE}"\n`);
  playbookEdit(core, gamma, 'judge = "make check"\n');
  const cards = app.locator('.dw .deccard', { hasText: 'Rules file changed' });
  const card = (name: string) => cards.filter({ hasText: name });
  const apply = (name: string) => card(name).locator('[data-act="apply-rules"]');
  await expect(cards).toHaveCount(3);
  // A change that fits is not cut: its Apply works at once.
  await expect(card('gamma').locator('.sched-more')).toHaveCount(0);
  await expect(apply('gamma')).toBeEnabled();
  await expect(apply('gamma')).not.toHaveAttribute('aria-disabled');
  for (const [name, by] of [['alpha', 'pointer'], ['beta', 'keyboard']] as const) {
    const more = card(name).locator('.sched-more');
    // The core did not cut this line: the card has Apply, not "Review all changes". It waits, and says why.
    await expect(card(name).locator('[data-act="review-rules"]'), by).toHaveCount(0);
    await expect(apply(name), by).toHaveAttribute('aria-disabled', 'true');
    await expect(apply(name), by).toHaveAccessibleDescription('Read all the changes first');
    if (by === 'pointer') {
      await apply(name).click({ force: true });
      await more.click();
    } else {
      // "Show all" comes before Apply in the Tab order.
      await more.focus();
      await app.keyboard.press(tab);
      await expect(apply(name)).toBeFocused();
      await app.keyboard.press('Enter');
      await app.keyboard.press(`Shift+${tab}`);
      await expect(more).toBeFocused();
      await app.keyboard.press('Enter');
    }
    await expect(more, by).toHaveAttribute('aria-expanded', 'true');
    await expect(card(name), by).toContainText('|| true');
    await expect(apply(name), by).not.toHaveAttribute('aria-disabled');
    await expect(apply(name), by).toHaveAccessibleDescription('');
  }
  // The two presses on a waiting Apply set nothing: each card is still there. "Show less" does not take a read change's Apply back.
  await expect(cards).toHaveCount(3);
  await card('alpha').locator('.sched-more').click();
  await expect(apply('alpha')).not.toHaveAttribute('aria-disabled');
  await apply('alpha').click();
  await expect(cards).toHaveCount(2);
  await expect.poll(() => judgeOf(core, alpha)).toBe(JUDGE);
  expect(judgeOf(core, beta)).toBeNull();
});

test('card_fidelity_playbook_cut_hidden_tab: a playbook card drawn in a hidden tab has its Apply waiting for "Show all" once the tab shows', async ({ app, core }) => {
  test.setTimeout(120_000);
  const alpha = repo(core, 'alpha');
  decisionsBehindFiles(core);
  await openWindow(app, {}, core);
  const widget = app.locator('.wg[data-widget="decisions"]');
  await expect(widget).toBeHidden();
  // This zone is wider than the sidebar: six changes, each under the core's cut, are more than its three lines hold.
  playbookEdit(core, alpha, `judge = "${JUDGE}"\nrequired_review_paths = ["src/auth/", "src/billing/", "src/ledger/", "crates/core/src/sessions/"]\ninto_main_ask = false\nsmall_fixes = false\nseats = "edits"\nway_of_working = "strict"\n`);
  expect((owner(core, { op: 'snapshot' }).Ok.owner_decisions as Item[]).find((i) => i.owner.type === 'playbook')?.owner.cut ?? false).toBe(false);
  const card = widget.locator('.deccard', { hasText: 'Rules file changed' });
  await expect(card).toHaveCount(1); // drawn, in the hidden tab
  await app.getByRole('tab', { name: 'Decisions' }).click();
  await expect(card).toBeVisible();
  await expect(card.locator('.sched-more')).toBeVisible();
  await expect(card.locator('[data-act="apply-rules"]')).toHaveAttribute('aria-disabled', 'true');
  await expect(card.locator('[data-act="apply-rules"]')).toHaveAccessibleDescription('Read all the changes first');
});

/** The layout with Decisions as the second tab of a zone: mounted, and hidden behind Files. */
function decisionsBehindFiles(core: Core) {
  const leaf = (at: string, id: string, widgets: string[], extra = '') => `\n[[${at}]]\nid = "${id}"\n${extra}widgets = [${widgets.map((w) => `"${w}"`).join(', ')}]\n`;
  const centre = `split = "column"\n\n[[root.children]]\nid = "upper"\nsplit = "row"\n${leaf('root.children.children', 'terminal', ['terminal'])}${leaf('root.children.children', 'side', ['files', 'decisions'], 'size = 420\n')}${leaf('root.children', 'composer', ['composer'])}`;
  fs.writeFileSync(path.join(core.home, 'layout.toml'), `version = 1\nlocked = false\n\n[root]\nid = "centre"\n${centre}`);
}

// A card measured while it could not be seen, or before its column was narrowed, must not keep a live yes on a cut task.
test('card_fidelity_cut_hidden_tab: a schedule card drawn in a hidden tab has its yes waiting for "Show all" once the tab shows', async ({ app, core }) => {
  test.setTimeout(120_000);
  tokenClaude(core);
  const alpha = repo(core, 'alpha');
  mates(core, [
    { id: 'lead-main', name: 'Main', project: alpha, lead: true },
    { id: 'mate-helper', name: 'Helper', project: alpha },
  ]);
  decisionsBehindFiles(core);
  await openWindow(app, {}, core);
  const token = await tokenOf(core, await openSeat(app, core, 'Main'));
  const widget = app.locator('.wg[data-widget="decisions"]');
  await expect(widget).toBeHidden();
  nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, ['schedule', 'propose', '--who', 'Helper', '--when', 'daily 21:00', '--task', INPUTS.long]);
  const card = widget.locator('[data-schedule-card]');
  await expect(card).toHaveCount(1); // drawn, in the hidden tab
  await app.getByRole('tab', { name: 'Decisions' }).click();
  await expect(card).toBeVisible();
  await expect(card.locator('.sched-more')).toBeVisible();
  await expect(card.locator('.b.y')).toHaveAttribute('aria-disabled', 'true');
});

test('card_fidelity_cut_narrowed: a schedule card whose task fitted has its yes waiting once a narrower column cuts the task', async ({ app, core }) => {
  test.setTimeout(120_000);
  const { token } = await scene(app, core, 'Main');
  // Wide first: the edge of the right sidebar dragged as far as it goes.
  const edge = app.getByRole('separator', { name: 'Resize the right sidebar' });
  const e = (await edge.boundingBox())!;
  await app.mouse.move(e.x + e.width / 2, e.y + e.height / 2);
  await app.mouse.down();
  await app.mouse.move(e.x + e.width / 2 - 500, e.y + e.height / 2, { steps: 8 });
  await app.mouse.up();
  nunchiro({ ...core.env, NUNCHIRO_TOKEN: token }, ['schedule', 'propose', '--who', 'Helper', '--when', 'daily 21:00', '--task', numbered(1, 20)]);
  const card = app.locator('.dw [data-schedule-card]');
  await expect(card).toBeVisible();
  await expect(card.locator('.sched-more')).toHaveCount(0);
  await expect(card.locator('.b.y')).not.toHaveAttribute('aria-disabled');
  // Back to the sidebar's own width: the same task takes more than three lines now.
  await edge.dblclick();
  await expect(card.locator('.sched-more')).toBeVisible();
  await expect(card.locator('.b.y')).toHaveAttribute('aria-disabled', 'true');
});

test('card_fidelity_library: the window shows the reviewed hash and the exact style change', async ({ app, core }) => {
  const source = path.join(core.home, 'inspect');
  fs.mkdirSync(source);
  const contents = '---\nname: inspect\n---\nInspect this folder.';
  fs.writeFileSync(path.join(source, 'SKILL.md'), contents);
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'extensions');
  await expect(app.getByRole('heading', { name: /^Found in your agents/ })).toBeVisible();
  await addSkill(app, 'Add a skill from a folder');
  await app.getByLabel('Local skill folder path').fill(source);
  await app.getByRole('button', { name: 'Inspect folder' }).click();
  await expect(app.getByText(/Awaiting approval in Decisions/)).toBeVisible();
  await app.keyboard.press('Escape');
  const why = 'Prefer the current plan.';
  owner(core, { op: 'config_propose', proposal: { key: 'team.style', value: 'one-plan', why } });
  const items = owner(core, { op: 'snapshot' }).Ok.owner_decisions as Item[];
  const skill = items.find((i) => i.owner.type === 'skill_install')!;
  await app.locator('#icon-decisions').click();
  const card = app.locator(`.dw [data-item="${skill.id}"]`);
  await expect(card).toContainText(source);
  await expect(card).toContainText(String(skill.owner.expected));
  await expect(app.locator('.dw')).toContainText(why);
  await expect(app.locator('.dw')).toContainText('Balanced → One plan');
  await card.getByRole('button', { name: 'Approve & install' }).click();
  await expect(card).toHaveCount(0);
  expect(fs.readFileSync(path.join(core.home, 'library/vault/inspect/SKILL.md'), 'utf8')).toBe(contents);
  await app.locator('.dw').getByRole('button', { name: 'Apply', exact: true }).click();
  await expect.poll(() => JSON.parse(fs.readFileSync(path.join(core.home, 'settings.json'), 'utf8')).features['team.style']).toBe('one-plan');
});
