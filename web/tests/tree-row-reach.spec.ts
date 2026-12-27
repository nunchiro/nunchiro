// What a row says and opens (docs/design/tree-and-permissions.md): its tooltip can be read where it stands, a level has its
// word, a session of the Home folder is never out of reach or out of the counts, one row alone is selected, and two children
// with one name say their machine.
import type { Locator, Page } from '@playwright/test';
import { expect, openWindow, test, type Core } from './fixtures';
import { mates, openSeat, tokenClaude } from './leader-990';
import { harness, letGo, link, row, viewMenu, type P } from './tree-harness';
import { openQuiet } from './tree-seed';

const FAR = { machines: [{ machine: 'macbook', access: 'full', channel: { state: 'up' } }] };
const mate = (app: Page, id: string) => app.locator(`.tree .home-mate[data-mate="${id}"] .row.wt2`).first();
const bar = (scope: Locator, tone: string) => scope.locator(`.hbars > .hb[data-tone="${tone}"]`);
const pick = async (app: Page, role: 'menuitemradio' | 'menuitemcheckbox', name: string) => ((await viewMenu(app)).getByRole(role, { name }).click(), letGo(app));

/** The words of a row's tooltip that a user cannot see: hidden, out of the window, or under or cut by something else. */
const unread = (r: Locator) =>
  r.evaluate((e) => {
    const tip = e.querySelector<HTMLElement>('.tip')!;
    const s = getComputedStyle(tip);
    if (s.display === 'none' || s.visibility !== 'visible' || Number(s.opacity) < 1) return ['the tooltip is not shown'];
    tip.style.pointerEvents = 'auto'; // so that a point finds it; it lets the pointer through otherwise
    const bad: string[] = [];
    const words = document.createTreeWalker(tip, NodeFilter.SHOW_TEXT);
    for (let n = words.nextNode(); n; n = words.nextNode()) {
      const range = document.createRange();
      range.selectNodeContents(n);
      for (const b of range.getClientRects())
        for (const x of [b.left + 1, (b.left + b.right) / 2, b.right - 1])
          if (b.width > 2 && !tip.contains(document.elementFromPoint(x, (b.top + b.bottom) / 2))) bad.push(`${n.textContent} at ${Math.round(x)},${Math.round(b.top)}`);
    }
    tip.style.pointerEvents = '';
    return bad;
  });

/** Chief, Inbox (a running seat) and a project with a Lead's two children; `home` is the Home folder. */
async function scene(app: Page, core: Core) {
  openQuiet(core);
  tokenClaude(core);
  mates(core, [
    { id: 'mate-chief', name: 'Chief', lead: true },
    { id: 'mate-inbox', name: 'Inbox' },
  ]);
  const p = core.project('demo');
  const ids: Record<string, string> = { lead: core.shell(p, 'Lead').id, a: core.shell(p, 'kid-a').id, b: core.shell(p, 'kid-b').id, solo: core.wtShell(p, 'solo').id };
  const set = await harness(app, FAR);
  await openWindow(app, {}, core);
  ids.chief = await openSeat(app, core, 'Chief');
  ids.inbox = await openSeat(app, core, 'Inbox');
  const home = core.cli('snapshot', '--json').sessions.find((s: { id: string }) => s.id === ids.inbox).project as string;
  await link(app);
  await letGo(app);
  await expect(app.locator('.mfilter')).toBeVisible();
  return { p, ids, set, home, group: app.locator('.tree .home-grp') };
}

for (const width of [250, 210])
  test(`tooltip_can_be_read: every word is in sight on hover and on keyboard focus, at the first row, the last one and a scrolled one (${width} px)`, async ({ app, core }) => {
    const { p, ids, set } = await scene(app, core);
    for (let i = 0; i < 12; i++) core.wtShell(p, `more-${i}`);
    const last = core.wtShell(core.project('zeta'), 'last').id;
    const claude: P = { kind: 'claude', machine: 'macbook' };
    const all = (st: 'work' | 'idle'): Record<string, P> => ({ Inbox: { st, level: 'light', model: 'haiku' }, solo: { ...claude, st }, last: { ...claude, st } });
    set(all('work'));
    await expect(row(app, last)).toHaveAttribute('data-mark', 'work');
    set(all('idle')); // the end of a turn that the window saw starts the cache countdown
    await letGo(app);
    await app.setViewportSize({ width: 1280, height: 480 });
    await app.locator('.sbar.l').evaluate((e, w) => void ((e as HTMLElement).style.width = `${w}px`), width);
    expect(await app.locator('.tree').evaluate((e) => e.scrollHeight > e.clientHeight), 'the tree scrolls').toBe(true);
    const cases: [string, Locator, string][] = [['bot', mate(app, 'mate-inbox'), 'Runs on Haiku'], ['session', row(app, ids.solo), 'Runs on macbook'], ['last row', row(app, last), 'Runs on macbook']];
    for (const [kind, r, words] of cases)
      for (const how of ['hover', 'focus'] as const) {
        await letGo(app);
        await r.scrollIntoViewIfNeeded();
        if (how === 'hover') await r.hover();
        else {
          await app.keyboard.press('Tab');
          await r.focus();
        }
        await expect(r.locator('.tip')).toContainText(words);
        await expect(r.locator('.tip .cache')).toContainText('Prompt cache expires in');
        await expect.poll(() => unread(r), { message: `${kind}, ${how}` }).toEqual([]);
      }
  });

test('level_is_a_word: two levels on one model read apart in the tooltip and in the label', async ({ app, core }) => {
  const { set } = await scene(app, core);
  set({ Chief: { level: 'standard', model: 'haiku' }, Inbox: { level: 'light', model: 'haiku' } });
  for (const [id, word] of [['mate-chief', 'Standard'], ['mate-inbox', 'Light']]) {
    await expect(mate(app, id)).toHaveAccessibleName(new RegExp(`${word} · Runs on Haiku`));
    await expect(mate(app, id).locator('.tip')).toContainText(`${word} · Runs on Haiku`);
  }
  set({ Chief: { level: 'deep', model: 'opus' } });
  await expect(mate(app, 'mate-chief')).toHaveAccessibleName(/Deep · Runs on Opus/);
});

test('home_session_is_in_reach: it has a row, and the bar of its machine opens it', async ({ app, core }) => {
  const { ids, set, home, group } = await scene(app, core);
  const mine = core.shell(home, 'mine').id;
  set({ mine: { st: 'need' } });
  await expect(group.locator(`.row.wt2[data-menu-session="${mine}"]`)).toHaveAttribute('data-mark', 'need');
  await row(app, ids.solo).click(); // another project's tabs are in front
  await pick(app, 'menuitemradio', 'Machine');
  await expect(row(app, mine)).toBeVisible();
  const need = bar(app.locator('.tree .mach').first(), 'need');
  await expect(need).toHaveAttribute('data-n', '1');
  await need.click();
  await expect(app.locator(`.tab[data-tab="${mine}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(row(app, mine)).toHaveAttribute('aria-current', 'true');
  await row(app, ids.solo).click();
  await row(app, mine).click();
  await expect(app.locator(`.tab[data-tab="${mine}"]`)).toHaveAttribute('aria-selected', 'true');
});

test('finished_home_session_is_counted: on the Bots head and on its machine, with a row until it is closed', async ({ app, core }) => {
  const { set, home, group } = await scene(app, core);
  const mine = core.shell(home, 'mine').id;
  set({ mine: { st: 'work' } });
  await expect(bar(group, 'work')).toHaveAttribute('data-n', '1');
  set({ mine: { st: 'ended', age: 0 } });
  await letGo(app);
  await expect(bar(group, 'done')).toHaveAttribute('data-n', '1');
  await expect(row(app, mine)).toHaveCount(1);
  await group.getByRole('button', { name: /^Collapse/ }).click();
  await expect(bar(group, 'done')).toHaveAttribute('data-n', '1');
  set({ mine: { st: 'shut', age: 0 } });
  await expect(row(app, mine)).toHaveCount(0);
  await expect(bar(group, 'done')).toHaveAttribute('data-n', '1');
  await pick(app, 'menuitemradio', 'Machine');
  await expect(bar(app.locator('.tree .mach').first(), 'done')).toHaveAttribute('data-n', '1');
});

test('child_of_an_ended_bot_is_in_reach: with no row to lead to it, it has its own', async ({ app, core }) => {
  const { set, home, group } = await scene(app, core);
  const left = core.shell(home, 'left').id;
  const rest: P = { st: 'ended', age: 30 }; // a running Chief leads the other bots, so it would count the child itself
  set({ left: { parent: 'Inbox', st: 'idle' }, Chief: rest });
  await letGo(app);
  await expect(mate(app, 'mate-inbox').locator('.cpill')).toHaveText('· 1');
  await expect(row(app, left)).toHaveCount(0); // its bot leads to it
  set({ left: { parent: 'Inbox', st: 'idle' }, Chief: rest, Inbox: rest });
  await expect(group.locator('.home-mate[data-mate="mate-inbox"]')).toContainText('not running');
  await expect(row(app, left)).toHaveCount(1);
});

test('only_the_open_bot_is_selected: also when another bot started it', async ({ app, core }) => {
  const { set, group } = await scene(app, core);
  set({ Inbox: { parent: 'Chief', st: 'work' } });
  const on = group.locator('.row.wt2[aria-current="true"]');
  for (const kids of [false, true]) {
    if (kids) await pick(app, 'menuitemcheckbox', 'Show running subagents in sidebar');
    for (const id of ['mate-inbox', 'mate-chief', 'mate-inbox']) {
      await mate(app, id).click();
      await expect(mate(app, id), `${id}, children shown: ${kids}`).toHaveAttribute('aria-current', 'true');
      await expect(on).toHaveCount(1);
    }
  }
});

test('children_with_one_name_say_their_machine: a Lead\'s and a bot\'s, and no other child does', async ({ app, core }) => {
  const { ids, set, home } = await scene(app, core);
  const [c, d] = [core.shell(home, 'kid-c').id, core.shell(home, 'kid-d').id];
  const kids = (as?: string): Record<string, P> => ({
    'kid-a': { parent: 'Lead', st: 'work', as },
    'kid-b': { parent: 'Lead', st: 'work', as, machine: 'macbook' },
    'kid-c': { parent: 'Inbox', st: 'work', as },
    'kid-d': { parent: 'Inbox', st: 'work', as, machine: 'macbook' },
  });
  set(kids());
  await pick(app, 'menuitemcheckbox', 'Show running subagents in sidebar');
  for (const id of [ids.a, ids.b, c, d]) await expect(row(app, id)).toBeVisible();
  await expect(app.locator('.tree .mach-pill')).toHaveCount(0);
  set(kids('Review'));
  await letGo(app);
  for (const id of [ids.b, d]) await expect(row(app, id).locator('.mach-pill')).toHaveText('macbook');
  for (const id of [ids.a, c]) await expect(row(app, id).locator('.mach-pill')).toHaveCount(1);
  await expect(app.locator('.tree .mach-pill')).toHaveCount(4);
});
