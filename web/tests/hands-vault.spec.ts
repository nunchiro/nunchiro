// Saved sign-ins on screen: the fill card, the lock button and the held paste in the message box, the code button while
// the owner has the app, and the list in Settings. The rules are Rust tests (nunchiro-safety/src/secret.rs,
// nunchiro-core/src/sessions/tests/hands_fill_tests.rs) and the helper's self-test; here the core's replies are put on
// the socket.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import { looksSecret } from '../src/hands/secret';
import { openWindow } from './fixtures';
import { expect, openChat, test } from './fixtures/chat/harness';
import { goPage } from './settings-nav';
import { openSettings } from './settings-modal';

type Request = { op: string; [k: string]: unknown };
type Frame = { id: number; request?: Request };
type Snapshot = { owner_decisions?: object[]; asks?: object[] };

const APP = 'com.tinyspeck.slackmacgap';
const PLACE = {
  app_name: 'Slack', bundle_id: APP, team_id: 'BQR82RBBHL', signer: 'Slack Technologies, Inc.',
  web: { state: 'ok', site: { origin: 'https://login.example.co.uk', before: 'login.', domain: 'example.co.uk' } },
};
const item = (id: string, more: object = {}) => ({ id, label: `Work ${id}`, app_bundle_id: APP, team_id: 'BQR82RBBHL', origin: 'https://login.example.co.uk', has_password: true, has_totp: false, created_at_ms: 1, ...more });
const fillCard = (session: string, more: object = {}) => ({
  id: 'hf1', session_id: session, scope: 'owner', kind: 'owner', text: 'put a saved password in Slack', choices: [], sources: [], observed_at: Date.now(), actionable: true,
  owner: { type: 'hands_fill', space: session, kind: 'password', place: PLACE, field: 'Password', state: 'st1', note: 'I need the workspace.', ...more },
});
const signInCard = (session: string) => ({
  id: 'hs1', session_id: session, scope: 'owner', kind: 'owner', text: 'sign in to Slack by hand', choices: [], sources: [], observed_at: Date.now(), actionable: true,
  owner: { type: 'hands_handoff', space: session, kind: 'sign_in', place: PLACE },
});

type Sessions = { sessions?: { id: string; parent?: string; side_parent?: string }[] };

/** Changes every snapshot with `patch`, and answers the Hands requests with `reply` (undefined: the core answers). */
async function wire(page: Page, patch: (s: Snapshot & Sessions) => void, reply: (r: Request) => object | undefined, hold?: (r: Request) => Promise<void> | undefined) {
  const sent: Request[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? (JSON.parse(m) as Frame) : null;
      const response = f?.request && reply(f.request);
      if (!response) return server.send(m);
      sent.push(f.request!);
      void Promise.resolve(hold?.(f.request!)).then(() => ws.send(JSON.stringify({ id: f.id, response })));
    });
    server.onMessage((m) => {
      if (typeof m !== 'string' || !m.includes('"event":"snapshot"')) return ws.send(m);
      const msg = JSON.parse(m) as Snapshot & Sessions;
      patch(msg);
      ws.send(JSON.stringify(msg));
    });
  });
  return sent;
}

/** A core with a vault, and a window of Nunchiro Hands that the test closes with `sheet`. */
function vault(items: object[] = []) {
  const now = { items, sheet: { state: 'open' } as { state: string; item?: object }, control: false, fail: '', list: '', drop: '' };
  const reply = (r: Request) => {
    const place = { Ok: { type: 'hands_sign_in_place', place: PLACE, moved: false, in_control: now.control } };
    if (r.op === 'hands_vault_list' && now.list) return { Err: now.list };
    if (r.op === 'hands_vault_list') return now.fail && !r.card_id ? { Err: now.fail } : { Ok: { type: 'hands_vault_list', items: now.items } };
    if (r.op === 'hands_secret_sheet' || r.op === 'hands_secret_sheet_state') return { Ok: { type: 'hands_secret_sheet', sheet: 'sh1', ...now.sheet } };
    if (now.drop && /^hands_vault_(remove|wipe)$/.test(r.op)) return { Err: now.drop };
    if (r.op === 'hands_vault_remove') return (now.items = now.items.filter((i) => (i as { id: string }).id !== r.id)), { Ok: { type: 'hands_ack' } };
    if (r.op === 'hands_vault_wipe') return (now.items = []), { Ok: { type: 'hands_ack' } };
    if (r.op === 'hands_fill_allow' || r.op === 'hands_code_panel') return now.fail ? { Err: now.fail } : { Ok: { type: 'hands_ack' } };
    if (r.op === 'hands_takeover') return (now.control = true), place;
    if (r.op === 'hands_sign_in_place') return place;
    return r.op === 'answer' ? { Ok: 'Ack' } : undefined;
  };
  return { now, reply };
}
const ops = (sent: Request[], op: string) => sent.filter((r) => r.op === op);
const dock = (page: Page) => page.locator('.composer > .dock [data-hands-fill]');
const box = (page: Page) => page.locator('.composer:not([data-pinned]) textarea:not(.hoff-edit)');

/** A real paste event with `text`, as the box gets it from ⌘V; the box takes it only when nothing stopped the event. */
const paste = (page: Page, text: string) => pasteIn(box(page), text);
const pasteIn = (box: Locator, text: string) =>
  box.evaluate((el: HTMLTextAreaElement, text) => {
    const data = new DataTransfer();
    data.setData('text/plain', text);
    el.focus();
    const go = el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
    if (go) document.execCommand('insertText', false, text);
  }, text);

test('looks_secret_holds_one_word_and_lets_addresses_and_sentences_through', () => {
  const held = ['hunter2!', 'correct-horse-battery', '123456', '123 456', 'otpauth://totp/x?secret=ABC', 'https://me:user@example.com', ' Tr0ub4dor&3\n', 'p4ss@/word.1'];
  // The key of a code, as a page shows it, and a password with an at sign that no mail server has.
  held.push('OTPAUTH://totp/My App?secret=ABC', 'JBSW Y3DP EHPK 3PXP', 'jbsw-y3dp-ehpk-3pxp', 'jbsw y3dp ehpk 3pxp 2q', 'GEZDGNBV GY3TQOJQ', 'JBSWY3 DPEHPK3PXP ==', 'p4ss@w!rd.com', 'me@under_score.com', 'p4ss@w,rd.com');
  const free = ['', 'abc', 'fix the login page', 'https://login.example.co.uk/path?q=1', 'user@example.com', 'please open the settings page', 'JBSW Y3DP', 'call me on monday about this'];
  expect({ held: held.filter((s) => !looksSecret(s)), free: free.filter(looksSecret) }).toEqual({ held: [], free: [] });
});

test('the_owner_picks_one_of_two_sign_ins_and_the_card_sends_only_its_id', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = vault([item('a'), item('b', { once: true }), item('c', { has_password: false, has_totp: true })]);
  const sent = await wire(page, (m) => (m.owner_decisions = [fillCard(s.id)]), core.reply);
  await openChat(page, s.id);
  const card = dock(page);
  await expect(card).toHaveAccessibleName('Release Bot asks for your password in Slack');
  await expect(card.locator('.vp-site')).toHaveText('https://login.example.co.uk');
  await expect(card).toContainText('Field: Password');
  await expect(card.locator('.hl-bot')).toHaveText('Agent says: I need the workspace.');
  await expect(card.getByRole('radio')).toHaveCount(2); // the one with only a code key cannot fill a password
  await expect(card.locator('[data-vault-item="b"]')).toContainText('used once, then gone');
  const fill = card.getByRole('button', { name: 'Fill password' });
  await expect(fill).toBeDisabled(); // two match, so the owner picks
  await card.getByRole('radio', { name: 'Work b' }).check();
  await fill.click();
  await expect(card).toContainText('Your Mac may ask for Touch ID.');
  expect(ops(sent, 'hands_vault_list')[0]).toEqual({ op: 'hands_vault_list', card_id: 'hf1' });
  expect(ops(sent, 'hands_fill_allow')).toEqual([{ op: 'hands_fill_allow', card_id: 'hf1', item: 'b' }]);
});

test('a_code_field_that_shows_its_text_needs_its_own_click', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = vault([item('a', { has_totp: true })]);
  core.now.fail = 'hands_vault_locked: owner_declined: nobody confirmed it';
  const sent = await wire(page, (m) => (m.owner_decisions = [fillCard(s.id, { kind: 'code', field: 'Code', plain: true })]), core.reply);
  await openChat(page, s.id);
  const card = dock(page);
  await expect(card).toHaveAccessibleName('Release Bot asks for a one-time code in Slack');
  await expect(card).toContainText('This field shows its text. Nunchiro puts the code in only when you click');
  expect(ops(sent, 'hands_fill_allow')).toEqual([]);
  await card.getByRole('button', { name: 'Put the code here' }).click();
  await expect(card.locator('.dc-hint.err')).toContainText('Nobody confirmed it with Touch ID');
  await expect(card.getByRole('button', { name: 'Put the code here' })).toBeEnabled(); // the card stays for another try
  await card.getByRole('button', { name: 'Not now' }).click();
  await expect.poll(() => ops(sent, 'answer')).toMatchObject([{ item: 'hf1', answer: { type: 'deny' } }]);
});

test('a_card_without_a_saved_sign_in_opens_the_window_and_picks_what_was_saved', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = vault();
  const sent = await wire(page, (m) => (m.owner_decisions = [fillCard(s.id)]), core.reply);
  await openChat(page, s.id);
  const card = dock(page);
  await expect(card).toContainText('No password is saved for this place in Slack.');
  await expect(card.getByRole('button', { name: 'Fill password' })).toHaveCount(0);
  await card.getByRole('button', { name: 'Add sign-in' }).click();
  await expect.poll(() => ops(sent, 'hands_secret_sheet')).toEqual([{ op: 'hands_secret_sheet', session_id: s.id, bundle_id: APP }]);
  core.now.items = [item('a'), item('n')];
  core.now.sheet = { state: 'saved', item: item('n') };
  await expect(card.getByRole('radio', { name: 'Work n' })).toBeChecked();
  await card.getByRole('button', { name: 'Fill password' }).click();
  await expect.poll(() => ops(sent, 'hands_fill_allow')).toEqual([{ op: 'hands_fill_allow', card_id: 'hf1', item: 'n' }]);
});

test('the_lock_button_names_only_the_app_in_the_message', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = vault();
  let waits = true;
  const sent = await wire(page, (m) => (m.owner_decisions = waits ? [signInCard(s.id)] : []), core.reply);
  await openChat(page, s.id);
  const lock = page.locator('.composer').getByRole('button', { name: 'Give a password without showing it to the agent' });
  await lock.click();
  await expect(lock).toBeDisabled();
  core.now.sheet = { state: 'once', item: item('v1', { once: true }) };
  await expect(box(page)).toHaveValue('🔒 Password for Slack'); // the agent asked for this app; the owner's name and the id stay here
  await expect(lock).toBeEnabled();
  await expect.poll(() => ops(sent, 'hands_secret_sheet_state')[0]).toEqual({ op: 'hands_secret_sheet_state', sheet: 'sh1' });

  // No sign-in waits: no lock button, and the box is as before.
  waits = false;
  await openChat(page, s.id);
  await expect(page.locator('.composer .chips')).toBeVisible();
  await expect(lock).toHaveCount(0);
});

test('a_pasted_password_is_held_back_while_a_sign_in_waits', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  let waits = true;
  await wire(page, (m) => (m.owner_decisions = waits ? [signInCard(s.id)] : []), vault().reply);
  await openChat(page, s.id);
  const guard = page.locator('[data-paste-guard]');
  await paste(page, 'Tr0ub4dor&3');
  await expect(guard).toContainText('Not pasted: this looks like a password or a code');
  await expect(box(page)).toHaveValue('');
  await expect(page.locator('body')).not.toContainText('Tr0ub4dor');

  await guard.getByRole('button', { name: 'It is not a secret' }).click();
  await expect(guard).toContainText('Paste it again now');
  await paste(page, 'Tr0ub4dor&3');
  await expect(box(page)).toHaveValue('Tr0ub4dor&3');
  await expect(guard).toHaveCount(0);

  // The yes is for what was held, not for the next thing in the clipboard.
  await box(page).fill('');
  await paste(page, 'Tr0ub4dor&3');
  await guard.getByRole('button', { name: 'It is not a secret' }).click();
  await paste(page, 'hunter2!');
  await expect(guard).toHaveAttribute('data-paste-guard', 'held');
  await expect(box(page)).toHaveValue('');

  await box(page).fill('');
  await paste(page, 'fix the login page');
  await expect(box(page)).toHaveValue('fix the login page');
  await box(page).fill('');
  await paste(page, 'hunter2!'); // the owner's yes was for one paste
  await expect(guard).toHaveAttribute('data-paste-guard', 'held');
  await expect(box(page)).toHaveValue('');

  waits = false;
  await openChat(page, s.id);
  await paste(page, 'hunter2!');
  await expect(box(page)).toHaveValue('hunter2!');
});

/** Every box of a chat that waits for a sign-in holds a password back: a pinned one, and that of the chat that started it. */
test('a_pinned_box_and_the_box_of_the_head_hold_a_password_back_too', async ({ page, chatCore }) => {
  const head = chatCore.chat('Lead');
  const child = chatCore.chat('Releaser', true, false, 'Lead');
  const other = chatCore.chat('Other', true, false, 'Lead');
  const zone = (id: string, widget: string) => `[[root.children.children]]\nid = "${id}"\nwidgets = ["${widget}"]\n`;
  fs.writeFileSync(
    path.join(chatCore.home, 'layout.toml'),
    `version = 1\nlocked = false\n[root]\nid = "centre"\nsplit = "column"\n[[root.children]]\nid = "terminal"\nwidgets = ["terminal"]\n[[root.children]]\nid = "waiting"\nwidgets = ["waiting"]\n[[root.children]]\nid = "composers"\nsplit = "row"\n${zone('composer', 'composer')}${zone('pinned-composer', `composer@${child.id}`)}`,
  );
  await wire(
    page,
    (m) => {
      for (const s of m.sessions ?? []) if (s.id === child.id) s.parent = head.id;
      m.owner_decisions = [signInCard(child.id)];
    },
    vault().reply,
  );
  await openChat(page, head.id);
  await expect(page.locator('.composer [data-hands-wait]')).toBeVisible();
  await paste(page, 'hunter2!');
  await expect.soft(page.locator('.composer:not([data-pinned]) [data-paste-guard]'), 'the box of the head').toHaveAttribute('data-paste-guard', 'held', { timeout: 3000 });
  await expect.soft(box(page), 'the box of the head').toHaveValue('');

  await openChat(page, other.id); // the chat in front waits for nothing
  const pinned = page.locator('.composer[data-pinned]');
  const text = pinned.locator('textarea:not(.hoff-edit)');
  await pasteIn(text, 'hunter2!');
  await expect(pinned.locator('[data-paste-guard]'), 'the pinned box').toHaveAttribute('data-paste-guard', 'held');
  await expect(text).toHaveValue('');
  await expect(pinned.locator('[data-act="secret"]')).toBeVisible();
});

test('a_code_is_shown_only_while_the_owner_has_the_app', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = vault([item('a'), item('b', { has_totp: true })]);
  const sent = await wire(page, (m) => (m.owner_decisions = [signInCard(s.id)]), core.reply);
  await openChat(page, s.id);
  const card = page.locator('.composer > .dock [data-hands-handoff]');
  await expect(card.getByRole('button', { name: 'I’ll do it' })).toBeEnabled();
  await expect(card.getByRole('button', { name: 'Show my code' })).toHaveCount(0);
  expect(ops(sent, 'hands_vault_list')).toEqual([]);
  await card.getByRole('button', { name: 'I’ll do it' }).click();
  await card.getByRole('button', { name: 'Show my code' }).click();
  await expect.poll(() => ops(sent, 'hands_code_panel')).toEqual([{ op: 'hands_code_panel', session_id: s.id, bundle_id: APP, item: 'b' }]);
  core.now.fail = 'hands_handoff: code_not_ready: the code of this moment was used already; try again soon';
  await card.getByRole('button', { name: 'Show my code' }).click();
  await expect(card.locator('.dc-hint.err')).toContainText('The code of this moment was used already.');
});

/** The app would go back to the agent while the code is still on its way to the screen. */
test('done_waits_for_the_code_that_was_asked_for', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = vault([item('b', { has_totp: true })]);
  let show = () => {};
  const shown = new Promise<void>((r) => (show = r));
  await wire(page, (m) => (m.owner_decisions = [signInCard(s.id)]), core.reply, (r) => (r.op === 'hands_code_panel' ? shown : undefined));
  await openChat(page, s.id);
  const card = page.locator('.composer > .dock [data-hands-handoff]');
  await card.getByRole('button', { name: 'I’ll do it' }).click();
  await card.getByRole('button', { name: 'Show my code' }).click();
  await expect(card.getByRole('button', { name: 'Show my code' })).toBeDisabled();
  await expect(card.locator('[data-act="done"]')).toBeDisabled();
  show();
  await expect(card.locator('[data-act="done"]')).toBeEnabled();
});

/** A list that cannot be trusted is no empty list: the card says so and offers nothing from it. */
test('a_damaged_sign_in_is_told_on_the_card_and_can_be_deleted_in_settings', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = vault([item('a')]);
  core.now.list = 'hands_vault_locked: damaged_item: a saved sign-in is damaged or was changed by another program, so none is used';
  const sent = await wire(page, (m) => (m.owner_decisions = [fillCard(s.id)]), (r) => (r.op === 'hands_app_allowlist' ? { Ok: { type: 'hands_app_allowlist', entries: [] } } : core.reply(r)));
  await openChat(page, s.id);
  const card = dock(page);
  const told = 'A saved sign-in is damaged or was changed by another program, so Nunchiro uses none of them. Delete all of them in Settings > Permissions & Approvals, then add them again.';
  await expect(card.locator('.dc-hint.err')).toContainText(told);
  await expect(card).not.toContainText('Nunchiro puts it in');
  await expect(card.getByRole('button', { name: 'Fill password' })).toHaveCount(0);
  await openSettings(page);
  await goPage(page, 'approvals');
  const list = page.getByRole('region', { name: 'Mac apps' });
  await list.getByRole('button', { name: 'Show' }).click();
  await expect(list).toContainText(told);
  await list.getByRole('button', { name: 'Delete all' }).click();
  await list.getByRole('button', { name: 'Delete all sign-ins' }).click();
  await expect(list).toContainText('No saved sign-ins.');
  expect(ops(sent, 'hands_vault_wipe')).toHaveLength(1);
});

/** The helper took the job and gave no answer: the window reads the list again before the owner can press anything. */
test('a_delete_without_an_answer_reads_the_list_again', async ({ app, core }) => {
  const saved = vault([item('a'), item('b')]);
  const sent = await wire(app, () => {}, (r) => (r.op === 'hands_app_allowlist' ? { Ok: { type: 'hands_app_allowlist', entries: [] } } : saved.reply(r)));
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'approvals');
  const list = app.getByRole('region', { name: 'Mac apps' });
  const rows = list.locator('[data-row^="savedSignIn."]');
  await list.getByRole('button', { name: 'Show' }).click();
  await expect(rows).toHaveCount(2);
  for (const [press, left] of [['Delete Work a', 1], ['Delete all', 0]] as const) {
    const reads = ops(sent, 'hands_vault_list').length;
    saved.now.drop = 'hands_handoff: may_have_run: nobody can say whether the saved sign-in was deleted';
    saved.now.items = saved.now.items.slice(2 - left); // it was deleted all the same
    await list.getByRole('button', { name: press }).click();
    if (press === 'Delete all') await list.getByRole('button', { name: 'Delete all sign-ins' }).click();
    await expect(list).toContainText('Nunchiro Hands did not say whether this was deleted. Look at the list before you try again.');
    await expect(list).not.toContainText('nothing happened');
    await expect(rows).toHaveCount(left);
    expect(ops(sent, 'hands_vault_list').length).toBe(reads + 1);
  }
});

test('a_fill_on_another_mac_is_not_answered_from_here', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const remote = { v: 1, id: 'hf1', shape: 'handoff', tier: 'mac_only', title: 'put a saved password in Slack', bound: 'b', actions: [{ type: 'no' }, { type: 'handle_on_mac' }], who: { session: s.id }, kind: 'hands_fill', mac: 'Mac mini' };
  const sent = await wire(page, (m) => ((m.owner_decisions = [fillCard(s.id)]), (m.asks = [remote])), vault([item('a')]).reply);
  await openChat(page, s.id);
  await expect(dock(page)).toContainText('Answer on Mac mini');
  await expect(dock(page).getByRole('button', { name: 'Add sign-in' })).toBeDisabled();
  await expect(dock(page).getByRole('button', { name: 'Not now' })).toBeEnabled();
  await expect(page.locator('.composer [data-act="secret"]')).toHaveCount(0);
  expect(sent).toEqual([]); // not even the names of the sign-ins of this Mac
});

test('settings_lists_the_saved_sign_ins_after_a_click_and_deletes_one_or_all', async ({ app, core }) => {
  const saved = vault([item('a'), item('b', { has_totp: true, origin: undefined })]);
  const sent = await wire(app, () => {}, (r) => (r.op === 'hands_app_allowlist' ? { Ok: { type: 'hands_app_allowlist', entries: [] } } : saved.reply(r)));
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'approvals');
  const list = app.getByRole('region', { name: 'Mac apps' });
  const rows = list.locator('[data-row^="savedSignIn."]');
  await expect(list.locator('[data-row="savedSignIns"]')).toContainText('Agents never see them.');
  expect(ops(sent, 'hands_vault_list')).toEqual([]); // the list asks for Touch ID, so it waits for the owner
  saved.now.fail = 'hands_vault_locked: keychain_locked: the keychain is locked';
  await list.getByRole('button', { name: 'Show' }).click();
  await expect(list).toContainText('Your login keychain is locked.');
  saved.now.fail = '';
  await list.getByRole('button', { name: 'Show' }).click();
  await expect(rows).toHaveCount(2);
  await expect(rows.nth(0)).toContainText('Password · https://login.example.co.uk');
  await expect(rows.nth(1)).toContainText(`Password and code · ${APP}`);
  await list.getByRole('button', { name: 'Delete Work a' }).click();
  await expect(rows).toHaveCount(1);
  // A double click asks and never answers, a third fast click neither; a key press does (it has no click count).
  await list.getByRole('button', { name: 'Delete all' }).click({ clickCount: 3 });
  await expect(list).toContainText('You cannot undo it.');
  expect(ops(sent, 'hands_vault_wipe')).toEqual([]);
  await list.getByRole('button', { name: 'Delete all sign-ins' }).press('Enter');
  await expect(list).toContainText('No saved sign-ins.');
  await expect(rows).toHaveCount(0);
  expect(ops(sent, 'hands_vault_remove')).toEqual([{ op: 'hands_vault_remove', id: 'a' }]);
  expect(ops(sent, 'hands_vault_wipe')).toHaveLength(1);
});
