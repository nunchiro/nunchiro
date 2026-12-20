// Needs you tray (Desktop), placed above the composer: zero layout/scroll shift,
// typing deferral, review stash round-trip (draft + cursor selection), frozen order,
// child session lineage (`Lead ▸ child`), and retirement of `strip: off | signal`.
import type { Page } from '@playwright/test';
import { expect, openWindow, stripAbove, test, type Core } from './fixtures';
import { append, chat, openChat, rec, test as chatTest } from './fixtures/chat/harness';
import { injectPending, item } from './agent-pane';
import { openSettings } from './settings-modal';
import { goPage } from './settings-nav';

test.beforeEach(({ core }) => stripAbove(core));

const agent = (core: Core, label: string) => core.agent(core.project('agents'), label, 'never-created');
const openTab = async (page: Page, id: string) => {
  await page.locator(`.tab[data-tab="${id}"]`).click();
  await expect(page.locator(`.chat[data-session="${id}"]`)).toBeVisible();
};
const tray = (page: Page) => page.locator('[data-needs-you-tray]');

chatTest('fixed_geometry_above_composer: 0px layout and scroll shift on arrival and clear', async ({ page, chatCore }) => {
  stripAbove(chatCore);
  const s = chatCore.chat();
  const other = chatCore.chat();
  append(s.file, ...Array.from({ length: 60 }, (_, i) => (i % 2 ? rec.assistant(`reply line ${i}`) : rec.user(`prompt line ${i}`))));
  const state = await injectPending(page);
  await openChat(page, s.id);
  await expect(chat(page, s.id).getByText('reply line 59')).toBeVisible();

  const scroller = chat(page, s.id).locator('.cscroll');
  await scroller.evaluate((el) => (el.scrollTop = 180));
  const readGeo = () =>
    page.evaluate((sid) => {
      const box = (sel: string) => {
        const r = document.querySelector(sel)?.getBoundingClientRect();
        return r ? { x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) } : null;
      };
      const sc = document.querySelector<HTMLElement>(`.chat[data-session="${sid}"] .cscroll`)!;
      return {
        tray: box('[data-needs-you-tray]'),
        composer: box('.sview-composer'),
        textarea: box('#composer'),
        scrollTop: Math.round(sc.scrollTop),
        clientHeight: Math.round(sc.clientHeight),
      };
    }, s.id);

  // Reserved calm slot sits directly above the composer even when 0 items wait.
  await expect(tray(page)).toBeVisible();
  await expect(tray(page)).toContainText('Nothing needs you');
  const before = await readGeo();
  expect(before.tray).not.toBeNull();
  expect(before.tray!.h).toBeGreaterThanOrEqual(24);
  expect(before.tray!.y + before.tray!.h).toBeLessThanOrEqual(before.composer!.y + 2);

  // Arrival changes content only: 0px geometry change, 0px scroll shift.
  state.items[other.id] = [{ ...item(other.id, 'permission', ['hook']), text: 'Run npm test?', actionable: true }];
  state.push();
  await expect(tray(page).locator('.qcard[data-item]')).toHaveCount(1, { timeout: 10_000 });
  const arrived = await readGeo();
  expect(arrived.tray).toEqual(before.tray);
  expect(arrived.composer).toEqual(before.composer);
  expect(arrived.textarea).toEqual(before.textarea);
  expect(arrived.scrollTop).toBe(before.scrollTop);
  expect(arrived.clientHeight).toBe(before.clientHeight);

  // Clearing returns to quiet reserved slot with 0px geometry/scroll shift.
  state.items[other.id] = [];
  state.push();
  await expect(tray(page).locator('.qcard')).toHaveCount(0, { timeout: 10_000 });
  await expect(tray(page)).toContainText('Nothing needs you');
  const cleared = await readGeo();
  expect(cleared.tray).toEqual(before.tray);
  expect(cleared.composer).toEqual(before.composer);
  expect(cleared.textarea).toEqual(before.textarea);
  expect(cleared.scrollTop).toBe(before.scrollTop);
  expect(cleared.clientHeight).toBe(before.clientHeight);
});

test('typing_deferral_no_focus_or_selection_theft: arriving asks defer docked card and keep focus, draft, selection, geometry', async ({ app, core }) => {
  const a = agent(core, 'alpha');
  const b = agent(core, 'beta');
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);

  const box = app.locator('#composer');
  await box.click();
  await box.fill('implementing the feature');
  await box.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(13, 16));
  const beforeBox = await box.boundingBox();

  // Inject an ask on the active session AND on another session while typing.
  state.items[a.id] = [{ ...item(a.id, 'permission', ['hook']), text: 'Edit src/main.ts?', actionable: true }];
  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), text: 'Run tests?', actionable: true }];
  state.push();

  // Tray shows the arrival quietly; docked card stays deferred while typing.
  await expect(tray(app).locator('.qcard[data-item]')).toHaveCount(1, { timeout: 10_000 });
  await expect(app.locator('.composer .deccard.docked')).toHaveCount(0);

  // Active element, draft, selection, and composer geometry are completely untouched.
  const after = await app.evaluate(() => {
    const el = document.activeElement as HTMLTextAreaElement | null;
    return {
      id: el?.id ?? null,
      value: el?.value ?? null,
      start: el?.selectionStart ?? null,
      end: el?.selectionEnd ?? null,
    };
  });
  expect(after).toEqual({ id: 'composer', value: 'implementing the feature', start: 13, end: 16 });
  expect(await box.boundingBox()).toEqual(beforeBox);
});

test('composer_stash_round_trip: switching to review an ask stashes and restores draft and selection', async ({ app, core }) => {
  const a = agent(core, 'alpha');
  const b = agent(core, 'beta');
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);

  const box = app.locator('#composer');
  await box.click();
  await box.fill('draft for review switch');
  await box.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(6, 9));

  // Ask arrives in session b; click Open on the tray row to review it.
  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), text: 'Run lint?', actionable: true }];
  state.push();
  const card = tray(app).locator('.qcard[data-item]');
  await expect(card).toContainText('beta', { timeout: 10_000 });
  await card.locator('.qopen').click();

  // Session b opens for review; draft is stashed and Back to draft is available.
  await expect(app.locator(`.chat[data-session="${b.id}"]`)).toBeVisible();
  await expect(tray(app).locator('.qback')).toBeVisible();

  // Closing the review via Back to draft returns to session a with draft, selection, and focus restored.
  await tray(app).locator('.qback').click();
  await expect(app.locator(`.chat[data-session="${a.id}"]`)).toBeVisible();
  await expect.poll(() =>
    app.evaluate(() => {
      const el = document.getElementById('composer') as HTMLTextAreaElement | null;
      return {
        focused: document.activeElement === el,
        value: el?.value ?? '',
        start: el?.selectionStart ?? -1,
        end: el?.selectionEnd ?? -1,
      };
    }),
  ).toEqual({ focused: true, value: 'draft for review switch', start: 6, end: 9 });
});

test('frozen_order_appends_new_arrivals_to_tail: arrivals during review never reorder under pointer', async ({ app, core }) => {
  const a = agent(core, 'alpha');
  const b = agent(core, 'beta');
  const c = agent(core, 'gamma');
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);

  const t0 = Date.now() - 3000;
  state.items[a.id] = [{ ...item(a.id, 'permission', ['hook']), id: 'ask-a', observed_at: t0, text: 'First ask', actionable: true }];
  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), id: 'ask-b', observed_at: t0 + 1000, text: 'Second ask', actionable: true }];
  state.push();

  const card = tray(app).locator('.qcard[data-item]');
  await expect(card).toHaveAttribute('data-item', 'ask-a', { timeout: 10_000 });
  await expect(tray(app).locator('.qmore')).toHaveText('+1');

  // Hover the tray to freeze its order; then inject an older-timestamp arrival ask-c.
  await card.hover();
  state.items[c.id] = [{ ...item(c.id, 'permission', ['hook']), id: 'ask-c', observed_at: t0 - 5000, text: 'Late older ask', actionable: true }];
  state.push();

  // ask-a stays in place under the pointer; ask-c waits at the tail behind the "new 1" pill.
  await expect(tray(app).locator('.qnew')).toHaveText('new 1', { timeout: 10_000 });
  await expect(card).toHaveAttribute('data-item', 'ask-a');

  // Cycling +1 stays in frozen order (moves to ask-b, NOT ask-c).
  await tray(app).locator('.qmore').click();
  await expect(tray(app).locator('.qcard[data-item]')).toHaveAttribute('data-item', 'ask-b');
  await expect(tray(app).locator('.qnew')).toHaveText('new 1');

  // Retiring ask-b while frozen leaves its receipt in place with no Yes control swapped underneath.
  state.items[b.id] = [];
  state.push();
  await expect(tray(app).locator('.qcard.gone[data-gone="ask-b"]')).toBeVisible({ timeout: 10_000 });
  await expect(tray(app).locator('.qcard.gone .btn')).toHaveCount(0);
});

test('child_ask_lineage_lead_arrow_child_opens_child_thread', async ({ app, core }) => {
  const lead = agent(core, 'Lead');
  const child = agent(core, 'worker-1');
  // Patch the snapshot stream so child carries `parent: lead.id` and a pending ask.
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m === 'string') {
        try {
          const msg = JSON.parse(m);
          if (msg.event === 'snapshot' && Array.isArray(msg.sessions)) {
            for (const s of msg.sessions) {
              if (s.id === child.id) {
                s.parent = lead.id;
                s.attention = { ...s.attention, waiting: true };
                s.pending = [{ ...item(child.id, 'permission', ['hook']), id: 'child-ask-1', text: 'Run build?', actionable: true }];
              }
            }
            ws.send(JSON.stringify(msg));
            return;
          }
        } catch {
          // non-JSON frame
        }
      }
      ws.send(m);
    });
  });

  await openWindow(app, {}, core);
  await openTab(app, lead.id);

  // Tray row labels the child ask as `Lead ▸ worker-1`.
  const card = tray(app).locator('.qcard[data-item="child-ask-1"]');
  await expect(card).toBeVisible({ timeout: 10_000 });
  await expect(card.locator('.who')).toHaveText('Lead ▸ worker-1');

  // Clicking Open opens the child thread cleanly.
  await card.locator('.qopen').click();
  await expect(app.locator(`.chat[data-session="${child.id}"]`)).toBeVisible();
});

test('strip_setting_retired_and_legacy_settings_migrate_cleanly', async ({ app, core }) => {
  const a = agent(core, 'alpha');
  for (const legacy of ['off', 'signal'] as const) {
    await app.addInitScript((mode) => {
      localStorage.setItem('nunchiro.settings.v1', JSON.stringify({ strip: mode }));
      localStorage.removeItem('nunchiro.settings.v1.bak');
    }, legacy);
    await openWindow(app, {}, core);
    await openTab(app, a.id);
    // Always-reserved tray still appears above the composer; no backup/error from old strip value.
    await expect(tray(app)).toBeVisible();
    await expect(tray(app)).toContainText('Nothing needs you');
    expect(await app.evaluate(() => localStorage.getItem('nunchiro.settings.v1.bak'))).toBeNull();
  }

  // Settings > Notifications no longer renders the retired strip setting.
  await openSettings(app);
  await goPage(app, 'alerts');
  await expect(app.locator('.settings input[name="strip"]')).toHaveCount(0);
  await expect(app.locator('.settings #h-strip')).toHaveCount(0);
  await app.getByRole('searchbox', { name: 'Search settings' }).fill('where you answer');
  await expect(app.getByRole('list', { name: 'Matching settings' }).getByRole('button')).toHaveCount(0);
});

test('stale_review_stash_never_overwrites_edited_or_sent_draft', async ({ app, core }) => {
  const a = agent(core, 'alpha');
  const b = agent(core, 'beta');
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);

  // Case 1: Draft "foo" in A -> open ask in B from tray -> manually switch to A -> edit to "foo bar baz".
  const box = app.locator('#composer');
  await box.click();
  await box.fill('foo');

  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), id: 'ask-b-1', text: 'Run lint?', actionable: true }];
  state.push();
  const card = tray(app).locator('.qcard[data-item="ask-b-1"]');
  await expect(card).toBeVisible({ timeout: 10_000 });
  await card.locator('.qopen').click();
  await expect(app.locator(`.chat[data-session="${b.id}"]`)).toBeVisible();
  await expect(tray(app).locator('.qback')).toBeVisible();

  // Manual tab switch back to A must clear the stale review stash.
  await openTab(app, a.id);
  await expect(tray(app).locator('.qback')).toHaveCount(0);
  await box.click();
  await box.fill('foo bar baz');

  // Switch to B and press Escape on the docked card / tray card: must NOT overwrite A's edited draft.
  await openTab(app, b.id);
  await expect(app.locator('.composer .deccard.docked')).toBeVisible();
  await app.locator('.composer .deccard.docked button').first().focus();
  await app.keyboard.press('Escape');
  await openTab(app, a.id);
  await expect(box).toHaveValue('foo bar baz');

  // Case 2: Draft "foo" in A -> open ask in B from tray -> manually switch to A -> send it (clears box).
  await box.click();
  await box.fill('foo');
  await tray(app).locator('.qcard[data-item="ask-b-1"] .qopen').click();
  await expect(app.locator(`.chat[data-session="${b.id}"]`)).toBeVisible();
  await expect(tray(app).locator('.qback')).toBeVisible();

  await openTab(app, a.id);
  await expect(tray(app).locator('.qback')).toHaveCount(0);
  await box.click();
  await box.press('Enter');
  await expect(box).toHaveValue('');

  await openTab(app, b.id);
  await app.locator('.composer .deccard.docked button').first().focus();
  await app.keyboard.press('Escape');
  await openTab(app, a.id);
  await expect(box).toHaveValue('');
});

test('empty_tray_freezes_under_pointer: arriving ask waits behind new 1 until pointer leaves', async ({ app, core }) => {
  const a = agent(core, 'alpha');
  const b = agent(core, 'beta');
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);

  await expect(tray(app)).toContainText('Nothing needs you');
  await expect(tray(app).locator('.qcard')).toHaveCount(0);

  // Rest pointer on the empty tray before any ask arrives.
  await tray(app).hover();

  // Inject an ask while pointer rests on the empty tray.
  state.items[b.id] = [{ ...item(b.id, 'permission', ['hook']), id: 'ask-empty-1', text: 'Run build?', actionable: true }];
  state.push();

  // Tray must stay frozen: "new 1" shows and NO .qcard pops directly under the pointer.
  await expect(tray(app).locator('.qnew')).toHaveText('new 1', { timeout: 10_000 });
  await expect(tray(app).locator('.qcard')).toHaveCount(0);

  // Leaving the tray releases the freeze and shows the card.
  await app.locator('#composer').hover();
  await expect(tray(app).locator('.qcard[data-item="ask-empty-1"]')).toBeVisible({ timeout: 10_000 });
});

test('typing_deferral_preserves_existing_card_and_shift_tab_and_defers_new_arrivals', async ({ app, core }) => {
  const a = agent(core, 'alpha');
  const state = await injectPending(app);
  await openWindow(app, {}, core);
  await openTab(app, a.id);

  // Part 1: Already-visible docked card stays visible when typing starts, and Shift+Tab focuses it.
  state.items[a.id] = [{ ...item(a.id, 'permission', ['hook']), id: 'ask-existing', text: 'Edit README.md?', actionable: true }];
  state.push();
  const docked = app.locator('.composer .deccard.docked');
  await expect(docked).toBeVisible({ timeout: 10_000 });

  const box = app.locator('#composer');
  await box.click();
  await box.fill('draft alongside existing ask');
  await expect(docked).toBeVisible();

  await box.press('Shift+Tab');
  await expect.poll(() =>
    app.evaluate(() => !!document.activeElement?.closest('.composer .deccard.docked')),
  ).toBe(true);

  // Clear existing ask and draft for Part 2.
  state.items[a.id] = [];
  state.push();
  await expect(docked).toHaveCount(0, { timeout: 10_000 });
  await box.click();
  await box.fill('');

  // Part 2: IME composition defers a newly arriving card even with empty text; ending IME reveals it.
  await box.dispatchEvent('compositionstart');
  state.items[a.id] = [{ ...item(a.id, 'permission', ['hook']), id: 'ask-ime', text: 'Run format?', actionable: true }];
  state.push();
  await expect(tray(app).locator('.qcard[data-item="ask-ime"]')).toBeVisible({ timeout: 10_000 });
  await expect(docked).toHaveCount(0);

  await box.dispatchEvent('compositionend');
  await expect(docked).toBeVisible({ timeout: 10_000 });

  // Part 3: Newly arriving ask while drafting is deferred; tapping tray Open reveals and focuses it.
  state.items[a.id] = [];
  state.push();
  await expect(docked).toHaveCount(0, { timeout: 10_000 });
  await box.click();
  await box.fill('typing a new prompt');
  state.items[a.id] = [{ ...item(a.id, 'permission', ['hook']), id: 'ask-tap', text: 'Run test?', actionable: true }];
  state.push();
  const trayCard = tray(app).locator('.qcard[data-item="ask-tap"]');
  await expect(trayCard).toBeVisible({ timeout: 10_000 });
  await expect(docked).toHaveCount(0);

  await trayCard.locator('.qopen').click();
  await expect(docked).toBeVisible({ timeout: 10_000 });
  await expect.poll(() =>
    app.evaluate(() => !!document.activeElement?.closest('.composer .deccard.docked')),
  ).toBe(true);
});
