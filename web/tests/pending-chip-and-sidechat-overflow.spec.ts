// No cut or overflowing text: the pending switch chip, the Side chat headline and the Side chat model chip, in both
// themes at 1280px and 1024px (the chip also at 640px). Chromium and WebKit.
import fs from 'node:fs';
import path from 'node:path';
import type { Locator, Page } from '@playwright/test';
import type { PendingSwitch, Session } from '../src/types';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';
import { icon } from './d5b';
import { type Core, expect, openWindow, REPO, test } from './fixtures';

const THEMES = ['dark', 'light'] as const;
const WIDTHS = [1280, 1024];
/** At 640px the composer is narrower than the longest messages, so the chip has to wrap. */
const CHIP_WIDTHS = [...WIDTHS, 640];
/** The reasons the core's model picker walk can report (sessions/model_mode.rs `picker_step` and its driver). */
const REASONS = [
  'the picker shows no focused model row',
  'the picker shows no effort line',
  'the picker does not offer that effort for this model',
  'the picker offers no session-only choice',
  'the picker did not show what was expected in time',
  'the picker did not reach the choice',
];
const FAST = 'Gemini 3.5 Flash (Preview, 1M context)'; // 38 characters
const SMART = 'Claude Opus 5.5 Thinking (via Antigravity)';

/** Passes the window socket through, with long ACP model names and, when set, a pending switch on one session. */
async function wire(app: Page) {
  const replays = new Map<object, () => void>();
  const w = { pending: null as [string, PendingSwitch] | null, again: () => replays.forEach((go) => go()) };
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m !== 'string') return ws.send(m);
      const named = m.replaceAll('"label":"Fast"', `"label":"${FAST}"`).replaceAll('"label":"Smart"', `"label":"${SMART}"`);
      const f = JSON.parse(named) as { event?: string };
      if (f.event !== 'snapshot') return ws.send(named);
      const send = () => {
        const copy = JSON.parse(named) as { sessions: (Session & { pending_switch?: PendingSwitch | null })[] };
        copy.sessions = copy.sessions.map((s) => (s.id === w.pending?.[0] ? { ...s, pending_switch: w.pending[1] } : s));
        ws.send(JSON.stringify(copy));
      };
      replays.set(ws, send);
      send();
    });
    ws.onClose(() => replays.delete(ws));
  });
  return w;
}

function startAcp(core: Core, project: string) {
  const cmd = fakeAcp(core, 'talker', 'talker 1.0', ['modes:request-review,accept-edits,plan']);
  fs.writeFileSync(agentsToml(core), tomlEntry('talker', cmd));
  const hash = ownerOk(core, { op: 'acp_agent_status', name: 'talker' }).view.hash as string;
  ownerOk(core, { op: 'acp_agent_grant', name: 'talker', hash });
  return ownerOk(core, {
    op: 'start',
    session: { kind: 'acp', project: core.project(project), args: ['talker'], model: null, effort: null, resume: null },
  }).session.id as string;
}

async function look(app: Page, theme: (typeof THEMES)[number], width: number) {
  await app.emulateMedia({ colorScheme: theme });
  await expect(app.locator('html')).toHaveAttribute('data-theme', theme);
  await app.setViewportSize({ width, height: 800 });
}

/** The window reads the agents' model names when a model menu opens: until then the chip shows the id. */
async function namedModels(app: Page) {
  const chip = app.locator('.composer [data-picker="model"]');
  await chip.click();
  await expect(app.locator('[data-menu="model"]')).toContainText(SMART);
  await app.keyboard.press('Escape');
  await expect(chip).toContainText(FAST);
}

/** How far, in px, `el` reaches past its closest `outer` on any of the four sides. */
const past = (el: Locator, outer: string) =>
  el.evaluate((e, sel) => {
    const a = e.getBoundingClientRect();
    const b = e.closest(sel)!.getBoundingClientRect();
    return Math.max(0, Math.round(Math.max(b.left - a.left, a.right - b.right, b.top - a.top, a.bottom - b.bottom)));
  }, outer);
/** How many px of `el`'s own content it does not show, across and down. */
const cut = (el: Locator) => el.evaluate((e) => ({ x: Math.max(0, e.scrollWidth - e.clientWidth), y: Math.max(0, e.scrollHeight - e.clientHeight) }));

/** Every theme and width where the pending chip cuts its words or leaves the composer. */
async function chipFaults(app: Page, name: string, widths = CHIP_WIDTHS) {
  const chip = app.locator('.composer .pk-pend');
  const faults: Record<string, unknown>[] = [];
  for (const theme of THEMES)
    for (const width of widths) {
      await look(app, theme, width);
      const text = await cut(chip.locator('.pk-pend-t'));
      const found = {
        cutX: text.x,
        cutY: text.y,
        textPastChip: await past(chip.locator('.pk-pend-t'), '.pk-pend'),
        chipPastBox: await past(chip, '.cbox'),
        xPastBox: await past(chip.locator('.pk-x'), '.cbox'),
        boxOver: (await cut(app.locator('.composer .cbox'))).x,
      };
      if (Object.values(found).some((px) => px > 0)) faults.push({ name, theme, width, ...found });
    }
  return faults;
}

/** A Claude session with a turn running, so a pending switch can be put on it. */
async function working(app: Page, core: Core) {
  const claude = path.join(REPO, 'crates/nunchiro-core/tests/fixtures/claude-mode');
  fs.writeFileSync(path.join(core.home, 'bin/claude'), fs.readFileSync(claude), { mode: 0o700 });
  const w = await wire(app);
  const s = core.cli('session', 'start', '--kind', 'claude', '--project', core.project('nunchiro'), '--model', 'opus', '--effort', 'medium').session as Session;
  await openWindow(app);
  await app.locator(`.tab[data-tab="${s.id}"]`).click();
  core.hook(s.id, 'UserPromptSubmit');
  await expect(app.locator('.composer .send')).toHaveAccessibleName('Stop', { timeout: 10_000 });
  return { w, s };
}

test('pending_switch_chip_shows_every_failure_reason_whole', async ({ app, core }) => {
  test.setTimeout(90_000);
  const { w, s } = await working(app, core);
  const faults: Record<string, unknown>[] = [];
  for (const [i, reason] of REASONS.entries()) {
    w.pending = [s.id, { model: 'sonnet', effort: 'medium', state: 'failed', error: reason, at: i + 1 }];
    w.again();
    await expect(app.locator('.composer .pk-pend-t')).toContainText(`Not switched: ${reason}. Still on`);
    faults.push(...(await chipFaults(app, reason)));
  }
  expect(faults).toEqual([]);
});

test('pending_switch_chip_wraps_with_a_side_pane_open', async ({ app, core }) => {
  const { w, s } = await working(app, core);
  await app.setViewportSize({ width: 1280, height: 800 });
  await icon(app, 'right', 'Terminal').click();
  await expect(app.locator('[data-side-pane]:not([hidden])')).toBeVisible();
  const reason = 'the picker does not offer that effort for this model';
  w.pending = [s.id, { model: 'sonnet', effort: 'medium', state: 'failed', error: reason, at: 1 }];
  w.again();
  await expect(app.locator('.composer .pk-pend-t')).toContainText(`Not switched: ${reason}. Still on`);
  expect(await chipFaults(app, reason, WIDTHS)).toEqual([]);
  // Not squeezed beside the model and effort chips: the pending chip takes a row of its own, under them.
  for (const width of WIDTHS) {
    await app.setViewportSize({ width, height: 800 });
    await expect
      .poll(() => app.locator('.composer .pk').evaluate((pk) => pk.querySelector('.pk-pend')!.getBoundingClientRect().top >= pk.querySelector('[data-picker="model"]')!.getBoundingClientRect().bottom))
      .toBe(true);
  }
});

test('pending_switch_chip_shows_long_queued_model_names_whole', async ({ app, core }) => {
  const id = startAcp(core, 'nunchiro');
  const w = await wire(app);
  await openWindow(app);
  await app.locator(`.tab[data-tab="${id}"]`).click();
  await namedModels(app);
  w.pending = [id, { model: 'smart', effort: null, state: 'queued', at: 1 }];
  w.again();
  await expect(app.locator('.composer .pk-pend-t')).toContainText(`${SMART} · next turn`);
  expect(await chipFaults(app, 'queued ACP pair')).toEqual([]);
});

/** Opens the read-only Side chat of an ACP session in a project with one long word for a name. */
async function sideChat(app: Page, core: Core) {
  const id = startAcp(core, 'customer_dashboard_redesign');
  await expect.poll(() => (core.cli('snapshot', '--json').sessions as Session[]).find((s) => s.id === id)?.state).toBe('running');
  await wire(app);
  await openWindow(app);
  await app.locator(`.tab[data-tab="${id}"]`).click();
  await namedModels(app);
  await app.getByRole('button', { name: 'Side chat' }).click();
  await expect(app.locator('[data-side-chat]')).toBeVisible();
  return app.locator('.side-chat-view');
}

test('side_chat_headline_stays_inside_its_pane', async ({ app, core }) => {
  const side = await sideChat(app, core);
  const head = side.locator('.empty .ehead');
  await expect(head.locator('h3')).toContainText('customer_dashboard_redesign');
  const faults: Record<string, unknown>[] = [];
  for (const theme of THEMES)
    for (const width of WIDTHS) {
      await look(app, theme, width);
      const found = {
        blockPastPane: await past(head, '.cscroll'),
        headlinePastPane: await past(head.locator('h3'), '.cscroll'),
        headlineCut: (await cut(head.locator('h3'))).x,
      };
      if (Object.values(found).some((px) => px > 0)) faults.push({ theme, width, ...found });
    }
  expect(faults).toEqual([]);
  // The last width leaves the Side chat at 440px or less: the headline steps down there.
  expect((await side.boundingBox())!.width).toBeLessThanOrEqual(440);
  await expect(head.locator('h3')).toHaveCSS('font-size', '22px');
  // The step down is for narrow panes only: the main pane beside the split keeps the full headline size.
  await app.setViewportSize({ width: 1440, height: 800 });
  await expect(app.locator('.chat .empty h3').first()).toHaveCSS('font-size', '30px');
});

test('side_chat_long_model_name_stays_inside_the_composer', async ({ app, core }) => {
  await sideChat(app, core);
  // The Side chat's composer is the one whose permission chip is locked.
  const box = app.locator('.cbox', { has: app.locator('button.ch.perm[disabled]') });
  const model = box.locator('[data-picker="model"]');
  await expect(model).toContainText(FAST);
  const faults: Record<string, unknown>[] = [];
  for (const theme of THEMES)
    for (const width of WIDTHS) {
      await look(app, theme, width);
      const found = {
        chipPastBox: await past(model, '.cbox'),
        tailPastBox: await past(box.locator('.tail'), '.cbox'),
        permPastBox: await past(box.locator('button.ch.perm'), '.cbox'),
        sendPastBox: await past(box.locator('.send'), '.cbox'),
        boxOver: (await cut(box)).x,
      };
      if (Object.values(found).some((px) => px > 0)) faults.push({ theme, width, ...found });
    }
  expect(faults).toEqual([]);
  // At 1024px the name is longer than the box: it ends in an ellipsis.
  await app.setViewportSize({ width: 1024, height: 800 });
  const name = model.locator('.pk-name');
  await expect(name).toHaveCSS('text-overflow', 'ellipsis');
  await expect.poll(async () => (await cut(name)).x).toBeGreaterThan(0);
});
