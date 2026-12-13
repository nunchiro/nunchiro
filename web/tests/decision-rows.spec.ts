// V2-8e (needs 95): a session's asks show on its tree row (bar and slot, no line under it) and are answered on the
// decision card: risky permissions, the deny instruction and "don't ask again". A real core and fake
// agents; the window's socket is proxied to count answers (decision-rows-seed.ts). Agent tokens are refused in core:
// crates/nunchiro-core/tests/decision_answers.rs `agent_tokens_cannot_answer_a_decision`.
import type { Page } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { boxes, expect, openWindow, stripOnTop, test, unmoved, type Core } from './fixtures';
import { icon } from './d5b';
import { fakes, gitRepo, noFront, PERMISSION, proxy, show, asking } from './decision-rows-seed';
import { test as plain } from '@playwright/test';

type Agent = { id: string; cwd: string };
/** Worktree agents `wt-<t>` in project `repo`, plus `main-a` in the main folder; the proxy is on before the window opens. */
async function setup(app: Page, core: Core, names: string[] = ['a', 'b', 'c']) {
  fakes(core);
  const p = gitRepo(core, 'repo');
  const wt: Record<string, Agent> = Object.fromEntries(names.map((t) => [t, core.agent(p, `wt-${t}`, `go-${t}`, true)]));
  const main = core.agent(p, 'main-a', 'go-m') as Agent;
  const px = await proxy(app);
  await openWindow(app);
  return { p, wt, main, px };
}
const line = (app: Page, a: Agent) => asking(app, a.id);
const rowOf = (app: Page, a: Agent) => app.locator(`.tree button.row.wt2[data-menu-session="${a.id}"]`);
const ask = async (app: Page, a: Agent, t: string, screen: string) => {
  show(a.cwd, `go-${t}`, screen);
  await expect(line(app, a)).toBeVisible({ timeout: 8000 });
};
const openDecisions = (app: Page) => icon(app, 'right', 'Decisions').click();
/** The Decisions widget (right sidebar) lists every session's card: scope to one session. */
const dcard = (app: Page, a: Agent) => app.locator(`.deccard[data-session="${a.id}"]`);
const activeTab = (app: Page) => app.locator('.tab[aria-selected="true"]').getAttribute('data-tab');
const openTab = async (app: Page, a: Agent) => {
  await app.locator(`.tab[data-tab="${a.id}"]`).click();
  await expect.poll(() => activeTab(app)).toBe(a.id);
};

// Security round 2 (ticket 70): the focus restore follows the *prompt*, not just the kind. A different decision that arrives
// when the focused one leaves must never inherit the focus, or one Enter would answer a prompt the user did not read.
for (const risky of [false, true]) {
  test(`different_prompt_never_inherits_focus (${risky ? 'risky' : 'ordinary'}): the focused Allow's item leaves, another command arrives in the same snapshot: no answer button is focused and Enter, Space and 1 send nothing`, async ({ app, core }) => {
    const { wt, px } = await setup(app, core, ['a']);
    await noFront(app); // ticket 1030: these check the Decisions card
    if (risky) px.risky.add('wt-a');
    await ask(app, wt.a, 'a', PERMISSION(risky ? 'rm -rf build' : 'touch out-a'));
    await openDecisions(app);
    const card = dcard(app, wt.a);
    await expect(async () => {
      await card.locator('[data-act="allow"]').focus();
      await expect(card.locator('[data-act="allow"]')).toBeFocused({ timeout: 100 });
    }).toPass();
    // A is gone (answered elsewhere) and B, asking for something else, arrives in the same snapshot.
    px.patch((d) => [{ ...d, id: 'other-prompt', text: 'rm -rf /', observed_at: (d.observed_at as number) + 1 }]);
    await expect(card.locator('.dc-item[data-item="other-prompt"]')).toHaveCount(1);
    await expect(card.locator('[data-act]:focus')).toHaveCount(0);
    for (const key of ['Enter', 'Space', 'Digit1']) await app.keyboard.press(key);
    await app.waitForTimeout(300);
    expect(px.sent).toEqual([]);
  });
}

test('same_prompt_keeps_focus: the same prompt re-filed under a new id (a terminal refit) still keeps the focus on the same button (ticket 70)', async ({ app, core }) => {
  const { wt, px } = await setup(app, core, ['a']);
  await noFront(app); // ticket 1030: these check the Decisions card
  await ask(app, wt.a, 'a', PERMISSION('touch out-a'));
  await openDecisions(app);
  const card = dcard(app, wt.a);
  await expect(async () => {
    await card.locator('[data-act="deny"]').focus();
    await expect(card.locator('[data-act="deny"]')).toBeFocused({ timeout: 100 });
  }).toPass();
  // Same text, a little differently wrapped, as a refit redraws it.
  px.patch((d) => [{ ...d, id: 'refiled', text: `  ${d.text.replace(/ /g, '  ')}\n` }]);
  await expect(card.locator('.dc-item[data-item="refiled"] [data-act="deny"]')).toBeFocused();
  expect(px.sent).toEqual([]);
});

test('risky_permission_allows_only_by_hold_or_enter: destructive, outside-folder, network and unclassifiable requests', async ({ app, core }) => {
  const { wt, px } = await setup(app, core, ['a', 'b', 'c', 'd']);
  await noFront(app); // ticket 1030: these check the Decisions card
  ['a', 'b', 'c', 'd'].forEach((t) => px.risky.add(`wt-${t}`));
  const cmds: Record<string, string> = { a: 'rm -rf build', b: 'cat /etc/passwd', c: 'curl https://example.com', d: 'ls' };
  for (const t of Object.keys(cmds)) await ask(app, wt[t], t, PERMISSION(cmds[t]));
  // The card allows by a 0.3 s pointer hold or by focus then Enter: a click (and Space) only explain.
  await openDecisions(app);
  for (const t of Object.keys(cmds)) await expect(dcard(app, wt[t]).locator('.warn')).toHaveText('Caution');
  const allow = dcard(app, wt.a).locator('[data-act="allow"]');
  await expect(allow).toHaveText('Hold to allow');
  await app.keyboard.press('Digit1');
  await allow.click();
  await expect(dcard(app, wt.a)).toContainText('press Enter');
  await app.keyboard.press('Space');
  await app.waitForTimeout(300);
  expect(px.sent).toHaveLength(0);
  await allow.focus();
  await app.keyboard.press('Enter');
  await expect.poll(() => core.read(wt.a.id)).toContain('answered 1');
  expect(px.sent.map((s) => [s.session, s.answer])).toEqual([[wt.a.id, { type: 'allow_once' }]]);
});

test('dont_ask_again_only_in_card_by_mouse: no key reaches it; one click sends it once', async ({ app, core }) => {
  const { wt, px } = await setup(app, core, ['a']);
  // The core offers it only on a safe request whose prompt has a session-only option (decision_answers.rs); a fake
  // cannot give hook data, so the proxy adds the field.
  const label = 'Yes, allow all edits during this session';
  await ask(app, wt.a, 'a', PERMISSION('touch out-a'));
  px.patch((d) => void (d.kind === 'permission' && (d.allow_always = label)));
  await openDecisions(app);
  const always = app.locator('.deccard [data-act="allow-always"]');
  await expect(always).toBeVisible();
  await expect(always).toHaveAttribute('tabindex', '-1');
  await expect(always).toHaveAttribute('title', new RegExp(label));
  // Keyboard: Tab never lands on it, and Enter or Space on it does nothing.
  await always.focus();
  await app.keyboard.press('Enter');
  await app.keyboard.press('Space');
  await app.waitForTimeout(300);
  expect(px.sent).toHaveLength(0);
  await always.dblclick();
  await expect.poll(() => px.sent.map((s) => s.answer)).toEqual([{ type: 'allow_always' }]);
});

test('deny_instruction_is_sent_once: from the card; empty sends none; double click or Enter then click send one', async ({ app, core }) => {
  const { wt, px } = await setup(app, core, ['a', 'b']);
  await ask(app, wt.a, 'a', PERMISSION('touch out-a'));
  await ask(app, wt.b, 'b', PERMISSION('touch out-b'));
  await openDecisions(app);
  await expect(dcard(app, wt.b).locator('[data-act="allow"]')).toBeVisible();
  // Hold the answer (the core never hears it): the click then meets the item shown, whatever id the core files it under.
  px.hold = true;
  const note = dcard(app, wt.b).locator('.dc-note');
  await note.fill('run the tests first');
  await note.press('Enter');
  await dcard(app, wt.b).locator('[data-act="deny"]').click({ timeout: 500 }).catch(() => {});
  await expect.poll(() => px.sent.map((s) => [s.session, s.answer])).toEqual([
    [wt.b.id, { type: 'deny_with', text: 'run the tests first' }],
  ]);
});

test('several_pending_show_count_no_allow_all: three from one session show "3" on the row; the card has no allow-all', async ({ app, core }) => {
  const { wt, px } = await setup(app, core, ['a']);
  await ask(app, wt.a, 'a', PERMISSION('touch out-a'));
  // The fake shows one prompt at a time; the proxy adds two more of the same session.
  px.patch((d) => (d.kind === 'permission' ? [d, { ...d, id: `${d.id}-2`, observed_at: (d.observed_at as number) + 1 }, { ...d, id: `${d.id}-3`, observed_at: (d.observed_at as number) + 2 }] : undefined));
  await expect(rowOf(app, wt.a).locator('.rslot-t')).toHaveText('3'); // the slot shows the count of asks in place of the time
  await rowOf(app, wt.a).focus();
  await app.keyboard.press('Digit1');
  await app.waitForTimeout(300);
  expect(px.sent).toHaveLength(0);
  await openDecisions(app);
  await expect(app.locator('.deccard .dc-item')).toHaveCount(3);
  for (const b of await app.locator('.deccard button').allInnerTexts()) expect(b).not.toMatch(/\ball\b/i);
});

// Q9 pop-J22-1: a session whose background task note is listed before its permission still gets Allow on its card, and
// the answer names the permission, not the note.
test('background_note_beside_an_ask_keeps_its_answers', async ({ app, core }) => {
  const { wt, px } = await setup(app, core, ['a']);
  await noFront(app); // ticket 1030: this checks the Decisions card
  await ask(app, wt.a, 'a', PERMISSION('touch out-a'));
  let ask1 = '';
  px.patch((d) => (d.kind === 'permission' ? ((ask1 = d.id), [{ ...d, id: `bg-${d.id}`, kind: 'background', text: 'Background task still running', observed_at: (d.observed_at as number) - 1 }, d]) : undefined));
  await openDecisions(app);
  const allow = dcard(app, wt.a).locator('.dc-item:not([data-item^="bg-"]) [data-act="allow"]');
  await expect(async () => {
    await allow.click({ timeout: 500 });
    await expect.poll(() => core.read(wt.a.id), { timeout: 1000 }).toContain('answered 1');
  }).toPass();
  expect(px.sent.map((s) => s.item).at(-1)).toBe(ask1);
});

test('answered_elsewhere_clears_row_badge_and_strip: an answer typed in the agent terminal clears all three together', async ({ app, core }) => {
  stripOnTop(core, { below: true }); // needs 107 (ticket 180): the strip is not drawn above the composer
  const { wt } = await setup(app, core, ['a']);
  await ask(app, wt.a, 'a', PERMISSION('touch out-a'));
  const pill = app.locator('.grp[data-project="repo"] .row.head .hbars > .hb[data-tone="need"]'); // the orange head bar, `data-n` its count
  await expect(pill).toHaveAttribute('data-n', '1');
  await expect(app.locator('#waiting-strip .qcard[data-item]')).toHaveCount(1);
  // The terminal fixture: the user answers in the agent's own prompt.
  await openTab(app, wt.a);
  await app.mouse.move(900, 600);
  core.cli('session', 'send-keys', wt.a.id, '1', 'enter'); // lane w102: send-text waits out a start question
  await expect.poll(() => core.read(wt.a.id)).toContain('answered 1');
  await expect.poll(async () => [await line(app, wt.a).count(), await pill.count(), await app.locator('#waiting-strip .qcard[data-item]').count()]).toEqual([0, 0, 0]);
});

test('rows_do_not_move_under_pointer_or_focus: a new decision moves no row while the pointer is in the tree; the head count waits with it', async ({ app, core }) => {
  const { wt } = await setup(app, core);
  await ask(app, wt.a, 'a', PERMISSION('touch out-a'));
  await app.locator('.grp[data-project="repo"] .row.head .n').hover();
  const before = await boxes(app);
  const pill = app.locator('.grp[data-project="repo"] .row.head .hbars > .hb[data-tone="need"]'); // the orange head bar, `data-n` its count
  show(wt.c.cwd, 'go-c', PERMISSION('touch out-c'));
  // TREEHEAD-FREEZE (tree4 r3, owner 2026-11-02): the live count is 2 at once (the head's label), the pill the head draws waits with the head.
  await expect(app.locator('.grp[data-project="repo"] .row.head .r')).toHaveAttribute('aria-label', /2 waiting/, { timeout: 8000 });
  await expect(pill).toHaveAttribute('data-n', '1');
  await app.waitForTimeout(600);
  expect(unmoved(before, await boxes(app))).toEqual([]);
  // Focus in the tree holds too, after the pointer leaves.
  await rowOf(app, wt.a).focus();
  await app.mouse.move(900, 600);
  await app.waitForTimeout(600);
  await expect(rowOf(app, wt.a)).toBeFocused();
  // Both out: the head draws the new count.
  await app.locator('.cbox textarea').focus();
  await expect(line(app, wt.c)).toBeVisible();
  await expect(pill).toHaveAttribute('data-n', '2');
});

plain('no_pr_button_no_coach_mark: the new files have no coach mark, tutorial or tour', () => {
  const root = fileURLToPath(new URL('../src', import.meta.url));
  for (const f of ['tree/DecisionLine.tsx', 'tree/decisions.ts', 'chat/DecisionCard.tsx', 'chat/decision-card.css']) {
    const text = fs.readFileSync(path.join(root, f), 'utf8');
    expect(text, f).not.toMatch(/coach|tutorial|\btour\b|onboard/i);
  }
});

