// Permission cards and the composer, unified: a risky Allow is held 0.3 s with the pointer (a tap shakes and says how;
// Enter on the focused button confirms at once), a card only the terminal can answer says so instead of a dead Allow,
// and the composer takes four triggers (@ files, # sessions, / commands and skills, ! bash) with removable context
// chips. Real core and fake agents; the window's socket is proxied where a fake cannot give core data.
import type { Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Session } from '../src/types';
import { addRef, dropRef, MAX_REFS, refsOf, withRefs } from '../src/chat/contextRefs';
import { panelCommand } from '../src/chat/panelCommands';
import { agentsToml, fakeAcp, owner, ownerOk, tomlEntry } from './acp-fakes';
import { fakes, gitRepo, noFront, pending, PERMISSION, proxy, show } from './decision-rows-seed';
import { icon, sidebar } from './d5b';
import { type Core, expect, openWindow, test } from './fixtures';

type Agent = { id: string; cwd: string };
const line = (app: Page, a: Agent) => app.locator(`.q[data-line="${a.id}"]`);
const side = (app: Page) => sidebar(app, 'right');

/** One risky permission in the Decisions widget, no session in front. */
async function riskyCard(app: Page, core: Core, patch?: (d: Record<string, unknown>) => void, risky = true) {
  fakes(core);
  const p = gitRepo(core, 'repo');
  const a = core.agent(p, 'wt-a', 'go-a', true);
  const px = await proxy(app);
  await openWindow(app);
  await noFront(app);
  if (risky) px.risky.add('wt-a');
  if (patch) px.patch((d) => void (d.kind === 'permission' && patch(d as Record<string, unknown>)));
  show(a.cwd, 'go-a', PERMISSION('rm -rf build'));
  await expect(line(app, a)).toBeVisible({ timeout: 8000 });
  await icon(app, 'right', 'Decisions').click();
  const item = side(app).locator('.dc-item').first();
  await expect(item).toBeVisible();
  // A redraw re-files the prompt under a new id: act on the item the core holds now, and has held for 600 ms.
  let [last, since] = ['', 0];
  await expect
    .poll(async () => {
      const shown = (await item.getAttribute('data-item')) ?? '';
      if (shown !== last || !pending(core).some((d) => d.id === shown)) [last, since] = [shown, Date.now()];
      return pending(core).some((d) => d.id === shown) && Date.now() - since >= 600;
    }, { intervals: [150] })
    .toBe(true);
  return { a, px, item };
}

test('hold_allow_short_tap_shakes_and_never_allows: a click on a risky Allow shakes, says hold, and sends nothing', async ({ app, core }) => {
  const { px, item } = await riskyCard(app, core);
  const allow = item.locator('[data-act="allow"]');
  await expect(allow).toHaveText('Hold to allow');
  await allow.click();
  await expect(allow).toHaveClass(/\bshake\b/);
  await expect(item.locator('.dc-hint')).toContainText('Hold 0.3 s to allow');
  await app.waitForTimeout(500);
  expect(px.sent).toHaveLength(0);
});

test('hold_allow_300ms_press_allows: a pointer held 0.3 s sends one confirmed allow', async ({ app, core }) => {
  const { a, px, item } = await riskyCard(app, core);
  const allow = item.locator('[data-act="allow"]');
  await allow.hover();
  await app.mouse.down();
  await expect(allow).toHaveClass(/\bholding\b/);
  await app.waitForTimeout(450);
  await app.mouse.up();
  await expect.poll(() => core.read(a.id)).toContain('answered 1');
  expect(px.sent.map((s) => s.answer)).toEqual([{ type: 'allow_once' }]);
});

test('hold_allow_keyboard_enter_is_instant: Enter on the focused risky Allow confirms with no hold', async ({ app, core }) => {
  const { a, px, item } = await riskyCard(app, core);
  const allow = item.locator('[data-act="allow"]');
  await allow.focus();
  const t0 = Date.now();
  await app.keyboard.press('Enter');
  await expect.poll(() => px.sent.length).toBe(1);
  expect(Date.now() - t0).toBeLessThan(1000);
  await expect.poll(() => core.read(a.id)).toContain('answered 1');
});

test('caution_what_spacing: the risky card reads "Caution What …" with a space between the two marks', async ({ app, core }) => {
  const { item } = await riskyCard(app, core);
  expect(await item.locator('.dc-what').innerText()).toMatch(/^Caution\s+What\s+/);
});

test('terminal_only_card_offers_the_terminal: no dead Allow; its one action opens the session terminal', async ({ app, core }) => {
  const { a, px, item } = await riskyCard(app, core, (d) => (d.terminal_only = true));
  await expect(item.locator('[data-act="allow"]')).toHaveCount(0);
  const term = item.locator('[data-act="terminal"]');
  await expect(term).toHaveText(/^answer in the terminal$/i);
  await term.click();
  await expect(app.locator(`[data-side-pane] .term[data-session="${a.id}"]`)).toBeVisible();
  expect(px.sent).toHaveLength(0);
});

/** One risky permission on the card docked above the session's own composer (the session is in front). */
async function dockedRisky(app: Page, core: Core) {
  fakes(core);
  const p = gitRepo(core, 'repo');
  const a = core.agent(p, 'wt-a', 'go-a', true);
  const px = await proxy(app);
  await openWindow(app);
  px.risky.add('wt-a');
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  show(a.cwd, 'go-a', PERMISSION('rm -rf build'));
  const item = app.locator('.composer .deccard.docked .dc-item').first();
  await expect(item).toBeVisible({ timeout: 8000 });
  let [last, since] = ['', 0];
  await expect
    .poll(async () => {
      const shown = (await item.getAttribute('data-item')) ?? '';
      if (shown !== last || !pending(core).some((d) => d.id === shown)) [last, since] = [shown, Date.now()];
      return pending(core).some((d) => d.id === shown) && Date.now() - since >= 600;
    }, { intervals: [150] })
    .toBe(true);
  return { a, px, item };
}

test('hold_allow_docked_card: on the chat card a short tap shakes and sends nothing; a 0.3 s hold allows', async ({ app, core }) => {
  const { a, px, item } = await dockedRisky(app, core);
  const allow = item.locator('[data-act="allow"]');
  await allow.click();
  await expect(allow).toHaveClass(/\bshake\b/);
  await app.waitForTimeout(500);
  expect(px.sent).toHaveLength(0);
  await allow.hover();
  await app.mouse.down();
  await expect(allow).toHaveClass(/\bholding\b/);
  await app.waitForTimeout(450);
  await app.mouse.up();
  await expect.poll(() => core.read(a.id)).toContain('answered 1');
  expect(px.sent.map((s) => s.answer)).toEqual([{ type: 'allow_once' }]);
});

test('hold_allow_cancelled_by_leave_and_blur: a hold that leaves the button or loses the window sends nothing', async ({ app, core }) => {
  const { px, item } = await riskyCard(app, core);
  const allow = item.locator('[data-act="allow"]');
  await allow.hover();
  await app.mouse.down();
  await expect(allow).toHaveClass(/\bholding\b/);
  await app.mouse.move(0, 0);
  await app.waitForTimeout(500);
  await app.mouse.up();
  expect(px.sent).toHaveLength(0);
  await expect(allow).not.toHaveClass(/\bholding\b/);
  // The window loses focus mid-hold (another app, a dialog): the hold ends, as a release would.
  await allow.hover();
  await app.mouse.down();
  await expect(allow).toHaveClass(/\bholding\b/);
  await app.evaluate(() => window.dispatchEvent(new Event('blur')));
  await expect(allow).not.toHaveClass(/\bholding\b/);
  await app.waitForTimeout(500);
  expect(px.sent).toHaveLength(0);
  await app.mouse.up();
  // The button itself loses focus mid-hold (Tab, a focus steal): the same.
  await allow.hover();
  await app.mouse.down();
  await expect(allow).toHaveClass(/\bholding\b/);
  await allow.evaluate((b) => (b as HTMLElement).blur());
  await expect(allow).not.toHaveClass(/\bholding\b/);
  await app.waitForTimeout(500);
  await app.mouse.up();
  expect(px.sent).toHaveLength(0);
});

test('hold_allow_reduced_motion_shake_clears: with no shake animation the short-tap mark still goes away', async ({ app, core }) => {
  await app.emulateMedia({ reducedMotion: 'reduce' });
  const { px, item } = await riskyCard(app, core);
  const allow = item.locator('[data-act="allow"]');
  await allow.click();
  await expect(allow).toHaveClass(/\bshake\b/);
  await expect(allow).not.toHaveClass(/\bshake\b/, { timeout: 1000 });
  expect(px.sent).toHaveLength(0);
});

test('terminal_only_offers_no_dead_controls: no deny field, 1 and 3 send nothing, and the tree line has no Allow or Deny', async ({ app, core }) => {
  const { a, px, item } = await riskyCard(app, core, (d) => (d.terminal_only = true), false);
  await expect(item.locator('[data-act="terminal"]')).toBeVisible();
  await expect(item.locator('[data-act="allow"], [data-act="deny"]')).toHaveCount(0);
  await expect(item.locator('input.dc-note')).toHaveCount(0);
  await item.locator('[data-act="terminal"]').focus();
  await app.keyboard.press('1');
  await app.keyboard.press('3');
  await expect(line(app, a).locator('[data-act="allow"], [data-act="deny"]')).toHaveCount(0);
  await line(app, a).focus().catch(() => {});
  await app.waitForTimeout(300);
  expect(px.sent).toHaveLength(0);
});

// ---- composer -------------------------------------------------------------------------------------------------------

const put = (dir: string, rel: string, text: string) => {
  fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
  fs.writeFileSync(path.join(dir, rel), text);
};
function project(core: Core, name: string) {
  const p = core.project(name);
  execFileSync('git', ['init', '-q'], { cwd: p });
  put(p, '.claude/commands/ship.md', '# ship\n');
  put(p, '.claude/skills/tdd-lite/SKILL.md', '# tdd-lite\n');
  put(p, 'README.md', '# readme\n');
  put(p, 'src/app.rs', 'fn main() {}\n');
  return p;
}
const claude = (core: Core, p: string, label: string) => core.cli('session', 'start', '--kind', 'claude', '--project', p, '--label', label, '--model', 'never').session as { id: string };
async function spy(app: Page) {
  const sent: { op: string; [k: string]: unknown }[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      if (typeof m === 'string' && JSON.parse(m).request) sent.push(JSON.parse(m).request);
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return sent;
}
const box = (app: Page) => app.locator('.cbox').first();
const ta = (app: Page) => box(app).locator('textarea:not(.hoff-edit)');
const menu = (app: Page) => app.locator('.composer-menu');

test('four_trigger_placeholder: an agent composer names @, #, / and !', async ({ app, core }) => {
  claude(core, project(core, 'ph'), 'ph');
  await openWindow(app);
  await expect(ta(app)).toHaveAttribute('placeholder', 'Ask anything. @ files & apps, # sessions, / commands & skills, ! bash');
});

test('slash_menu_sections_pills_and_symbols: Commands and Skills each have a label, a pill and their own symbol; Tab cycles the pills', async ({ app, core }) => {
  claude(core, project(core, 'sl'), 'sl');
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('/');
  await expect(menu(app).locator('.pills [role="tab"]')).toHaveText(['All', 'Commands', 'Skills']);
  await expect(menu(app).locator('.sec')).toHaveText(['Commands', 'Skills']);
  await expect(menu(app).getByRole('option', { name: /^\/ship/ }).locator('.sym-cmd')).toHaveCount(1);
  await expect(menu(app).getByRole('option', { name: /^\/tdd-lite/ }).locator('.sym-skill')).toHaveCount(1);
  await ta(app).press('Tab');
  await expect(menu(app).locator('.pills [aria-selected="true"]')).toHaveText('Commands');
  await expect(menu(app).getByRole('option', { name: /^\/tdd-lite/ })).toHaveCount(0);
  await ta(app).press('Tab');
  await expect(menu(app).locator('.pills [aria-selected="true"]')).toHaveText('Skills');
  await expect(menu(app).getByRole('option', { name: /^\/ship/ })).toHaveCount(0);
  await expect(menu(app).getByRole('option', { name: /^\/tdd-lite/ })).toBeVisible();
});

test('at_pick_makes_a_removable_chip: the file becomes a chip with its file icon, the send carries it, × drops it', async ({ app, core }) => {
  claude(core, project(core, 'at'), 'at');
  const sent = await spy(app);
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('look @READ');
  await menu(app).getByRole('option', { name: 'README.md' }).click();
  const chip = box(app).locator('.cchip[data-ref="file:README.md"]');
  await expect(chip).toBeVisible();
  await expect(chip.locator('svg.fi')).toHaveCount(1);
  await expect(ta(app)).toHaveValue('look ');
  await ta(app).pressSequentially('@src/');
  await menu(app).getByRole('option', { name: 'src/app.rs' }).click();
  await box(app).locator('.cchip[data-ref="file:src/app.rs"] button').click();
  await expect(box(app).locator('.cchip')).toHaveCount(1);
  await ta(app).pressSequentially('please');
  await ta(app).press('Enter');
  await expect.poll(() => sent.find((r) => r.op === 'send_text')?.text as string | undefined).toContain('@README.md');
  expect(sent.find((r) => r.op === 'send_text')?.text).not.toContain('src/app.rs');
  await expect(box(app).locator('.cchip')).toHaveCount(0);
});

test('hash_attaches_a_session_and_cmd_enter_opens_it: # lists sessions; Enter makes a chip, ⌘↵ opens the tab', async ({ app, core }) => {
  const p = project(core, 'hs');
  claude(core, p, 'alpha');
  const other = claude(core, p, 'review-bot');
  await openWindow(app);
  await app.locator(`.tab`).filter({ hasText: 'alpha' }).first().click();
  await ta(app).click();
  await ta(app).pressSequentially('#rev');
  await expect(menu(app).locator('.sec')).toHaveText(['Sessions']);
  await expect(menu(app).getByRole('option', { name: /review-bot/ })).toBeVisible();
  await ta(app).press('Enter');
  await expect(box(app).locator(`.cchip[data-ref="session:${other.id}"]`)).toContainText('review-bot');
  await expect(ta(app)).toHaveValue('');
  await ta(app).pressSequentially('#rev');
  await ta(app).press('Meta+Enter');
  await expect(app.locator(`.tab[data-tab="${other.id}"][aria-selected="true"]`)).toBeVisible();
});

test('hash_never_hijacks_headings: "# " and Esc close the session menu', async ({ app, core }) => {
  claude(core, project(core, 'hd'), 'hd');
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('#');
  await expect(menu(app)).toBeVisible();
  await ta(app).pressSequentially(' Title');
  await expect(menu(app)).toHaveCount(0);
});

test('bang_bash_mode: a leading ! turns on bash mode with its pill and placeholder; Backspace on empty leaves it', async ({ app, core }) => {
  claude(core, project(core, 'bg'), 'bg');
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('!');
  await expect(box(app)).toHaveAttribute('data-shell', '');
  await expect(box(app).locator('.bashpill')).toHaveText('bash');
  await expect(ta(app)).toHaveValue('');
  await expect(ta(app)).toHaveAttribute('placeholder', 'Enter a shell command');
  await ta(app).pressSequentially('ls');
  await ta(app).press('Backspace');
  await ta(app).press('Backspace');
  await expect(box(app)).toHaveAttribute('data-shell', '');
  await ta(app).press('Backspace');
  await expect(box(app)).not.toHaveAttribute('data-shell', '');
  await expect(ta(app)).toHaveAttribute('placeholder', /^Ask anything/);
});

test('bang_bash_mode_sends_the_bang: a bash-mode send reaches the agent as "!command"', async ({ app, core }) => {
  claude(core, project(core, 'bs'), 'bs');
  const sent = await spy(app);
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('!pwd');
  await ta(app).press('Enter');
  await expect.poll(() => sent.find((r) => r.op === 'send_text')?.text as string | undefined).toMatch(/!pwd/);
  await expect(box(app)).not.toHaveAttribute('data-shell', '');
});

test('panel_command_opens_the_terminal: a sent /config opens the session terminal in the side slot', async ({ app, core }) => {
  const s = claude(core, project(core, 'pc'), 'pc');
  await openWindow(app);
  await ta(app).click();
  await ta(app).fill('/config');
  await ta(app).press('Escape');
  await ta(app).press('Enter');
  await expect(app.locator(`[data-side-pane] .term[data-session="${s.id}"]`)).toBeVisible();
});

test('acp_composer_menu: an ACP session gets the @ and # menus; no / menu it cannot run', async ({ app, core }) => {
  const cmd = fakeAcp(core, 'talker', 'talker 1.0');
  fs.writeFileSync(agentsToml(core), tomlEntry('talker', cmd));
  ownerOk(core, { op: 'acp_agent_grant', name: 'talker', hash: ownerOk(core, { op: 'acp_agent_status', name: 'talker' }).view.hash });
  const p = project(core, 'acp');
  const id = owner(core, { op: 'start', session: { kind: 'acp', project: p, args: ['talker'], model: null, effort: null, resume: null } }).Ok!.session.id as string;
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as Session[]).find((s) => s.id === id)?.state).toBe('running');
  await app.goto('/');
  await app.locator(`.tab[data-tab="${id}"]`).click();
  await expect(box(app).getByRole('button', { name: 'Mention a file' })).toBeVisible();
  await expect(box(app).getByRole('button', { name: 'Commands and skills' })).toHaveCount(0);
  await ta(app).click();
  await ta(app).pressSequentially('@READ');
  await expect(menu(app).getByRole('option', { name: 'README.md' })).toBeVisible();
});

/** Picks README.md from the @ menu: the box is empty, one file chip waits. */
async function chipOnly(app: Page) {
  await ta(app).click();
  await ta(app).pressSequentially('@READ');
  await menu(app).getByRole('option', { name: 'README.md' }).click();
  await expect(box(app).locator('.cchip[data-ref="file:README.md"]')).toBeVisible();
  await expect(ta(app)).toHaveValue('');
}

test('chip_only_send_button: a box with only a context chip enables Send, and the click sends the chip', async ({ app, core }) => {
  claude(core, project(core, 'co'), 'co');
  const sent = await spy(app);
  await openWindow(app);
  await chipOnly(app);
  const send = box(app).getByRole('button', { name: 'Send', exact: true });
  await expect(send).toBeEnabled();
  await send.click();
  await expect.poll(() => sent.find((r) => r.op === 'send_text')?.text as string | undefined).toContain('@README.md');
  await expect(box(app).locator('.cchip')).toHaveCount(0);
});

test('steer_now_carries_chips: Ctrl+Enter sends the chips with the words, never drops them', async ({ app, core }) => {
  claude(core, project(core, 'sn'), 'sn');
  const sent = await spy(app);
  await openWindow(app);
  await chipOnly(app);
  await ta(app).press('Control+Enter');
  await expect.poll(() => sent.find((r) => r.op === 'steer_now')?.text as string | undefined).toContain('@README.md');
});

test('background_send_carries_chips: Cmd+Enter starts the new session with the chips in its prompt', async ({ app, core }) => {
  claude(core, project(core, 'bk'), 'bk');
  const sent = await spy(app);
  await openWindow(app);
  await chipOnly(app);
  await ta(app).pressSequentially('read this');
  await ta(app).press('Meta+Enter');
  await expect.poll(() => sent.find((r) => r.op === 'agent_prompt')?.text as string | undefined, { timeout: 15_000 }).toBe('read this @README.md');
  await expect(box(app).locator('.cchip')).toHaveCount(0);
});

test('filter_pill_falls_back_to_all: narrowing the query past the chosen pill shows the matches, not "No match"', async ({ app, core }) => {
  claude(core, project(core, 'fp'), 'fp');
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('/');
  await expect(menu(app).locator('.pills [role="tab"]')).toHaveText(['All', 'Commands', 'Skills']);
  await ta(app).press('Tab');
  await ta(app).press('Tab');
  await expect(menu(app).locator('.pills [aria-selected="true"]')).toHaveText('Skills');
  await ta(app).pressSequentially('shi');
  await expect(menu(app).getByRole('option', { name: /^\/ship/ })).toBeVisible();
  await expect(menu(app).locator('.none')).toHaveCount(0);
});

test('stash_menu_scrolls: many saved drafts scroll inside the menu, which stays within its height', async ({ app, core }) => {
  claude(core, project(core, 'st'), 'st');
  await openWindow(app);
  for (let i = 0; i < 12; i++) {
    await ta(app).fill(`draft number ${i}`);
    await box(app).getByRole('button', { name: 'Save this draft for later' }).click();
    await expect(ta(app)).toHaveValue('');
  }
  await box(app).getByRole('button', { name: /^Saved drafts/ }).click();
  const m = menu(app);
  await expect(m.locator('.apply')).toHaveCount(12);
  const fit = await m.evaluate((e) => ({ overflow: getComputedStyle(e).overflowY, h: e.clientHeight, sh: e.scrollHeight }));
  expect(fit.overflow).toBe('auto');
  expect(fit.h).toBeLessThanOrEqual(280);
  expect(fit.sh).toBeGreaterThan(fit.h);
});

test('bang_paste_is_text: a pasted "!important" stays text, and typing after it does not turn on bash mode', async ({ app, core }) => {
  claude(core, project(core, 'bp'), 'bp');
  await openWindow(app);
  await ta(app).click();
  await ta(app).evaluate((el) => {
    const t = el as HTMLTextAreaElement;
    t.value = '!important';
    t.setSelectionRange(10, 10);
    t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertFromPaste' }));
  });
  await expect(box(app)).not.toHaveAttribute('data-shell', '');
  await expect(ta(app)).toHaveValue('!important');
  await ta(app).pressSequentially(' note');
  await expect(box(app)).not.toHaveAttribute('data-shell', '');
  await expect(ta(app)).toHaveValue('!important note');
});

test('bang_mode_edges: the / and @ buttons do nothing in bash mode; a stash keeps the "!" and leaves bash mode', async ({ app, core }) => {
  claude(core, project(core, 'be'), 'be');
  await openWindow(app);
  await ta(app).click();
  await ta(app).pressSequentially('!ls');
  await expect(box(app)).toHaveAttribute('data-shell', '');
  await box(app).getByRole('button', { name: 'Commands and skills' }).click();
  await box(app).getByRole('button', { name: 'Mention a file' }).click();
  await expect(ta(app)).toHaveValue('ls');
  await expect(menu(app)).toHaveCount(0);
  await box(app).getByRole('button', { name: 'Save this draft for later' }).click();
  await expect(box(app)).not.toHaveAttribute('data-shell', '');
  await box(app).getByRole('button', { name: /^Saved drafts/ }).click();
  await expect(menu(app).locator('.apply')).toContainText('!ls');
  await menu(app).locator('.apply').click();
  await expect(box(app)).toHaveAttribute('data-shell', '');
  await expect(ta(app)).toHaveValue('ls');
});

test('context_refs_store: a path with a space is quoted, a full list takes no more, and an emptied list is dropped', () => {
  expect(withRefs('look', [{ kind: 'file', path: 'My Folder/a.md' }, { kind: 'file', path: 'src/b.rs' }])).toBe('look @"My Folder/a.md" @src/b.rs');
  for (let i = 0; i < MAX_REFS + 5; i++) addRef('cap', { kind: 'file', path: `f${i}.md` });
  expect(refsOf('cap')).toHaveLength(MAX_REFS);
  addRef('one', { kind: 'file', path: 'a.md' });
  const before = refsOf('one');
  dropRef('one', 'file:a.md');
  expect(refsOf('one')).toHaveLength(0);
  expect(refsOf('one')).not.toBe(before);
  // The empty list is the shared constant, not a stored entry: a later session's id never finds a leftover.
  expect(refsOf('one')).toBe(refsOf('never-used'));
});

test('panel_command_reads_the_whole_message: "/model" with a file chip is no bare panel command', () => {
  expect(panelCommand('claude', '/model')).toBe(true);
  expect(panelCommand('claude', withRefs('/model', [{ kind: 'file', path: 'README.md' }]))).toBe(false);
});

test('panel_command_with_a_chip_stays_in_chat: "/model" sent with a file chip does not open the terminal', async ({ app, core }) => {
  const s = claude(core, project(core, 'pm'), 'pm');
  const sent = await spy(app);
  await openWindow(app);
  await chipOnly(app);
  await ta(app).fill('/model');
  await ta(app).press('Escape');
  await ta(app).press('Enter');
  await expect.poll(() => sent.find((r) => r.op === 'send_text')?.text as string | undefined).toBe('/model @README.md');
  await app.waitForTimeout(500);
  await expect(app.locator(`[data-side-pane] .term[data-session="${s.id}"]`)).toHaveCount(0);
});
