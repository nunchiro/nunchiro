// Messages of other senders on a tree row: a line in its tooltip and its label, and an orange envelope only in trouble, when
// the agent does nothing, waits for nobody, and a message has not gone in for 10 minutes. The rows are written into the
// core's snapshots (tree-harness.ts).
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { THEMES } from '../src/themes/catalog/catalog.gen';
import { contrast } from '../src/themes/derive';
import { parseGhostty } from '../src/themes/ghostty';
import { DARK_PICK, LIGHT_PICK } from '../src/themes/nunchiro';
import { expect, openWindow, test, type Core } from './fixtures';
import { harness, letGo, link, row, type P } from './tree-harness';
import { openQuiet } from './tree-seed';

const mail = (r: Locator) => r.locator('.wmail');
const six: [number, string?, string?][] = [[12], [11], [9], [5], [2], [1]];
type Sent = { op: string; [k: string]: unknown };
async function scene(app: Page, core: Core, machines: string[] = [], sent: Sent[] = []) {
  openQuiet(core);
  const p = core.project('demo');
  const [lead] = [core.shell(p, 'Lead with a long name').id, core.shell(p, 'kid')];
  const [solo, far] = [core.wtShell(p, 'solo').id, core.wtShell(p, 'far').id];
  const pair = core.wtShell(p, 'pair-a');
  const late = core.shell(pair.cwd, 'pair-b').id;
  // The rows exist only in the patched snapshots: a choice is read here and never reaches the core.
  const set = await harness(app, { machines, hold: (r) => (r.op.startsWith('send_') ? (sent.push(r as Sent), new Promise<void>(() => {})) : undefined) });
  const base: Record<string, P> = { kid: { parent: 'Lead with a long name', st: 'idle' } };
  await openWindow(app, {}, core);
  if (machines.length) await link(app);
  await letGo(app);
  return { set: (next: Record<string, P>) => set({ ...base, ...next }), lead, solo, far, pair: pair.id, late };
}

test('envelope_only_in_trouble: each condition alone keeps it away', async ({ app, core }) => {
  const { set, solo } = await scene(app, core);
  const r = row(app, solo);
  const show = async (p: P, n: number, why: string) => {
    set({ solo: p });
    await letGo(app);
    await expect(r, why).toHaveAttribute('aria-label', p.mail ? /messages? waiting/ : /./);
    await (n ? expect(mail(r), why).toHaveText(String(n)) : expect(mail(r), why).toHaveCount(0));
  };
  await show({ st: 'idle', mail: [[11]] }, 1, 'idle, 11 minutes');
  await show({ st: 'idle', mail: [[9]] }, 0, '9 minutes');
  await show({ st: 'work', mail: [[11, 'turn']] }, 0, 'the agent works');
  await show({ st: 'need', mail: [[11]] }, 0, 'it waits for an answer');
  await show({ st: 'fail', mail: [[11, 'stuck']] }, 0, 'failed is red already');
  await show({ st: 'idle', mail: [[11, 'later']] }, 0, 'only "Later"');
  await show({ st: 'idle', mail: [[11, 'attached']] }, 0, 'only attached');
  await show({ st: 'idle', mail: [[30, 'later'], [40, 'attached'], [11], [2]] }, 2, 'the two that should have gone in');
  await show({ st: 'work', mail: [[30, 'later'], [11, 'turn']] }, 0, 'the agent begins to work');
});

test('envelope_comes_by_itself: at the 10 minute mark with no new snapshot', async ({ app, core }) => {
  const { set, solo } = await scene(app, core);
  set({ solo: { st: 'idle', mail: [[9 + 54 / 60]] } }); // 6 seconds to go
  await letGo(app);
  await expect(row(app, solo)).toHaveAttribute('aria-label', /1 message waiting/);
  await expect(mail(row(app, solo))).toHaveCount(0);
  await expect(mail(row(app, solo))).toHaveText('1', { timeout: 10_000 });
});

test('row_says_how_many_wait: one line in the tooltip and in the label, while the agent works too', async ({ app, core }) => {
  const { set, solo } = await scene(app, core);
  set({ solo: { st: 'work', mail: six } });
  await letGo(app);
  await expect(row(app, solo)).toHaveAttribute('aria-label', /6 messages waiting/);
  await row(app, solo).hover();
  await expect(row(app, solo).locator('.tip')).toBeVisible();
  await expect(row(app, solo).locator('.tip')).toContainText('6 messages waiting');
});

test('envelope_opens_the_chat: also of the one session in trouble in a row of two', async ({ app, core }) => {
  const { set, solo, pair, late } = await scene(app, core);
  set({ solo: { st: 'idle', mail: [[11]] }, 'pair-a': { st: 'work', age: 1 }, 'pair-b': { st: 'idle', age: 30, mail: [[11]] } });
  await letGo(app);
  await mail(row(app, solo)).click();
  await expect(app.locator(`.tab[data-tab="${solo}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect(listOf(app)).toHaveCount(1); // it comes a few frames after the tab
  await app.keyboard.press('Escape');
  await letGo(app);
  await app.locator('.tree .row.wt2:has(.wmail)', { hasText: 'pair-' }).locator('.wmail').click();
  await expect(app.locator(`.tab[data-tab="${late}"]`)).toHaveAttribute('aria-selected', 'true');
  expect(pair).not.toBe(late);
});

test('envelope_on_three_machines: this Mac\'s row shows it; another Mac\'s clock is not trusted, so its rows only say how many wait', async ({ app, core }) => {
  const { set, solo, far, lead } = await scene(app, core, ['macbook', 'studio']);
  set({ solo: { st: 'idle', mail: [[11]] }, far: { st: 'idle', machine: 'macbook', mail: [[11], [12]] }, 'Lead with a long name': { st: 'idle', machine: 'studio', mail: six }, kid: { st: 'idle', machine: 'studio', parent: 'Lead with a long name' } });
  await letGo(app);
  await expect(mail(row(app, solo))).toHaveText('1');
  for (const [id, words] of [[far, /2 messages waiting/], [lead, /6 messages waiting/]] as const) {
    await expect(row(app, id)).toHaveAttribute('aria-label', words);
    await expect(mail(row(app, id))).toHaveCount(0); // 10 minutes from the moment this window saw them (waiting-model.spec.ts)
  }
});

for (const w of [240, 0])
  for (const st of ['idle', 'need'] as const)
    test(`nothing_overlaps_in_the_row: ${w || 'the default'} px, ${st}, a Lead with a count and 6 waiting messages`, async ({ app, core }) => {
      const { set, lead } = await scene(app, core);
      if (w) await app.evaluate((n) => document.querySelectorAll<HTMLElement>('aside.sbar.l').forEach((e) => (e.style.width = `${n}px`)), w);
      set({ 'Lead with a long name': { st, kind: 'claude', mail: six } });
      await letGo(app);
      const r = row(app, lead);
      await expect(mail(r)).toHaveCount(st === 'idle' ? 1 : 0);
      const parts = await r.evaluate((e) =>
        ['.ricon', '.nm', '.cpill', '.wmail', '.rslot'].flatMap((q) => [...e.querySelectorAll(q)].map((x) => ({ q, b: x.getBoundingClientRect() }))).map(({ q, b }) => ({ q, l: b.left, r: b.right })).concat({ q: 'row', l: e.getBoundingClientRect().right, r: 0 }),
      );
      expect(parts.map((x) => x.q)).toContain('.cpill');
      for (let i = 1; i < parts.length; i++) expect(parts[i].l, `${parts[i].q} after ${parts[i - 1].q}`).toBeGreaterThanOrEqual(parts[i - 1].r - 0.5);
      expect(parts[1].r - parts[1].l, 'the name stays readable').toBeGreaterThanOrEqual(32);
    });

const listOf = (app: Page) => app.getByRole('dialog', { name: /messages? waiting/ });
const item = (app: Page) => app.getByRole('menu', { name: 'Actions' }).locator('[data-command="knock.list"]');
for (const by of ['mouse', 'Shift+F10'] as const)
  test(`menu_opens_the_list_without_an_input_box: by ${by}: a terminal's row offers its messages, each with its three choices`, async ({ app, core }) => {
    const sent: Sent[] = [];
    const { set, solo } = await scene(app, core, [], sent);
    set({ solo: { st: 'work', mail: [[3, 'turn'], [2, 'later'], ...six.slice(2)] } });
    await letGo(app);
    const r = row(app, solo);
    if (by === 'mouse') await r.click({ button: 'right' });
    else await r.focus(), await app.keyboard.press('Shift+F10');
    await expect(item(app)).toHaveText('Messages waiting (6)');
    if (by === 'mouse') await item(app).click();
    else {
      for (let i = 0; i < 20 && !(await item(app).and(app.locator('[data-current]')).count()); i++) await app.keyboard.press('ArrowDown');
      await app.keyboard.press('Enter');
    }
    await expect(listOf(app)).toHaveAccessibleName('6 messages waiting');
    await expect(listOf(app).locator('.wm-i')).toHaveCount(6);
    await expect(listOf(app).locator('summary').first()).toBeFocused();
    await expect(app.locator('.composer .wm-line')).toHaveCount(0); // no line in the terminal
    const box = (await listOf(app).boundingBox())!;
    const view = app.viewportSize()!;
    expect(box.x >= 0 && box.y >= 0 && box.x + box.width <= view.width && box.y + box.height <= view.height).toBe(true);
    for (const name of ['Send now', 'Attach to my next prompt', 'Later']) await listOf(app).locator('.wm-i').first().getByRole('button', { name }).click();
    await expect.poll(() => sent).toEqual(['send_now', 'send_attach', 'send_later'].map((op) => ({ op, id: solo, send: 'm0' })));
    await app.keyboard.press('Escape');
    await expect(listOf(app)).toHaveCount(0);
    await expect(r).toBeFocused();
  });

test('menu_item_only_while_messages_wait: none at zero, one with an attached message too, none where the chat has its line', async ({ app, core }) => {
  const { set, solo } = await scene(app, core);
  for (const [p, n] of [[{ st: 'idle' }, 0], [{ st: 'idle', mail: [[3, 'attached']] }, 1], [{ st: 'idle', kind: 'claude', mail: [[3]] }, 0], [{ st: 'idle', mail: [[3]] }, 1]] as [P, number][]) {
    set({ solo: p });
    await letGo(app);
    await expect(row(app, solo)).toHaveAttribute('aria-label', p.mail ? /1 message waiting/ : /^(?!.*waiting)/);
    await row(app, solo).click({ button: 'right' });
    await expect(app.getByRole('menu', { name: 'Actions' })).toBeVisible();
    await expect(item(app)).toHaveCount(n);
    await app.keyboard.press('Escape');
  }
});

test('list_closes_when_another_session_comes_to_the_front: by the keyboard, with no click outside', async ({ app, core }) => {
  const { set, solo, lead } = await scene(app, core);
  set({ solo: { st: 'idle', mail: [[3]] } });
  await letGo(app);
  const tab = (id: string) => app.locator(`.tab[data-tab="${id}"]`);
  await row(app, lead).click();
  await expect(tab(lead)).toHaveAttribute('aria-selected', 'true');
  await row(app, solo).click({ button: 'right' });
  await item(app).click();
  await expect(tab(solo)).toHaveAttribute('aria-selected', 'true');
  await expect(listOf(app).locator('.wm-i')).toHaveCount(1);
  const at = await app.locator('.tab[data-tab]').evaluateAll((l, id) => l.findIndex((e) => (e as HTMLElement).dataset.tab === id), lead);
  await app.keyboard.press(`Meta+Digit${at + 1}`);
  await expect(tab(lead)).toHaveAttribute('aria-selected', 'true');
  await expect(listOf(app)).toHaveCount(0);
});

test('list_on_its_way_stays_closed_over_another_session: the other one comes to the front before the list is there', async ({ app, core }) => {
  const { set, solo, lead } = await scene(app, core);
  set({ solo: { st: 'idle', mail: [[3]] } });
  await letGo(app);
  await row(app, lead).click();
  await expect(app.locator(`.tab[data-tab="${lead}"]`)).toHaveAttribute('aria-selected', 'true');
  await row(app, solo).click({ button: 'right' });
  await expect(item(app)).toBeVisible();
  // In the page: the list comes about five frames after the press, and a press from here can be later than that.
  const seen = await app.evaluate(async (other) => {
    const frame = () => new Promise(requestAnimationFrame);
    const front = () => document.querySelector('.tab[aria-selected="true"]')?.getAttribute('data-tab');
    document.querySelector<HTMLElement>('[role="menu"] [data-command="knock.list"]')!.click();
    await frame();
    const first = front();
    document.querySelector<HTMLElement>(`.tab[data-tab="${other}"]`)!.click();
    let lists = 0;
    for (let i = 0; i < 15; i++) (await frame(), (lists += document.querySelectorAll('.wm-pop').length));
    return { first, then: front(), lists };
  }, lead);
  expect(seen).toEqual({ first: solo, then: lead, lists: 0 });
});

test('one_row_two_terminals: the tooltip, the menu and the list have one number, and each message goes to its own session', async ({ app, core }) => {
  const sent: Sent[] = [];
  const { set, pair, late } = await scene(app, core, [], sent);
  const both = { 'pair-a': { st: 'idle', mail: [[3]] }, 'pair-b': { st: 'idle', mail: [[2]] } } satisfies Record<string, P>;
  set(both);
  await letGo(app);
  const r = app.locator('.tree .row.wt2', { hasText: 'pair-' });
  await expect(r).toHaveAttribute('aria-label', /2 messages waiting/);
  await r.click({ button: 'right' });
  await expect(item(app)).toHaveText('Messages waiting (2)');
  await item(app).click();
  await expect(listOf(app)).toHaveAccessibleName('2 messages waiting');
  await expect(listOf(app).locator('.wm-i')).toHaveCount(2);
  const [first, second] = [listOf(app).getByRole('group', { name: 'pair-a' }), listOf(app).getByRole('group', { name: 'pair-b' })];
  for (const g of [first, second]) await g.getByRole('button', { name: 'Send now' }).click();
  await expect.poll(() => sent).toEqual([pair, late].map((id) => ({ op: 'send_now', id, send: 'm0' })));
  // The last message of one session goes: the other's stays.
  set({ ...both, 'pair-a': { st: 'idle' } });
  await expect(listOf(app)).toHaveAccessibleName('1 message waiting');
  await expect(second.locator('.wm-i')).toHaveCount(1);
});

test('list_grows_inside_the_window: a long message opened near the bottom keeps its three choices in view', async ({ app, core }) => {
  const { set, solo } = await scene(app, core);
  set({ solo: { st: 'idle', mail: [[3], [2, undefined, 'A long line of words.\n'.repeat(12)]] } });
  await letGo(app);
  const low = Math.ceil((await row(app, solo).boundingBox())!.y) + 200;
  await app.setViewportSize({ width: 1440, height: low });
  await letGo(app);
  await row(app, solo).click({ button: 'right' });
  await item(app).click();
  const long = listOf(app).locator('.wm-i').nth(1);
  await long.locator('summary').click();
  await expect(long.getByRole('button', { name: 'Send now' })).toBeVisible();
  await expect.poll(async () => { const b = (await listOf(app).boundingBox())!; return b.y >= 0 && b.y + b.height <= low; }).toBe(true);
  for (const name of ['Send now', 'Attach to my next prompt', 'Later']) {
    const b = long.getByRole('button', { name });
    await b.focus();
    await expect(b).toBeInViewport({ ratio: 1 });
  }
});

test('open_menu_keeps_its_items: the last message goes in while the menu is open; the same key never reaches another action', async ({ app, core }) => {
  const { set, solo } = await scene(app, core);
  set({ solo: { st: 'idle', mail: [[3]] } });
  await letGo(app);
  await row(app, solo).focus();
  await app.keyboard.press('Shift+F10');
  const ids = () => app.getByRole('menu', { name: 'Actions' }).locator('[data-command]').evaluateAll((l) => l.map((e) => (e as HTMLElement).dataset.command));
  const before = await ids();
  for (let i = 0; i < 20 && !(await item(app).and(app.locator('[data-current]')).count()); i++) await app.keyboard.press('ArrowDown');
  set({ solo: { st: 'idle' } });
  await expect(row(app, solo)).toHaveAttribute('aria-label', /^(?!.*waiting)/);
  expect(await ids()).toEqual(before);
  await expect(item(app)).toHaveAttribute('aria-disabled', 'true');
  await expect(item(app)).toHaveAttribute('data-current', '');
  await app.keyboard.press('Enter');
  await expect(app.getByRole('menu', { name: 'Actions' })).toHaveCount(0);
  await expect(app.locator('.tree .wtrename')).toHaveCount(0);
  await expect(listOf(app)).toHaveCount(0);
});

for (const kind of [undefined, 'claude'] as const)
  test(`envelope_leads_to_the_list: ${kind ? 'a chat has its line, no second list' : 'a terminal has no line, so the list opens at its row'}`, async ({ app, core }) => {
    const { set, solo } = await scene(app, core);
    set({ solo: { st: 'idle', kind, mail: [[11]] } });
    await letGo(app);
    await mail(row(app, solo)).click();
    await expect(app.locator(`.tab[data-tab="${solo}"]`)).toHaveAttribute('aria-selected', 'true');
    await expect(listOf(app)).toHaveCount(kind ? 0 : 1);
    await expect(app.locator('.composer .wm-line')).toHaveCount(kind ? 1 : 0);
    // The last message goes: so does the list.
    set({ solo: { st: 'idle', kind } });
    await expect(listOf(app)).toHaveCount(0);
  });

for (const scheme of ['light', 'dark'] as const)
  test(`waiting_terminal_pictures ${scheme} @shots`, async ({ app, core }) => {
    const out = process.env.SHOTS_OUT ?? path.resolve(import.meta.dirname, '../../.scratch/shots-waiting-messages');
    await app.emulateMedia({ colorScheme: scheme });
    const { set, solo } = await scene(app, core);
    set({ solo: { st: 'idle', mail: six } });
    await letGo(app);
    await row(app, solo).click({ button: 'right' });
    await expect(item(app)).toBeVisible();
    await app.screenshot({ path: path.join(out, `${scheme}-terminal-menu.png`) });
    await item(app).click();
    await expect(listOf(app)).toBeVisible();
    await app.waitForTimeout(500);
    await app.screenshot({ path: path.join(out, `${scheme}-terminal-list.png`) });
  });

const catalog = (name: string) => ({ id: `catalog:${name}`, name, colors: parseGhostty(THEMES[name]) });
const MINE = 'background = #20242c\nforeground = #c8ccd4\npalette = 1=#e06c75\npalette = 2=#98c379\npalette = 3=#e5c07b\npalette = 4=#61afef\n';
for (const pick of [LIGHT_PICK, DARK_PICK, catalog('Catppuccin Latte'), catalog('Catppuccin Mocha'), { id: 'imported:Mine', name: 'Mine', colors: parseGhostty(MINE), source: 'https://example.invalid/mine' }])
  test(`envelope_reads: ${pick.name}: its number has 4.5:1 on the row, selected or not`, async ({ app, core }) => {
    await app.addInitScript((p) => localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ themeMode: 'fixed', themeFixed: p })), pick);
    const { set, solo } = await scene(app, core);
    set({ solo: { st: 'idle', mail: [[11]] } });
    for (const selected of [false, true]) {
      if (selected) await row(app, solo).click();
      await letGo(app);
      const [ink, under] = await mail(row(app, solo)).evaluate((e) => {
        const ctx = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true })!;
        const hex = (layers: string[]) => {
          ctx.clearRect(0, 0, 1, 1);
          for (const c of layers) (ctx.fillStyle = c), ctx.fillRect(0, 0, 1, 1);
          return '#' + [...ctx.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => v.toString(16).padStart(2, '0')).join('');
        };
        const under: string[] = [];
        for (let at: Element | null = e; at; at = at.parentElement) under.unshift(getComputedStyle(at).backgroundColor);
        return [hex([getComputedStyle(e).color]), hex(under)];
      });
      expect.soft(contrast(ink, under), `selected ${selected}`).toBeGreaterThanOrEqual(4.5);
    }
  });
