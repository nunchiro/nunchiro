// Lead structure m5 F3 (mockup docs/design/lead-structure-m5/index.html, F3): the Digest. The core builds the page
// (digest.rs, its unit tests); here the window: Home's Digest row opens the page with no bot; a kind moved to the Digest
// is a line there and no card in Decisions, until the user sets its group back to Card in Settings > General; a new
// schedule an agent proposes stays a card. The core's refusal of an agent's switch and the retry are core tests.
import { expect, openWindow, test } from './fixtures';
import { owner } from './leader-990';
import { closeSettings, openSettings } from './settings-modal';

const item = (id: string, text: string, own: object) => ({ id, session_id: 's', scope: 'owner', kind: 'owner', text, choices: [], sources: ['owner'], observed_at: Date.now() - 60_000, actionable: true, reconciled: false, hook_event_id: null, owner: own });

test('digest_no_bot: Home has a Digest row with no bot while something is new; it opens the page the core counts', async ({ app, core }) => {
  core.shell(core.project('alpha'), 'a1');
  // The page is the core's (no bot here); one line is the proxy's, as a schedule run would write it.
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.response?.Ok?.type === 'daily') msg.response.Ok.digest.lines.push({ at: Date.now() - 60_000, group: 'schedules', text: 'Schedule ran: Release notes' });
      ws.send(msg ? JSON.stringify(msg) : m);
    });
    ws.onMessage((m) => server.send(m));
  });
  await openWindow(app, {}, core);
  const row = app.locator('[data-digest-row]');
  await expect(row).toBeVisible();
  await row.click();
  const page = app.locator('.dgv');
  await expect(page.locator('.dg-h h2')).toHaveText('Digest');
  await expect(page).toContainText('counted by Nunchiro');
  await expect(page.locator('.dg-fig', { hasText: 'went wrong' }).locator('b')).toHaveText('0');
  await expect(page.locator('.dg-h .dg-m')).toContainText('counted by Nunchiro');
  await expect(page.getByRole('radiogroup', { name: 'Since' }).getByRole('radio', { name: 'Since you left' })).toBeChecked();
  await expect(page.locator('.dg-line')).toContainText('Schedule ran: Release notes');
  await expect(app.locator('[data-digest-tab]')).toHaveAttribute('aria-selected', 'true');
});

test('digest_lines_not_cards: a bot offer is a suggestion line, not a card, until Suggestions is set to Card; a proposed schedule stays a card', async ({ app, core }) => {
  const alpha = core.project('alpha');
  core.shell(alpha, 'a1');
  const offer = item('i-bot', 'make the bot Notes: release notes came back 3 times', { type: 'bot', name: 'Notes', job: 'Write release notes.', why: 'release notes came back 3 times', from: 'Dalsu', place: alpha });
  const docs = item('i-bot2', 'make the bot Docs: the docs came back twice', { type: 'bot', name: 'Docs', job: 'Write docs.', why: 'the docs came back twice', from: 'Dalsu', place: alpha });
  const add = item('i-add', 'add a schedule: Lister · Every day 9:00 AM', { type: 'schedule', change: 'add', run: { kind: 'claude', project: alpha, label: 'Lister' }, when: { at: '09:00', daily: true }, place: alpha, line: 'Lister · Every day 9:00 AM' });
  const answered: unknown[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    server.onMessage((m) => {
      if (typeof m !== 'string') return ws.send(m);
      const msg = JSON.parse(m);
      if (msg.event === 'snapshot') msg.owner_decisions = [...(msg.owner_decisions ?? []), offer, docs, add];
      // The page is the core's; its owner items are the proxy's, as the snapshot's.
      if (msg.response?.Ok?.type === 'daily') {
        const d = msg.response.Ok.digest;
        if (d.modes.suggestions !== 'card') d.lines.push({ at: offer.observed_at, group: 'suggestions', text: offer.text, place: alpha, item: offer.id, kind: 'bot' });
        if (d.modes.suggestions !== 'card') d.lines.push({ at: docs.observed_at, group: 'suggestions', text: docs.text, place: alpha, item: docs.id, kind: 'bot' });
        d.cards += 1;
      }
      ws.send(JSON.stringify(msg));
    });
    ws.onMessage((m) => {
      const r = typeof m === 'string' ? JSON.parse(m).request : null;
      if (r?.op === 'answer') return (answered.push(r), ws.send(JSON.stringify({ id: JSON.parse(m as string).id, response: { Ok: { type: 'ack' } } })));
      server.send(m);
    });
  });
  await openWindow(app, {}, core);
  await app.locator('#icon-decisions').click();
  await expect(app.locator('.dw [data-schedule-card="add"]')).toBeVisible();
  await expect(app.locator('.dw [data-bot-offer]')).toHaveCount(0);
  await app.locator('[data-digest-row]').click();
  const line = app.locator('.dgv .dg-line[data-kind="bot"]', { hasText: 'make the bot Notes' });
  await expect(line).toContainText('make the bot Notes');
  await expect(line.locator('.dg-a')).toHaveText(['Create', 'Not now']);
  await expect(app.locator('.dgv .dg-cards')).toHaveText('1 cards wait for you');
  // Not now answers the offer as its card's no did.
  await line.locator('[data-act="no"]').click();
  await expect.poll(() => answered.length).toBe(1);
  expect(answered[0]).toMatchObject({ item: 'i-bot', answer: { type: 'deny' } });
  // The user sets Suggestions back to Card: the offer is a card again.
  owner(core, { op: 'task', operation: 'digest-group', text: 'suggestions card' });
  await openSettings(app);
  const sec = app.locator('.settings section.dg-set');
  await expect(sec.getByRole('radiogroup', { name: 'Suggestions' }).getByRole('radio', { name: 'Card' })).toBeChecked();
  await expect(sec.locator('.dg-lock').first()).toHaveText('On · Settings › Assistants');
  await sec.getByRole('radiogroup', { name: 'Reviews' }).getByRole('radio', { name: 'Card' }).click();
  await expect.poll(() => owner(core, { op: 'task', operation: 'daily', text: '0' }).Ok.digest.modes.reviews).toBe('card');
  await sec.getByRole('radiogroup', { name: 'Reviews' }).getByRole('radio', { name: 'Digest' }).click();
  await closeSettings(app);
  // The icon toggles the widget: it is still open from the first look.
  if (!(await app.locator('.dw').isVisible())) await app.locator('#icon-decisions').click();
  // The offer answered above is gone; the other one is a card now.
  await expect(app.locator('.dw [data-bot-offer="Docs"]')).toBeVisible();
  owner(core, { op: 'task', operation: 'digest-group', text: 'suggestions digest' });
});
