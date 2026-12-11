// Witnessed Steps (app/src-tauri/src/browser/step.rs): before a click or a key runs, the agent's page script reads the
// control it would press from the live page. A commit (send, post, delete, confirm...) is not pressed and becomes a Step
// card; a control that can move money is Pay (the owner's hand, never a yes); anything else runs. The script runs here in
// a plain page as agent.rs runs it; the native view and the core are pinned by the Rust tests.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, openWindow, REPO, test } from './fixtures';
import { icon } from './d5b';

const script = fs.readFileSync(path.join(REPO, 'app/src-tauri/src/browser/snapshot.js'), 'utf8');
const op = (page: Page, request: object) =>
  page.evaluate(async ([body, a]) => JSON.parse(await new (Object.getPrototypeOf(async () => {}).constructor)('a', body)(a)), [script, JSON.stringify(request)] as const);

/** The witness of a click on the row whose label holds `word`, or of `key` on the focused element. */
async function witness(page: Page, word: string | null, key?: string) {
  const snapshot = await op(page, { op: 'snapshot' });
  const i = word === null ? null : snapshot.rows.find((r: { label: string }) => r.label.includes(word)).i;
  return op(page, { op: 'witness', i, key, doc: snapshot.doc });
}

test('witness_commit_words_make_a_step_and_other_controls_run', async ({ page }) => {
  await page.setContent(
    `<form><input aria-label=To value="mina@example.com"><textarea aria-label=Body>Hello</textarea><input type=password aria-label=Secret value=x><button>Send</button></form>
     <button>Show more</button><a href="#orders">Order history</a><form><input aria-label=Query><button>Search</button></form>`,
  );
  const send = await witness(page, 'Send');
  expect(send).toMatchObject({ commit: true, pay: false, label: 'Send' });
  // Plain fields only, as shown: never the password.
  expect(send.fields).toEqual([
    { label: 'To', value: 'mina@example.com' },
    { label: 'Body', value: 'Hello' },
  ]);
  expect(JSON.stringify(send)).not.toContain('Secret');
  expect(send.rect.w).toBeGreaterThan(0);
  expect((await witness(page, 'Show more')).commit).toBe(false);
  expect((await witness(page, 'Order history')).commit).toBe(false); // a link moves, it does not commit
  await page.getByLabel('Query').focus();
  expect((await witness(page, null, '\r')).commit).toBe(false); // Enter in a search form
  await page.getByLabel('To').focus();
  expect(await witness(page, null, '\r')).toMatchObject({ commit: true, label: 'Send' }); // Enter in the mail form
});

test('witness_state_changes_with_the_page', async ({ page }) => {
  await page.setContent(`<form><input aria-label=To value="a@example.com"><button>Delete account</button></form>`);
  const before = (await witness(page, 'Delete')).state;
  expect((await witness(page, 'Delete')).state).toBe(before);
  await page.getByLabel('To').fill('b@example.com');
  expect((await witness(page, 'Delete')).state).not.toBe(before);
});

test('witness_money_is_pay_and_fails_closed_on_payment_fields', async ({ page }) => {
  await page.setContent(`<button>Buy now</button><button>Send $50</button><button>Post</button>`);
  expect(await witness(page, 'Buy now')).toMatchObject({ commit: true, pay: true });
  expect(await witness(page, 'Send $50')).toMatchObject({ commit: true, pay: true });
  expect(await witness(page, 'Post')).toMatchObject({ commit: true, pay: false });
  // A page that holds a card field: any commit on it is Pay, and its submit commits whatever its words.
  await page.setContent(
    `<form><input aria-label=Name value=Mina><input aria-label=Card autocomplete=cc-number value=4111111111111111><button>Continue</button></form><button>Post</button>`,
  );
  const go = await witness(page, 'Continue');
  expect(go).toMatchObject({ commit: true, pay: true });
  expect(JSON.stringify(go.fields)).not.toContain('4111'); // a payment field is never listed
  expect((await witness(page, 'Post')).pay).toBe(true);
  // A wallet button on the page makes a commit Pay.
  await page.setContent(`<div class="apple-pay-button"></div><button>Confirm</button>`);
  expect(await witness(page, 'Confirm')).toMatchObject({ commit: true, pay: true });
});

// The cards, in a real window on a real core: the Step, Lease and pay cards are put into the snapshot frames here, the
// Step's picture read (`step_shot`) and every answer are caught on the socket and never sent on.
const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
const owner = (id: string, ask: object, text = '', after_reading?: string) => ({
  id, session_id: 's-bot', scope: 'owner', kind: 'owner', text, choices: [], sources: [], observed_at: Date.now(), actionable: true, owner: ask, after_reading,
});
async function wire(page: Page, cards: object[]) {
  const st = { answers: [] as Record<string, unknown>[], shots: [] as string[] };
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'answer') return (st.answers.push(f.request), ws.send(JSON.stringify({ id: f.id, response: { Ok: 'Ack' } })));
      if (f?.request?.op === 'step_shot') return (st.shots.push(f.request.sha), ws.send(JSON.stringify({ id: f.id, response: { Ok: { type: 'step_shot', png_b64: PNG } } })));
      server.send(m);
    });
    server.onMessage((m) => {
      if (typeof m !== 'string' || !m.includes('"event":"snapshot"')) return ws.send(m);
      const msg = JSON.parse(m);
      msg.owner_decisions = [...(msg.owner_decisions ?? []), ...cards];
      ws.send(JSON.stringify(msg));
    });
  });
  return st;
}
const STEP = owner('st1', {
  type: 'step', space: 's-bot', verb: { verb: 'click', index: 4 }, label: 'Send', url: 'https://mail.example.com/compose',
  fields: [{ label: 'To', value: 'mina@example.com' }], shot: 'ab'.repeat(32), state: 'cd'.repeat(32), note: 'Sending the weekly report',
}, 'let the bot click "Send" on this page', 'web');
const LEASE = owner('ls1', { type: 'lease', space: 's-bot', host: 'docs.example.com', note: 'tidying the outline' },
  'let the bot act on docs.example.com for up to 30 minutes and at most 20 actions, without sending, posting, deleting or paying (each of those still asks you); it ends when you take control');
const PAY = owner('py1', { type: 'handoff', space: 's-bot', reason: 'pay', label: 'Buy now', host: 'shop.example.com', link: 'https://shop.example.com/cart' }, 'pay by hand', 'mail');

test('step_lease_and_pay_cards_show_the_app_s_evidence_and_the_bot_apart', async ({ app }) => {
  const st = await wire(app, [STEP, LEASE, PAY]);
  await openWindow(app);
  await icon(app, 'right', 'Decisions').click();
  const step = app.locator('[data-step="s-bot"]');
  await expect(step).toContainText('Step · click “Send”');
  await expect(step.locator('.sc-seen')).toContainText('mina@example.com');
  await expect(step.locator('.sc-seen')).toContainText('https://mail.example.com/compose');
  await expect(step.locator('.sc-seen')).not.toContainText('weekly report'); // the bot's line is never part of the evidence
  await expect(step.locator('.sc-bot')).toHaveText('The bot says: Sending the weekly report');
  await expect(step.locator('img.sc-shot')).toHaveAttribute('src', `data:image/png;base64,${PNG}`);
  expect(st.shots).toEqual(['ab'.repeat(32)]);
  await expect(step).toContainText('after reading: web');
  await expect(step).toContainText(/Counts as No in (29|30) min/);
  // A click or Enter on the held yes answers nothing; holding it allows the step once.
  const hold = step.locator('[data-act="hold-yes"]');
  await hold.click();
  await hold.focus();
  await app.keyboard.press('Enter');
  await app.waitForTimeout(300);
  expect(st.answers).toEqual([]);
  await hold.hover();
  await app.mouse.down();
  await expect.poll(() => st.answers.length, { timeout: 4000 }).toBe(1);
  await app.mouse.up();
  expect(st.answers[0]).toMatchObject({ item: 'st1', answer: { type: 'allow_once' }, confirmed: true });

  const lease = app.locator('[data-lease="s-bot"]');
  await expect(lease).toContainText('at most 20 actions, without sending, posting, deleting or paying');
  await expect(lease.locator('.sc-bot')).toHaveText('The bot says: tidying the outline');
  await expect(lease.locator('.dc-after')).toHaveCount(0); // a session that read nothing outside says nothing

  const pay = app.locator('[data-handoff="pay"]');
  await expect(pay).toContainText('Pay by hand · shop.example.com');
  await expect(pay).toContainText('after reading: mail');
  await expect(pay.locator('a[data-act="open-page"]')).toHaveAttribute('href', 'https://shop.example.com/cart');
  await expect(pay.getByRole('button')).toHaveText(['Close']); // no yes on the card
  await pay.getByRole('button', { name: 'Close' }).click();
  await expect.poll(() => st.answers.at(-1)).toMatchObject({ item: 'py1', answer: { type: 'deny' } });
});
