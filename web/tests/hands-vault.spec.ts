// Saved sign-ins on screen: the fill card, the lock button and the held paste in the message box, the code button while
// the owner has the app, and the list in Settings. The rules are Rust tests (nunchiro-safety/src/secret.rs,
// nunchiro-core/src/sessions/tests/hands_fill_tests.rs) and the helper's self-test; here the core's replies are put on
// the socket.
import type { Page } from '@playwright/test';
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

/** Changes every snapshot with `patch`, and answers the Hands requests with `reply` (undefined: the core answers). */
async function wire(page: Page, patch: (s: Snapshot) => void, reply: (r: Request) => object | undefined) {
  const sent: Request[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? (JSON.parse(m) as Frame) : null;
      const response = f?.request && reply(f.request);
      if (!response) return server.send(m);
      sent.push(f.request!);
      ws.send(JSON.stringify({ id: f.id, response }));
    });
    server.onMessage((m) => {
      if (typeof m !== 'string' || !m.includes('"event":"snapshot"')) return ws.send(m);
      const msg = JSON.parse(m) as Snapshot;
      patch(msg);
      ws.send(JSON.stringify(msg));
    });
  });
  return sent;
}

/** A core with a vault, and a window of Nunchiro Hands that the test closes with `sheet`. */
function vault(items: object[] = []) {
  const now = { items, sheet: { state: 'open' } as { state: string; item?: object }, control: false, fail: '' };
  const reply = (r: Request) => {
    const place = { Ok: { type: 'hands_sign_in_place', place: PLACE, moved: false, in_control: now.control } };
    if (r.op === 'hands_vault_list') return now.fail && !r.card_id ? { Err: now.fail } : { Ok: { type: 'hands_vault_list', items: now.items } };
    if (r.op === 'hands_secret_sheet' || r.op === 'hands_secret_sheet_state') return { Ok: { type: 'hands_secret_sheet', sheet: 'sh1', ...now.sheet } };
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
const box = (page: Page) => page.locator('.composer textarea:not(.hoff-edit)');

/** A real paste event with `text`, as the box gets it from ⌘V; the box takes it only when nothing stopped the event. */
const paste = (page: Page, text: string) =>
  box(page).evaluate((el: HTMLTextAreaElement, text) => {
    const data = new DataTransfer();
    data.setData('text/plain', text);
    el.focus();
    const go = el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
    if (go) document.execCommand('insertText', false, text);
  }, text);

test('looks_secret_holds_one_word_and_lets_addresses_and_sentences_through', () => {
  for (const s of ['hunter2!', 'correct-horse-battery', '123456', '123 456', 'otpauth://totp/x?secret=ABC', 'https://me:user@example.com', ' Tr0ub4dor&3\n', 'p4ss@/word.1']) expect(looksSecret(s), s).toBe(true);
  for (const s of ['', 'abc', 'fix the login page', 'https://login.example.co.uk/path?q=1', 'user@example.com']) expect(looksSecret(s), s).toBe(false);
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

test('the_lock_button_puts_a_name_and_an_id_in_the_message_never_the_password', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = vault();
  let waits = true;
  const sent = await wire(page, (m) => (m.owner_decisions = waits ? [signInCard(s.id)] : []), core.reply);
  await openChat(page, s.id);
  const lock = page.locator('.composer').getByRole('button', { name: 'Give a password without showing it to the agent' });
  await lock.click();
  await expect(lock).toBeDisabled();
  core.now.sheet = { state: 'once', item: item('v1', { once: true }) };
  await expect(box(page)).toHaveValue('🔒 Password for Work v1 (secret:v1)');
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
  await list.getByRole('button', { name: 'Delete all' }).click();
  await expect(list).toContainText('You cannot undo it.');
  expect(ops(sent, 'hands_vault_wipe')).toEqual([]);
  await list.getByRole('button', { name: 'Delete all sign-ins' }).click();
  await expect(list).toContainText('No saved sign-ins.');
  await expect(rows).toHaveCount(0);
  expect(ops(sent, 'hands_vault_remove')).toEqual([{ op: 'hands_vault_remove', id: 'a' }]);
  expect(ops(sent, 'hands_vault_wipe')).toHaveLength(1);
});
