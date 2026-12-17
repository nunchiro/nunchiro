// The doors to Mac apps on screen: the request card (one click allows the app and starts its time), the line in the
// head's chat that points to a waiting child, the same request seen from another device, the Mac apps list and the one
// macOS permission. Who may ask and who may answer is the core's (crates/nunchiro-core/src/server/hands_door_tests.rs);
// here the cards are put into the snapshot frames and every Hands call is caught on the socket.
import type { Page } from '@playwright/test';
import { openWindow } from './fixtures';
import { expect, openChat, test } from './fixtures/chat/harness';
import { icon, sidebar } from './d5b';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';
import { enable, freePort, pair } from './web-access-shared';

type Frame = { id: number; request?: { op: string; [k: string]: unknown } };
type Snapshot = { sessions?: { id: string; parent?: string; side_parent?: string }[]; owner_decisions?: object[]; asks?: object[] };

const NOTES = { bundle_id: 'com.apple.Notes', team_id: 'APPLE', app_name: 'Notes', maker: 'Apple', first_use: true, personal: true, wants_read: true };
const SLACK = { bundle_id: 'com.tinyspeck.slackmacgap', team_id: 'BQR82RBBHL', app_name: 'Slack', maker: 'Slack Technologies, Inc.', first_use: true, electron: true };
const lease = (session: string, hands: object, more: object = {}) => ({
  id: 'hl1', session_id: session, scope: 'owner', kind: 'owner', text: 'use a Mac app', choices: [], sources: [], observed_at: Date.now(), actionable: true,
  owner: { type: 'lease', space: session, host: 'app', note: 'To move three meeting notes into the Meetings folder.', hands }, ...more,
});

/** Changes every snapshot with `patch`, and answers the requests `reply` knows (undefined: the core answers). */
async function wire(page: Page, patch: (s: Snapshot) => void, reply: (r: NonNullable<Frame['request']>) => object | undefined) {
  const sent: NonNullable<Frame['request']>[] = [];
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
const answers = (r: { op: string }) => (r.op === 'hands_lease_allow' ? { Ok: { type: 'hands_ack' } } : r.op === 'answer' ? { Ok: 'Ack' } : undefined);
const docked = (page: Page) => page.locator('.composer > .dock [data-hands]');

test('first_use_card_allows_the_app_and_starts_the_lease_in_one_click', async ({ page, chatCore }) => {
  const s = chatCore.chat('Calendar Bot');
  const sent = await wire(page, (m) => (m.owner_decisions = [...(m.owner_decisions ?? []), lease(s.id, NOTES)]), answers);
  await openChat(page, s.id);
  const card = docked(page);
  await expect(card).toHaveAccessibleName('Calendar Bot wants to control Notes');
  // Which app it is and who signed it, and that it holds personal data.
  await expect(card.locator('.hl-id > span')).toHaveText(['Verified', 'Apple', 'com.apple.Notes', 'macOS system app', 'holds personal data']);
  await expect(card).toContainText('The bot says: To move three meeting notes into the Meetings folder.');
  await expect(card).toContainText('15 minutes or 40 steps, whichever comes first. It still asks before every change, and payments stay with you.');
  await expect(card).toContainText('Local Mac only · never approved remotely');
  await expect(card).toContainText(/Counts as No in (29|30) min/);
  // The box starts as the core said, and the line under it says what leaves the Mac.
  const read = card.getByRole('checkbox', { name: 'Read window text (sent to AI provider)' });
  await expect(read).toBeChecked();
  await expect(card).toContainText('Full text. What the window shows, including your personal data, goes to the AI provider.');
  await read.uncheck();
  await expect(card).toContainText('Labels only. It sees button and field names, not the text in the window.');
  await read.check();
  await card.getByRole('button', { name: 'Allow & start 15m lease' }).click();
  await expect.poll(() => sent).toEqual([{ op: 'hands_lease_allow', card_id: 'hl1', read_text: true }]);
});

test('read_text_box_starts_empty_after_the_web_or_mail', async ({ page, chatCore }) => {
  const s = chatCore.chat('Slack Bot');
  // The core leaves `wants_read` out when the chat read the web or mail.
  const sent = await wire(page, (m) => (m.owner_decisions = [lease(s.id, SLACK, { after_reading: 'web' })]), answers);
  await openChat(page, s.id);
  const card = docked(page);
  await expect(card).toContainText('after reading: web');
  await expect(card.locator('.hl-id > span')).toHaveText(['Verified', 'Slack Technologies, Inc.', 'com.tinyspeck.slackmacgap', 'Team BQR82RBBHL']);
  await expect(card.getByRole('checkbox')).not.toBeChecked();
  await expect(card).toContainText('Labels only.');
  await card.getByRole('button', { name: 'Allow & start 15m lease' }).click();
  await expect.poll(() => sent).toEqual([{ op: 'hands_lease_allow', card_id: 'hl1', read_text: false }]);
});

test('read_text_box_empties_when_the_chat_reads_the_web_while_the_card_waits', async ({ page, chatCore }) => {
  const s = chatCore.chat('Calendar Bot');
  let more: object = {};
  const sent = await wire(page, (m) => (m.owner_decisions = [lease(s.id, NOTES, more)]), answers);
  await openChat(page, s.id);
  const card = docked(page);
  const read = card.getByRole('checkbox');
  await expect(read).toBeChecked();
  for (const after_reading of ['web', 'mail']) {
    more = { after_reading };
    chatCore.chat(`Wake ${after_reading}`); // a new session makes the core send the next snapshot
    await expect(card).toContainText(`after reading: ${after_reading}`);
    await expect(read).not.toBeChecked();
    await read.check(); // the owner's own tick, from before the next read
  }
  // The core says it too, for what a parent of this chat read.
  more = { after_reading: 'mail', owner: { type: 'lease', space: s.id, host: 'app', hands: { ...NOTES, wants_read: undefined } } };
  chatCore.chat('Wake core');
  await expect(card).not.toContainText('The bot says:');
  await read.uncheck();
  await card.getByRole('button', { name: 'Allow & start 15m lease' }).click();
  await expect.poll(() => sent).toEqual([{ op: 'hands_lease_allow', card_id: 'hl1', read_text: false }]);
});

test('a_long_note_stays_three_lines_so_the_box_and_the_buttons_stay_in_view', async ({ page, chatCore }) => {
  const s = chatCore.chat('Calendar Bot');
  const hosted = lease(s.id, NOTES);
  hosted.owner.note = 'word '.repeat(400);
  await wire(page, (m) => (m.owner_decisions = [hosted]), answers);
  await openChat(page, s.id);
  const note = docked(page).locator('.hl-bot');
  const lines = await note.evaluate((e) => e.getBoundingClientRect().height / parseFloat(getComputedStyle(e).lineHeight));
  expect(Math.round(lines)).toBe(3);
  await expect(docked(page).getByRole('checkbox')).toBeInViewport();
  await expect(docked(page).getByRole('button', { name: 'Allow & start 15m lease' })).toBeInViewport();
});

test('a_refused_yes_says_why_and_deny_answers_no', async ({ page, chatCore }) => {
  const s = chatCore.chat('Calendar Bot');
  const sent = await wire(
    page,
    (m) => (m.owner_decisions = [lease(s.id, NOTES)]),
    (r) => (r.op === 'hands_lease_allow' ? { Err: 'hands_app_not_allowed: this app changed since the card was shown, so nothing was allowed' } : answers(r)),
  );
  await openChat(page, s.id);
  await icon(page, 'right', 'Decisions').click();
  const card = sidebar(page, 'right').locator('[data-hands="com.apple.Notes"]'); // the same card, also in Decisions
  await card.getByRole('button', { name: 'Allow & start 15m lease' }).click();
  await expect(card.locator('.dc-hint.err')).toBeVisible();
  await expect(card.getByRole('button', { name: 'Allow & start 15m lease' })).toBeEnabled();
  await card.getByRole('button', { name: 'Deny' }).click();
  await expect.poll(() => sent.at(-1)).toMatchObject({ op: 'answer', item: 'hl1', answer: { type: 'deny' } });
});

for (const link of ['parent', 'side_parent'] as const) test(`the_head_sees_one_line_that_opens_the_waiting_child_and_no_card (${link})`, async ({ page, chatCore }) => {
  const head = chatCore.chat('Lead');
  const child = chatCore.chat('Calendar Bot', true, false, 'Lead');
  await wire(
    page,
    (m) => {
      for (const s of m.sessions ?? []) if (s.id === child.id) s[link] = head.id;
      m.owner_decisions = [lease(child.id, NOTES)];
    },
    answers,
  );
  await openChat(page, head.id);
  const line = page.locator('.composer [data-hands-wait]');
  await expect(line).toContainText('Lead▸Calendar Bot is waiting to control Notes · Open');
  await expect(line.getByRole('button')).toHaveText(['Open']); // nothing here answers
  await expect(docked(page)).toHaveCount(0);
  await line.getByRole('button', { name: 'Open' }).click();
  await expect(docked(page)).toHaveAccessibleName('Calendar Bot wants to control Notes');
  await expect(line).toHaveCount(0); // the child's own chat has the card, not a line about it
});

test('another_device_says_answer_on_the_mac_and_can_only_refuse', async ({ app, core, browser }) => {
  const s = core.shell(core.project('demo'), 'Calendar Bot');
  const port = await freePort();
  await enable(app, core, port);
  const page = await (await browser.newContext()).newPage();
  const ask = {
    v: 1, id: 'hl1', shape: 'confirm', tier: 'mac_only', title: 'use Notes for up to 15 minutes', says: 'To move three meeting notes.', bound: 'b',
    actions: [{ type: 'no' }, { type: 'handle_on_mac' }], who: { session: s.id }, kind: 'lease', mac: 'Mac mini',
  };
  const sent = await wire(page, (m) => (m.asks = [ask]), answers);
  await page.goto(`http://127.0.0.1:${port}/`);
  await pair(app, page);
  const card = page.locator('[data-mac-ask="hl1"]');
  await expect(card).toContainText('Calendar Bot');
  await expect(card).toContainText('The bot says: To move three meeting notes.');
  await expect(card).toContainText('Answer on Mac mini');
  await expect(card).toContainText('Mac mini only · never approved remotely');
  await expect(card.getByRole('button')).toHaveText(['Deny']);
  await expect(card.getByRole('checkbox')).toHaveCount(0);
  await card.getByRole('button', { name: 'Deny' }).click();
  await expect.poll(() => sent).toMatchObject([{ op: 'answer', item: 'hl1', answer: { type: 'deny' } }]);
});

test('mac_apps_list_shows_the_allowed_apps_and_removes_one', async ({ app, core }) => {
  let entries: object[] = [
    { bundle_id: 'com.apple.Notes', team_id: 'APPLE', app_name: 'Notes', maker: 'Apple', added_at_ms: 1 },
    { bundle_id: 'com.tinyspeck.slackmacgap', team_id: 'BQR82RBBHL', added_at_ms: 2 }, // allowed before names were kept
    { bundle_id: 'com.example.old', team_id: 'ABCDE12345', app_name: 'Old', added_at_ms: 3, revoked: true },
  ];
  const sent = await wire(app, () => {}, (r) => {
    if (r.op === 'hands_app_revoke') entries = entries.filter((e) => (e as { bundle_id: string }).bundle_id !== r.bundle_id);
    return r.op === 'hands_app_revoke' ? { Ok: { type: 'hands_ack' } } : r.op === 'hands_app_allowlist' ? { Ok: { type: 'hands_app_allowlist', entries } } : undefined;
  });
  await openWindow(app, {}, core);
  await openSettings(app);
  await goPage(app, 'approvals');
  const list = app.getByRole('region', { name: 'Mac apps' });
  await expect(list).toContainText('Apps you let agents control on this Mac.');
  await expect(list.locator('[data-row^="macApp."] .snm')).toHaveText(['Notes', 'com.tinyspeck.slackmacgap']);
  await expect(list.locator('[data-row="macApp.com.apple.Notes"]')).toContainText('Apple · com.apple.Notes');
  await expect(list.locator('input, select')).toHaveCount(0); // a plain list: nothing to set per app
  await list.getByRole('button', { name: 'Remove Notes' }).click();
  await list.getByRole('button', { name: 'Remove com.tinyspeck.slackmacgap' }).click();
  await expect(list).toContainText('No apps yet. An agent’s first request adds one.');
  expect(sent.filter((r) => r.op === 'hands_app_revoke').map((r) => r.bundle_id)).toEqual(['com.apple.Notes', 'com.tinyspeck.slackmacgap']);
});

test('accessibility_is_the_only_permission_hands_asks_for', async ({ app, core }) => {
  core.shell(core.project('demo'), 'alpha');
  await app.addInitScript(() => {
    const w = window as unknown as { __opened: unknown[]; __TAURI_INTERNALS__: unknown };
    w.__opened = [];
    w.__TAURI_INTERNALS__ = {
      invoke: (cmd: string, args?: { url?: string }) => {
        if (cmd === 'plugin:opener|open_url') w.__opened.push(args?.url);
        return Promise.resolve(cmd === 'permission_status' ? { full_disk: true, volumes: 'granted' } : null);
      },
      transformCallback: () => 0,
      metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main', windowLabel: 'main' } },
    };
  });
  let status = { type: 'hands_status', available: false, granted_apps: [] as string[] };
  await wire(app, () => {}, (r) => (r.op === 'hands_status' ? { Ok: status } : undefined));
  await openWindow(app);
  await openSettings(app);
  await goPage(app, 'permissions');
  const row = app.locator('[data-row="perm.accessibility"]');
  const chip = row.locator('.chip');
  await expect(chip).toHaveText('Unknown'); // the helper does not run, so nothing can read it
  await expect(row).toContainText('Turn on Nunchiro Hands in that list. This page updates by itself.');
  status = { ...status, available: true };
  await expect(chip).toHaveText('Not granted');
  await expect(chip).toHaveClass(/\berr\b/);
  await row.getByRole('button', { name: 'Open Accessibility settings' }).click();
  await expect.poll(() => app.evaluate(() => (window as unknown as { __opened: unknown[] }).__opened)).toEqual(['x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility']);
  status = { ...status, granted_apps: ['accessibility'] };
  await expect(chip).toHaveText('Granted');
  await expect(row).not.toContainText('Turn on Nunchiro Hands');
  // One row in its section, and no word about recording the screen anywhere on the page.
  await expect(app.getByRole('region', { name: 'Control Mac apps' }).locator('.srow')).toHaveCount(1);
  await expect(app.locator('.settings')).not.toContainText(/screen recording/i);
});
