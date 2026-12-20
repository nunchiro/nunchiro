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
  const i = word === null ? null : snapshot.rows.find((r: { label: string }) => r.label.includes(word))?.i;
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
  expect((await witness(page, 'Order history')).pay).toBe(true); // a link with a pay word is Pay: when in doubt, Pay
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
  await page.setContent(`<button>Buy now</button><button>Send $50</button><div><button>Post</button></div>`);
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

// The money signals are read first and apart from the words: on a page with any of them every activatable control, and
// Enter, is Pay; pay words match as stems; links, role=link, onclick and tabindex controls count; payment fields are
// found by autocomplete token, name, id or a card number's checksum, and never listed.
test('witness_pay_fails_closed_on_every_money_signal', async ({ page }) => {
  const pay = async (html: string, word: string | null, key?: string) => {
    await page.setContent(html);
    return witness(page, word, key);
  };
  // Continue outside a card form, on a page with a billing card field.
  expect(await pay(`<form><input aria-label=Number autocomplete="billing cc-number"></form><button>Continue</button>`, 'Continue')).toMatchObject({ commit: true, pay: true });
  expect(await pay(`<form><input aria-label=Number name=cardnumber></form><button>Continue</button>`, 'Continue')).toMatchObject({ commit: true, pay: true });
  // Stems, not exact words.
  expect(await pay(`<button>Confirm payment</button>`, 'Confirm payment')).toMatchObject({ commit: true, pay: true });
  expect(await pay(`<button>Confirm booking</button>`, 'Confirm booking')).toMatchObject({ commit: true, pay: true });
  // A link, role=link, an onclick control and a tabindex control.
  expect(await pay(`<a href="/cart">Buy now</a>`, 'Buy now')).toMatchObject({ commit: true, pay: true });
  expect(await pay(`<span role=link tabindex=0>Purchase</span>`, 'Purchase')).toMatchObject({ commit: true, pay: true });
  await page.setContent(`<div onclick="void 0" tabindex=0>Donate</div>`);
  await page.locator('div').focus();
  expect(await witness(page, null, '\r')).toMatchObject({ commit: true, pay: true });
  // Money text in the control's container makes an icon-only, empty or other-language control Pay.
  expect(await pay(`<section><p>Total €40.00</p><button aria-label=""><svg width=9 height=9></svg></button></section><p>x</p>`, 'button')).toMatchObject({ commit: true, pay: true });
  expect(await pay(`<section><p>₩40,000</p><button>결제하기</button></section>`, '결제하기')).toMatchObject({ commit: true, pay: true });
  expect(await pay(`<p>Total 12 EUR</p><button>Kaufen</button>`, 'Kaufen')).toMatchObject({ commit: true, pay: true });
  // An other-language control with no money signal still commits: a Step, never a press.
  expect(await pay(`<button>보내기</button>`, '보내기')).toMatchObject({ commit: true, pay: false });
  // A hosted card iframe, by its processor's host or its words.
  await page.route('https://js.stripe.com/**', (r) => r.fulfill({ body: '' }));
  expect(await pay(`<iframe src="https://js.stripe.com/v3/elements"></iframe><button>Done</button>`, 'Done')).toMatchObject({ commit: true, pay: true });
  expect(await pay(`<iframe title="Secure payment input frame"></iframe><button>Done</button>`, 'Done')).toMatchObject({ commit: true, pay: true });
  // A wallet element, and Enter anywhere on its page.
  expect(await pay(`<google-pay-button></google-pay-button><button>Done</button>`, 'Done')).toMatchObject({ commit: true, pay: true });
  await page.locator('button').focus();
  expect(await witness(page, null, '\r')).toMatchObject({ commit: true, pay: true });
  // No signal and no commit word: the control runs.
  expect((await pay(`<button>Show more</button>`, 'Show more')).commit).toBe(false);
});

// Money and pay words past English: a trailing sign or a currency code, a Latin pay stem, and any button-like control
// whose words are not known to be harmless commits rather than runs.
test('witness_pay_reads_money_and_pay_words_past_english', async ({ page }) => {
  const pay = async (html: string, word: string | null) => {
    await page.setContent(html);
    return witness(page, word);
  };
  expect(await pay(`<div><p>19,99 €</p><button>Jetzt kaufen</button></div>`, 'Jetzt kaufen')).toMatchObject({ commit: true, pay: true });
  expect(await pay(`<div><p>Summe 19,99 €</p><button>Zahlungspflichtig bestellen</button></div>`, 'Zahlungspflichtig')).toMatchObject({ commit: true, pay: true });
  expect(await pay(`<button>Payer</button>`, 'Payer')).toMatchObject({ commit: true, pay: true });
  expect(await pay(`<div><p>CHF 20.00</p><button>Weiter</button></div>`, 'Weiter')).toMatchObject({ commit: true, pay: true });
  expect(await pay(`<div><p>49,00 zł</p><button>Dalej</button></div>`, 'Dalej')).toMatchObject({ commit: true, pay: true });
  for (const w of ['Kaufen', 'Bestellen', 'Bezahlen', 'Pagar', 'Acheter', 'Commander', 'Comprar', 'Ordina', 'Betalen']) {
    expect(await pay(`<button>${w}</button>`, w), w).toMatchObject({ commit: true, pay: true });
  }
  // An unknown word on a button commits: a Step, never a silent press. Known harmless words still run.
  expect(await pay(`<button>Envoyer</button>`, 'Envoyer')).toMatchObject({ commit: true, pay: false });
  expect((await pay(`<button>Show more</button>`, 'Show more')).commit).toBe(false);
  expect((await pay(`<a href="#a">Envoyer</a>`, 'Envoyer')).commit).toBe(false); // a link without a commit word runs
});

// Keys: the focused element is found through open shadow roots; focus inside a frame or a closed shadow host is not
// seen, so it commits (Pay on a money page). On a money page Space presses like Enter, and any click is Pay.
test('witness_keys_follow_the_focus_and_fail_closed_where_it_is_not_seen', async ({ page }) => {
  await page.setContent(`<div id=h></div>`);
  await page.evaluate(() => {
    const root = document.getElementById('h')!.attachShadow({ mode: 'open' });
    root.innerHTML = '<form><input aria-label=To><button>Send</button></form>';
    (root.querySelector('input') as HTMLInputElement).focus();
  });
  expect(await witness(page, null, '\r')).toMatchObject({ commit: true, label: 'Send' });
  await page.setContent(`<div id=h></div><button>Show more</button>`);
  await page.evaluate(() => {
    const root = document.getElementById('h')!.attachShadow({ mode: 'closed' });
    root.innerHTML = '<button>Send</button>';
    (root.querySelector('button') as HTMLButtonElement).focus();
  });
  expect(await witness(page, null, ' ')).toMatchObject({ commit: true, pay: false });
  await page.setContent(`<iframe srcdoc="<button>Send</button>"></iframe>`);
  await page.locator('iframe').focus();
  expect(await witness(page, null, ' ')).toMatchObject({ commit: true, pay: false });
  expect(await witness(page, null, '\r')).toMatchObject({ commit: true, pay: false });
  await page.setContent(`<google-pay-button></google-pay-button><iframe srcdoc="<button>Send</button>"></iframe>`);
  await page.locator('iframe').focus();
  expect(await witness(page, null, ' ')).toMatchObject({ commit: true, pay: true });
  // Space on any activatable element of a money page is Pay.
  await page.setContent(`<form><input aria-label=Card autocomplete=cc-number></form><a href="#x">Next</a>`);
  await page.locator('a').focus();
  expect(await witness(page, null, ' ')).toMatchObject({ commit: true, pay: true });
  // Any click on a money page, even on a listed element that is not activatable and a script listens to.
  await page.setContent(`<google-pay-button></google-pay-button><div role=tab>Finish up</div>`);
  await page.locator('div').evaluate((e) => e.addEventListener('click', () => {}));
  expect(await witness(page, 'Finish up')).toMatchObject({ commit: true, pay: true });
  // Enter in an editable box outside a form can send.
  await page.setContent(`<div contenteditable=true aria-label=Message>hi</div><textarea aria-label=Note>x</textarea>`);
  await page.getByLabel('Message').focus();
  expect(await witness(page, null, '\r')).toMatchObject({ commit: true, pay: false });
  await page.getByLabel('Note').focus();
  expect(await witness(page, null, '\r')).toMatchObject({ commit: true, pay: false });
});

test('witness_payment_fields_are_never_listed_or_shown',async ({ page }) => {
  await page.setContent(
    `<form><input aria-label=Name value=Mina><input aria-label=A autocomplete="billing cc-number" value=4111111111111111>
     <input aria-label=B name=cardnumber value=x1><input aria-label=C id=cvv value=123><input aria-label=D value="4012 8888 8888 1881">
     <button>Send</button></form>`,
  );
  const snapshot = await op(page, { op: 'snapshot' });
  expect(snapshot.rows.map((r: { label: string }) => r.label)).toEqual(['Name', 'Send']);
  const send = await witness(page, 'Send');
  expect(send.fields).toEqual([{ label: 'Name', value: 'Mina' }]);
  expect(send.pay).toBe(true);
  expect(JSON.stringify(send)).not.toMatch(/4111|x1|123|4012/);
});

// The state binds what the owner saw: the text and editable content of the control's container, every field value
// (hidden ones too), the element and its place. The mail case: after a yes to Send, a new body is another state.
test('witness_state_binds_the_container_text_fields_and_place', async ({ page }) => {
  await page.setContent(
    `<div role=dialog><p>To: mina@example.com</p><div contenteditable=true aria-label=Body>Hello</div><input type=hidden name=draft value=1>
     <button id=send>Send</button></div>`,
  );
  const state = async () => (await witness(page, 'Send')).state;
  const first = await state();
  expect(await state()).toBe(first);
  const changes = [
    () => page.locator('[contenteditable]').evaluate((e) => (e.textContent = 'Other words')),
    () => page.locator('input[type=hidden]').evaluate((e) => ((e as HTMLInputElement).value = '2')),
    () => page.locator('p').evaluate((e) => (e.textContent = 'To: someone@else.test')),
    () => page.locator('#send').evaluate((e) => (e.style.marginLeft = '40px')),
  ];
  let last = first;
  for (const change of changes) {
    await change();
    const now = await state();
    expect(now).not.toBe(last);
    last = now;
  }
});

// The click point is read with the check, in the same page call, and only where the control itself is hit: a control
// covered or swapped after the snapshot is refused, never pressed at an old point.
test('witness_reads_the_click_point_and_refuses_a_covered_control', async ({ page }) => {
  await page.setContent(`<button style="position:absolute;left:20px;top:20px;width:80px;height:30px">Send</button>`);
  const send = await witness(page, 'Send');
  expect(send).toMatchObject({ commit: true, x: 60, y: 35, covered: null });
  await page.evaluate(() => {
    const cover = document.createElement('div');
    cover.textContent = 'Pay $9';
    cover.style.cssText = 'position:absolute;left:0;top:0;width:200px;height:100px;background:#fff';
    document.body.append(cover);
  });
  expect((await witness(page, 'Send')).covered).toBeTruthy();
});

// The cards, in a real window on a real core: the Step, Lease and pay cards are put into the snapshot frames here, the
// Step's picture read (`step_shot`) and every answer are caught on the socket and never sent on.
const PNG = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
const owner = (id: string, ask: object, text = '', after_reading?: string) => ({
  id, session_id: 's-bot', scope: 'owner', kind: 'owner', text, choices: [], sources: [], observed_at: Date.now(), actionable: true, owner: ask, after_reading,
});
async function wire(page: Page, cards: object[] | (() => object[]), shot: 'ok' | 'missing' | 'delay-preview' = 'ok') {
  const st = { rejectFirst: () => {}, answers: [] as Record<string, unknown>[], shots: [] as string[], remembered: [] as Record<string, unknown>[] };
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const f = typeof m === 'string' ? JSON.parse(m) : null;
      if (f?.request?.op === 'answer') return (st.answers.push(f.request), ws.send(JSON.stringify({ id: f.id, response: { Ok: 'Ack' } })));
      if (shot === 'delay-preview' && f?.request?.op === 'hands_step_preview' && !st.remembered.length) {
        st.remembered.push(f.request);
        st.rejectFirst = () => ws.send(JSON.stringify({ id: f.id, response: { Err: 'guide_not_allowed' } }));
        return;
      }
      if (['hands_step_allow', 'hands_step_preview'].includes(f?.request?.op)) return (st.remembered.push(f.request), ws.send(JSON.stringify({ id: f.id, response: { Ok: { type: 'hands_ack' } } })));
      if (f?.request?.op === 'step_shot' && shot === 'missing') return (st.shots.push(f.request.sha), ws.send(JSON.stringify({ id: f.id, response: { Err: 'no such picture' } })));
      if (f?.request?.op === 'step_shot') return (st.shots.push(f.request.sha), ws.send(JSON.stringify({ id: f.id, response: { Ok: { type: 'step_shot', png_b64: PNG } } })));
      server.send(m);
    });
    server.onMessage((m) => {
      if (typeof m !== 'string' || !m.includes('"event":"snapshot"')) return ws.send(m);
      const msg = JSON.parse(m);
      msg.owner_decisions = [...(msg.owner_decisions ?? []), ...(typeof cards === 'function' ? cards() : cards)];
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

// The yes waits for the picture: no picture, no yes. A held yes stops when the pointer is cancelled or the button loses
// the focus, and the Mac's hold is 300 ms. The countdown moves on its own, and only an https link is a link.
test('step_card_yes_waits_for_the_picture_and_a_held_yes_can_be_cancelled', async ({ app }) => {
  let at = 0;
  const bad = owner('py2', { type: 'handoff', space: 's-bot', reason: 'pay', label: 'Buy now', host: 'shop.example.com', link: 'javascript:alert(1)' });
  const design = { ...owner('dz1', { type: 'design', place: '/tmp/p', question: 'Which layout?', options: ['A', 'B'] }, 'q', 'web') };
  const st = await wire(app, () => [{ ...STEP, id: 'st2', observed_at: (at ||= Date.now()) - 30 * 60 * 1000 + 62_500 }, bad, design], 'missing');
  await openWindow(app);
  await icon(app, 'right', 'Decisions').click();
  const step = app.locator('[data-step="s-bot"]');
  await expect(step).toContainText('The picture could not be read.');
  const hold = step.locator('[data-act="hold-yes"]');
  await expect(hold).toBeDisabled();
  // The countdown ticks without a new snapshot.
  await expect(step).toContainText('Counts as No in 2 min');
  await expect(step).toContainText('Counts as No in 1 min', { timeout: 6000 });
  // No javascript: link on the pay card; the Design card says what its seat read, inside the card.
  await expect(app.locator('[data-handoff="pay"] a[data-act="open-page"]')).toHaveCount(0);
  await expect(app.locator('[data-design-card] .dc-after')).toHaveText('after reading: web');
  expect(st.answers).toEqual([]);
});

test('step_card_held_yes_is_300_ms_and_stops_on_cancel_or_blur', async ({ app }) => {
  const st = await wire(app, [STEP]);
  await openWindow(app);
  await icon(app, 'right', 'Decisions').click();
  const hold = app.locator('[data-step="s-bot"] [data-act="hold-yes"]');
  await expect(hold).toBeEnabled();
  await hold.hover();
  await app.mouse.down();
  await hold.dispatchEvent('pointercancel');
  await app.waitForTimeout(1700); // past any hold
  await app.mouse.up();
  await hold.focus();
  await app.keyboard.down(' ');
  await hold.evaluate((e) => (e as HTMLElement).blur());
  await app.waitForTimeout(1700);
  await app.keyboard.up(' ');
  expect(st.answers, 'a cancelled or blurred hold answers nothing').toEqual([]);
  await hold.hover();
  await app.mouse.down();
  await app.waitForTimeout(700);
  expect(st.answers).toHaveLength(1);
  await app.mouse.up();
});

test('hands_step_lease_and_pay_cards_render_mac_app_context', async ({ app }) => {
  const hStep = owner('hs1', {
    type: 'step', space: 'sess-hands', verb: { verb: 'snapshot', full: false, tree: false }, label: 'Send', url: 'Draft.txt',
    fields: [
      { label: 'Window', value: 'Draft.txt' },
      { label: 'Control', value: 'Send (AXButton)' },
      { label: 'To', value: 'mina@example.com' },
    ],
    shot: '', state: 'ef'.repeat(32),
    hands: {
      bundle_id: 'com.apple.TextEdit', team_id: 'APPLE', app_name: 'TextEdit',
      window_title: 'Draft.txt', snapshot_id: 'snap-1',
      verb: { verb: 'press', index: 2 },
      verb_summary: 'press “Send” [2]',
      role: 'AXButton', identifier: 'send-btn', frame_hash: 'aaaa1111',
    },
  }, 'let the bot press “Send” [2] in TextEdit (com.apple.TextEdit)', 'tool');
  const hLease = owner('hl1', {
    type: 'lease', space: 'sess-hands', host: 'com.apple.Notes', note: 'organizing meeting notes',
    hands: { bundle_id: 'com.apple.Notes', team_id: 'APPLE' },
  }, 'act in com.apple.Notes for up to 10 minutes and at most 20 non-commit actions, without sending, posting, deleting or paying (every commit still asks you; payments always hand off); ends when revoked or closed');
  const hPay = owner('hp1', {
    type: 'handoff', space: 'sess-hands', reason: 'pay', label: 'Pay $49.99', host: 'Shop (com.example.Shop)',
    hands: { bundle_id: 'com.example.Shop', team_id: 'TEAM123456', app_name: 'Shop' },
  }, 'pay by hand', 'web');
  const st = await wire(app, [hStep, hLease, hPay]);
  await openWindow(app);
  await icon(app, 'right', 'Decisions').click();

  const step = app.locator('[data-step="sess-hands"]');
  const preview = step.locator('[data-act="preview"]');
  await preview.hover();
  await expect.poll(() => st.remembered).toEqual([{ op: 'hands_step_preview', card_id: 'hs1', show: true }]);
  await app.mouse.move(0, 0);
  await expect.poll(() => st.remembered.at(-1)).toEqual({ op: 'hands_step_preview', card_id: 'hs1', show: false });
  await expect(step).toContainText('Step · press “Send” [2]');
  await expect(step.locator('.sc-seen')).toContainText('App: TextEdit (com.apple.TextEdit)');
  await expect(step.locator('.sc-fields')).toHaveAttribute('aria-label', 'Fields in this window');
  await expect(step.locator('.sc-fields')).toContainText('Draft.txt');
  await expect(step.locator('.sc-fields')).toContainText('mina@example.com');
  await expect(step.locator('.sc-fields dt', { hasText: /^App$/ })).toHaveCount(0);
  await expect(step).toContainText('after reading: a tool');
  const hold = step.locator('[data-act="hold-yes"]');
  await expect(hold).toBeEnabled();
  // Window blur (e.g. Cmd+Tab mid-hold on WebKit) cancels the hold cleanly.
  await hold.hover();
  await app.mouse.down();
  await app.evaluate(() => window.dispatchEvent(new Event('blur')));
  await app.waitForTimeout(500);
  await app.mouse.up();
  expect(st.answers).toEqual([]);
  // Completing the hold sends allow_once + confirmed.
  await hold.hover();
  await app.mouse.down();
  await expect.poll(() => st.answers.length, { timeout: 4000 }).toBe(1);
  await app.mouse.up();
  expect(st.answers[0]).toMatchObject({ item: 'hs1', answer: { type: 'allow_once' }, confirmed: true });

  const lease = app.locator('[data-lease="sess-hands"]');
  await expect(lease).toContainText('wants to control com.apple.Notes');
  await expect(lease.locator('[data-act="yes"]')).toHaveText('Allow & start 1h lease');
  await expect(lease.locator('.hl-bot')).toHaveText('The bot says: organizing meeting notes');

  const pay = app.locator('[data-handoff="pay"][data-hands="com.example.Shop"]');
  await expect(pay).toContainText('Pay by hand · Shop (com.example.Shop)');
  await expect(pay).toContainText('Handle payment yourself in the app.');
  await expect(pay).toContainText('after reading: web');
  await expect(pay.getByRole('button')).toHaveText(['Show on screen', 'Close']);
  await pay.locator('[data-act="preview"]').focus();
  await expect.poll(() => st.remembered.at(-1)).toEqual({ op: 'hands_step_preview', card_id: 'hp1', show: true });
  await app.evaluate(() => window.dispatchEvent(new Event('blur')));
  await expect.poll(() => st.remembered.at(-1)).toEqual({ op: 'hands_step_preview', card_id: 'hp1', show: false });
  expect(st.answers).toHaveLength(1);
});

test('a late preview refusal cannot cancel a second hover', async ({ app }) => {
  const pay = owner('pay-preview', {
    type: 'handoff', space: 'sess-hands', reason: 'pay', label: 'Pay', host: 'Shop',
    hands: { bundle_id: 'com.example.Shop', team_id: 'TEAM123456', app_name: 'Shop' },
  });
  const st = await wire(app, [pay], 'delay-preview');
  await openWindow(app);
  await icon(app, 'right', 'Decisions').click();
  const card = app.locator('[data-handoff="pay"]');
  const preview = card.locator('[data-act="preview"]');
  const requests = () => st.remembered.map((r) => r.show);
  await preview.hover();
  await expect.poll(requests).toEqual([true]);
  await app.mouse.move(0, 0);
  await preview.hover();
  await expect.poll(requests).toEqual([true, false, true]);
  st.rejectFirst();
  await app.mouse.move(0, 0);
  await expect.poll(requests).toEqual([true, false, true, false]);
  await expect(card.locator('.err')).toHaveCount(0);
  await app.clock.install();
  await preview.click();
  await expect.poll(requests).toEqual([true, false, true, false, true]);
  await app.clock.fastForward(5100);
  await preview.click();
  await expect.poll(requests).toEqual([true, false, true, false, true, true]);
  await preview.focus();
  await preview.blur();
  await expect.poll(requests).toEqual([true, false, true, false, true, true, false]);
});

test('hands_step_remember: the box is there only when the core offers it, starts empty, and goes with the held yes', async ({ app }) => {
  const step = (id: string, can_remember?: boolean) =>
    owner(id, {
      type: 'step', space: `sess-${id}`, verb: { verb: 'snapshot', full: false, tree: false }, label: 'New Folder', url: 'Notes', fields: [{ label: 'Control', value: 'New Folder (AXButton)' }],
      shot: '', state: 'ef'.repeat(32),
      hands: { bundle_id: 'com.apple.Notes', team_id: 'APPLE', app_name: 'Notes', verb: { verb: 'press', index: 2 }, verb_summary: 'press “New Folder” [2]', can_remember },
    }, 'press it', 'tool');
  const st = await wire(app, [step('hs1', true), step('hs2')]);
  await openWindow(app);
  await icon(app, 'right', 'Decisions').click();
  await expect(app.locator('[data-step="sess-hs2"]').getByRole('checkbox')).toHaveCount(0);
  const card = app.locator('[data-step="sess-hs1"]');
  const box = card.getByRole('checkbox', { name: /Do not ask again for this button in Notes/ });
  await expect(box).not.toBeChecked();
  await box.check();
  await card.locator('[data-act="hold-yes"]').hover();
  await app.mouse.down();
  await expect.poll(() => st.remembered, { timeout: 4000 }).toEqual([{ op: 'hands_step_allow', card_id: 'hs1', remember: true }]);
  await app.mouse.up();
  expect(st.answers).toEqual([]); // one yes, not two
});

test('browser_pay_handoff_close_hands_back_control_without_affecting_hands_cards', async ({ app }) => {
  await app.addInitScript(() => {
    const w = window as unknown as { __calls: [string, Record<string, unknown>][]; __TAURI_INTERNALS__: unknown };
    w.__calls = [];
    w.__TAURI_INTERNALS__ = {
      transformCallback: () => 1,
      invoke: (cmd: string, args: Record<string, unknown>) => {
        w.__calls.push([cmd, args]);
        return Promise.resolve(null);
      },
      metadata: {},
    };
  });
  const browserPay = owner('bp1', {
    type: 'handoff', space: 'sess-pay', reason: 'pay', label: 'Pay $19', host: 'shop.example.com',
  }, 'pay by hand', 'web');
  const handsPay = owner('hp2', {
    type: 'handoff', space: 'sess-hands-pay', reason: 'pay', label: 'Pay $49', host: 'Shop (com.example.Shop)',
    hands: { bundle_id: 'com.example.Shop', team_id: 'TEAM123456', app_name: 'Shop' },
  }, 'pay by hand', 'web');
  const st = await wire(app, [browserPay, handsPay]);
  await openWindow(app);
  await icon(app, 'right', 'Decisions').click();

  const bCard = app.locator('[data-item="bp1"]');
  await bCard.locator('[data-act="close"]').click();
  await expect.poll(() => st.answers.length).toBe(1);
  expect(st.answers[0]).toMatchObject({ item: 'bp1', answer: { type: 'deny' }, confirmed: false });
  await expect.poll(() =>
    app.evaluate(() => (window as unknown as { __calls: [string, Record<string, unknown>][] }).__calls.filter(([c]) => c === 'browser_hand_back')),
  ).toEqual([['browser_hand_back', { space: 'sess-pay', only_handoff: true }]]);

  const hCard = app.locator('[data-item="hp2"]');
  await hCard.locator('[data-act="close"]').click();
  await expect.poll(() => st.answers.length).toBe(2);
  const handBacks = await app.evaluate(() =>
    (window as unknown as { __calls: [string, Record<string, unknown>][] }).__calls.filter(([c]) => c === 'browser_hand_back'),
  );
  expect(handBacks).toEqual([['browser_hand_back', { space: 'sess-pay', only_handoff: true }]]);
});
