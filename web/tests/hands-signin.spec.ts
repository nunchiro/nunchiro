// The owner does one step by hand in a Mac app: the card with the address Nunchiro read, the line the agent wrote, the
// two buttons that only this Mac's window has, and the lock that stays after. What the core allows and how the address is
// judged are Rust tests (sessions/tests/hands_signin_tests.rs, nunchiro-vocab/tests/place.rs); here the core's replies
// are put on the socket.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { openWindow } from './fixtures';
import { expect, openChat, test } from './fixtures/chat/harness';
import { icon, sidebar } from './d5b';
import { enable, freePort, pair } from './web-access-shared';

type Request = { op: string; [k: string]: unknown };
type Frame = { id: number; request?: Request };
type Snapshot = { owner_decisions?: object[]; asks?: object[] };

const site = (host: string, domain: string, more: object = {}) => ({ origin: `https://${host}`, before: host.slice(0, -domain.length) || undefined, domain, ...more });
const LOGIN = site('login.example.co.uk', 'example.co.uk');
const place = (web?: object) => ({ app_name: 'Slack', bundle_id: 'com.tinyspeck.slackmacgap', team_id: 'BQR82RBBHL', signer: 'Slack Technologies, Inc.', web });
const OK = place({ state: 'ok', site: LOGIN });
const card = (session: string, at: object = OK, more: object = {}) => ({
  id: 'hs1', session_id: session, scope: 'owner', kind: 'owner', text: 'sign in to Slack by hand', choices: [], sources: [], observed_at: Date.now(), actionable: true,
  owner: { type: 'hands_handoff', space: session, kind: 'sign_in', place: at, note: 'The team workspace asks for your password.', ...more },
});

/** Changes every snapshot with `patch`, and answers the requests `reply` knows (undefined: the core answers). */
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

/** A core with one sign-in: what it reads now, and whether the owner has the app. */
function signIn(first: object = OK) {
  const now = { place: first, moved: false, in_control: false, fail: '' };
  const reply = (r: Request) => {
    if (r.op === 'answer') return { Ok: 'Ack' };
    if (r.op === 'hands_hand_back') return (now.in_control = false), { Ok: { type: 'hands_ack' } };
    if (r.op === 'hands_takeover') {
      if (now.fail) return { Err: now.fail };
      now.in_control = true;
    } else if (r.op !== 'hands_sign_in_place') return undefined;
    const { fail: _, ...seen } = now;
    return { Ok: { type: 'hands_sign_in_place', ...seen } };
  };
  return { now, reply };
}
const docked = (page: Page) => page.locator('.composer > .dock [data-hands-handoff]');
const clicks = (sent: Request[]) => sent.filter((r) => r.op !== 'hands_sign_in_place');

test('the_card_shows_the_address_nunchiro_read_and_gives_the_app_to_the_owner_and_back', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = signIn();
  const sent = await wire(page, (m) => (m.owner_decisions = [card(s.id)]), core.reply);
  await openChat(page, s.id);
  const ask = docked(page);
  await expect(ask).toHaveAccessibleName('Release Bot asks you to sign in to Slack');
  const banner = ask.getByRole('group', { name: 'Where you type' });
  await expect(banner).toHaveAttribute('data-verified-place', 'ok');
  await expect(banner).toHaveAttribute('data-fill', 'ready');
  await expect(banner.locator('.vp-app > *')).toHaveText(['Slack', 'Read by Nunchiro', 'Slack Technologies, Inc.', 'com.tinyspeck.slackmacgap', 'Team BQR82RBBHL']);
  await expect(banner.locator('.vp-site')).toHaveText('https://login.example.co.uk');
  await expect(banner.locator('.vp-site b')).toHaveText('example.co.uk');
  await expect(banner.getByRole('status')).toBeEmpty(); // no warning on a good address
  expect(await ask.evaluate((e) => e.firstElementChild!.classList.contains('vp'))).toBe(true); // the first thing on the card
  await expect(ask).toContainText('Local Mac only · never approved remotely');

  await ask.getByRole('button', { name: 'I’ll do it' }).click();
  await expect(ask).toContainText('You have control of Slack. No agent can see or use it until you are done.');
  await expect(ask.getByRole('button')).toHaveText(['Done, go on']); // a No would leave the app with nobody
  const target = { session_id: s.id, bundle_id: 'com.tinyspeck.slackmacgap' };
  expect(clicks(sent)).toEqual([{ op: 'hands_takeover', ...target }]);

  // The page goes to another site while the owner types.
  Object.assign(core.now, { moved: true, place: place({ state: 'ok', site: site('login.evil.example', 'evil.example') }) });
  await expect(banner.getByRole('status')).toHaveText('The address changed');
  await expect(banner.locator('.vp-site b')).toHaveText('evil.example');
  await expect(banner).toHaveAttribute('data-fill', 'off');

  await ask.getByRole('button', { name: 'Done, go on' }).click();
  await expect.poll(() => clicks(sent).at(-1)).toEqual({ op: 'hands_hand_back', ...target });
});

test('an_unsafe_address_has_a_warning_and_no_filling', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = signIn();
  let shown: object = OK;
  await wire(page, (m) => (m.owner_decisions = [card(s.id, shown)]), core.reply);
  const puny = site('xn--pple-43d.com', 'xn--pple-43d.com', { idn: true });
  const cases = [
    ['ok', { state: 'ok', site: puny }, 'This address has letters that can look like other letters. Check that it is the site you expect.', 'ready'],
    ['http', { state: 'http', site: { origin: 'http://example.com', domain: 'example.com' } }, 'Not encrypted: others on the network can read what you type here.', 'off'],
    ['frame_origin_mismatch', { state: 'frame_origin_mismatch', site: LOGIN, outer: site('shop.example', 'shop.example') }, 'This form belongs to another address than the page around it: https://shop.example', 'off'],
    ['unread', { state: 'unread' }, 'Nunchiro could not read the address. Check it yourself before you type.', 'off'],
  ] as const;
  for (const [state, web, words, fill] of cases) {
    core.now.place = shown = place(web);
    await openChat(page, s.id);
    const banner = docked(page).locator('.vp');
    await expect(banner).toHaveAttribute('data-verified-place', state);
    await expect(banner.getByRole('status')).toHaveText(words);
    await expect(banner).toHaveAttribute('data-fill', fill);
    await expect(banner.locator('.vp-badge')).toHaveCount(state === 'ok' ? 1 : 0);
    if (state === 'ok') await expect(banner.locator('.vp-site')).toHaveText('https://xn--pple-43d.com');
    await expect(docked(page).getByRole('button', { name: 'I’ll do it' })).toBeEnabled(); // by hand it is the owner's choice
  }
});

test('an_address_that_cannot_be_read_any_more_does_not_stay_on_the_card', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  await wire(page, (m) => (m.owner_decisions = [card(s.id)]), (r) => (r.op === 'hands_sign_in_place' ? { Err: 'effect_blocked: the app is closed' } : undefined));
  await openChat(page, s.id);
  await expect(docked(page).locator('.vp')).toHaveAttribute('data-verified-place', 'unread');
  await expect(docked(page).locator('.vp-site')).toHaveCount(0);
});

test('an_app_without_a_website_that_cannot_be_read_offers_no_filling', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  let closed = true;
  const core = signIn(place());
  await wire(page, (m) => (m.owner_decisions = [card(s.id, place())]), (r) => (closed && r.op === 'hands_sign_in_place' ? { Err: 'effect_blocked: the app is closed' } : core.reply(r)));
  await openChat(page, s.id);
  const banner = docked(page).locator('.vp');
  await expect(banner).toHaveAttribute('data-verified-place', 'unread');
  await expect(banner).toHaveAttribute('data-fill', 'off');
  await expect(banner).not.toContainText('no website');

  // The start of the takeover reads the app again: what it found stands, also before the next read of the card.
  closed = false;
  core.reply = ((reply) => (r: Request) => (r.op === 'hands_sign_in_place' ? { Err: 'effect_blocked: late' } : reply(r)))(core.reply);
  const seen = banner.evaluate((e) => new Promise((done) => new MutationObserver(() => e.getAttribute('data-fill') === 'ready' && done(e.getAttribute('data-verified-place'))).observe(e, { attributes: true })));
  await docked(page).getByRole('button', { name: 'I’ll do it' }).click();
  expect(await seen).toBe('app');
});

test('the_agents_line_is_plain_text_apart_from_the_address', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = signIn();
  await wire(page, (m) => (m.owner_decisions = [card(s.id, OK, { note: `Go to https://evil.example\n<b>now</b> ${'x'.repeat(400)}` })]), core.reply);
  await openChat(page, s.id);
  const said = docked(page).locator('.hl-bot');
  await expect(said).toContainText('Agent says: Go to https://evil.example <b>now</b> xxx');
  expect((await said.textContent())!.length).toBe('Agent says: '.length + 200);
  await expect(docked(page).locator('a')).toHaveCount(0);
  await expect(docked(page).locator('.vp')).not.toContainText('evil.example');
});

test('a_refused_start_says_why_and_not_now_answers_no', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = signIn();
  core.now.fail = 'effect_blocked: the live picture of this app did not stop, so do not type yet';
  const sent = await wire(page, (m) => (m.owner_decisions = [card(s.id)]), core.reply);
  await openChat(page, s.id);
  await icon(page, 'right', 'Decisions').click();
  const ask = sidebar(page, 'right').locator('[data-hands-handoff]'); // the same card, also in Decisions
  await ask.getByRole('button', { name: 'I’ll do it' }).click();
  await expect(ask.locator('.dc-hint.err')).toBeVisible();
  await expect(ask).not.toContainText('You have control');
  await ask.getByRole('button', { name: 'Not now' }).click();
  await expect.poll(() => clicks(sent).at(-1)).toMatchObject({ op: 'answer', item: 'hs1', answer: { type: 'deny' } });
});

const remote = (session: string) => ({
  v: 1, id: 'hs1', shape: 'handoff', tier: 'mac_only', title: 'sign in to Slack by hand', says: 'The team workspace asks for your password.', bound: 'b',
  actions: [{ type: 'no' }, { type: 'handle_on_mac' }], who: { session }, kind: 'hands_handoff', mac: 'Mac mini',
});

test('a_sign_in_on_another_mac_is_not_started_from_here', async ({ page, chatCore }) => {
  const s = chatCore.chat('Release Bot');
  const core = signIn();
  const sent = await wire(page, (m) => ((m.owner_decisions = [card(s.id)]), (m.asks = [remote(s.id)])), core.reply);
  await openChat(page, s.id);
  await expect(docked(page)).toContainText('Answer on Mac mini');
  await expect(docked(page)).toContainText('Mac mini only · never approved remotely');
  await expect(docked(page).getByRole('button', { name: 'I’ll do it' })).toBeDisabled();
  await expect(docked(page).getByRole('button', { name: 'Not now' })).toBeEnabled();
  expect(sent).toEqual([]);
});

test('a_paired_device_says_answer_on_the_mac', async ({ app, core, browser }) => {
  const s = core.shell(core.project('demo'), 'Release Bot');
  const port = await freePort();
  await enable(app, core, port);
  const page = await (await browser.newContext()).newPage();
  await wire(page, (m) => (m.asks = [remote(s.id)]), signIn().reply);
  await page.goto(`http://127.0.0.1:${port}/`);
  await pair(app, page);
  const ask = page.locator('[data-mac-ask="hs1"]');
  await expect(ask).toContainText('sign in to Slack by hand');
  await expect(ask).toContainText('Answer on Mac mini');
  await expect(ask.getByRole('button')).toHaveText(['Deny']);
});

/** The window with the Hands pane open beside the terminal. */
function paneLayout(core: { home: string }) {
  const zone = (id: string, widgets: string) => `[[root.children]]\nid = "${id}"\nwidgets = [${widgets}]\n`;
  fs.writeFileSync(path.join(core.home, 'layout.toml'), `version = 1\nlocked = false\n[root]\nid = "main"\nsplit = "row"\n${zone('term', '"terminal", "composer"')}${zone('hands-slot', '"hands"')}`);
}

test('the_pane_clears_locks_that_have_no_app_name', async ({ app, core }) => {
  paneLayout(core);
  let locks: object[] = [{ bundle_id: '*' }, { bundle_id: 'com.example.unnamed', app_name: null }];
  const broken: string[] = [];
  app.on('pageerror', (e) => broken.push(String(e)));
  const sent = await wire(app, () => {}, (r) => {
    if (r.op === 'hands_clear_sign_in_lock') locks = locks.filter((l) => (l as { bundle_id: string }).bundle_id !== r.bundle_id);
    if (r.op !== 'hands_pane_state') return r.op.startsWith('hands_') ? { Ok: { type: 'hands_ack' } } : undefined;
    return { Ok: { type: 'hands_pane_state', available: true, kill_switch_ready: true, hotkey: '⌃⌥⌘.', leases: [], log: [], sign_in_locks: locks } };
  });
  await openWindow(app, {}, core);
  const rows = app.locator('[data-hands-pane]').getByRole('region', { name: 'Sign-in' });
  const all = rows.locator('[data-sign-in-lock="*"]');
  const unnamed = rows.locator('[data-sign-in-lock="com.example.unnamed"]');
  await expect(all).toContainText('All apps are hidden from agents');
  await expect(all.getByRole('button')).toHaveAttribute('title', /^Agents can read and use every app again\./);
  await expect(unnamed).toContainText('com.example.unnamed is hidden from agents after a sign-in');
  await unnamed.getByRole('button', { name: 'Clear sign-in lock' }).click();
  await expect(unnamed).toHaveCount(0);
  await all.getByRole('button', { name: 'Clear sign-in lock' }).click();
  await expect(rows).toHaveCount(0);
  expect(sent.filter((r) => r.op !== 'hands_pane_state').map((r) => r.bundle_id)).toEqual(['com.example.unnamed', '*']);
  expect(broken).toEqual([]);
});

test('the_pane_ends_a_takeover_and_clears_a_sign_in_lock', async ({ app, core }) => {
  paneLayout(core);
  const slack = { bundle_id: 'com.tinyspeck.slackmacgap', app_name: 'Slack' };
  let takeovers: object[] = [{ session_id: 's1', since_ms: 1, ...slack }];
  let locks: object[] = [slack, { bundle_id: 'com.apple.mail', app_name: 'Mail' }];
  const sent = await wire(app, () => {}, (r) => {
    if (r.op === 'hands_hand_back') takeovers = [];
    if (r.op === 'hands_clear_sign_in_lock') locks = locks.filter((l) => (l as typeof slack).bundle_id !== r.bundle_id);
    if (r.op !== 'hands_pane_state') return r.op.startsWith('hands_') ? { Ok: { type: 'hands_ack' } } : undefined;
    return { Ok: { type: 'hands_pane_state', available: true, kill_switch_ready: true, hotkey: '⌃⌥⌘.', leases: [], log: [], takeovers, sign_in_locks: locks } };
  });
  await openWindow(app, {}, core);
  const rows = app.locator('[data-hands-pane]').getByRole('region', { name: 'Sign-in' });
  await expect(rows.locator('[data-takeover]')).toContainText('You have control of Slack');
  await expect(rows.locator('[data-sign-in-lock]')).toHaveCount(1); // an app in use is handed back first
  await rows.getByRole('button', { name: 'Done, go on' }).click();
  const lock = rows.locator('[data-sign-in-lock="com.tinyspeck.slackmacgap"]');
  await expect(lock).toContainText('Slack is hidden from agents after a sign-in');
  await lock.getByRole('button', { name: 'Clear sign-in lock' }).click();
  await expect(lock).toHaveCount(0);
  await rows.getByRole('button', { name: 'Clear sign-in lock' }).click();
  await expect(rows).toHaveCount(0);
  expect(sent.filter((r) => r.op !== 'hands_pane_state')).toEqual([
    { op: 'hands_hand_back', session_id: 's1', bundle_id: 'com.tinyspeck.slackmacgap' },
    { op: 'hands_clear_sign_in_lock', bundle_id: 'com.tinyspeck.slackmacgap' },
    { op: 'hands_clear_sign_in_lock', bundle_id: 'com.apple.mail' },
  ]);
});
