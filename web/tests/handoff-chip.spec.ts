// V2-3b, window half: the composer picker's hand-off group, the chip (counts from `handoff.preview`, View/Edit, ✕,
// Esc) and the Enter that sends it, with fake agents (crates/nunchiro/tests/fixtures).
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { type Core, expect, openWindow, REPO, test } from './fixtures';
import { agentsToml, fakeAcp, ownerOk, tomlEntry } from './acp-fakes';

const FIXTURES = path.join(REPO, 'crates/nunchiro/tests/fixtures');
function fakeAgents(core: Core) {
  fs.copyFileSync(path.join(FIXTURES, 'claude-picker'), path.join(core.home, 'bin/claude'));
  fs.copyFileSync(path.join(FIXTURES, 'codex-picker'), path.join(core.home, 'bin/codex'));
}
function start(core: Core, kind: string, ...args: string[]) {
  const s = core.cli('session', 'start', '--kind', kind, '--project', core.project('demo'), '--label', kind, ...args).session as { id: string };
  core.turn(s.id);
  return s;
}
const reads = (core: Core, id: string) =>
  (fs.existsSync(path.join(core.home, `stdin-${id}.log`)) ? fs.readFileSync(path.join(core.home, `stdin-${id}.log`), 'utf8') : '').split('\n').filter((l) => l.startsWith('READ '));
const sessions = (core: Core) => core.cli('snapshot', '--json').sessions as { id: string; kind: string; project: string; conversation?: string }[];
type Preview = { text: string; prompts: number; files: number; bytes: number };

/** Every request the window sends, and the last `handoff_preview` reply it got. */
function watch(app: Page) {
  const sent: { op: string; [k: string]: unknown }[] = [];
  const got: { preview: Preview | null } = { preview: null };
  app.on('websocket', (ws) => {
    ws.on('framesent', (f) => {
      if (typeof f.payload !== 'string') return;
      const r = JSON.parse(f.payload).request;
      if (r) sent.push(r);
    });
    ws.on('framereceived', (f) => {
      if (typeof f.payload === 'string' && f.payload.includes('"type":"handoff"')) got.preview = JSON.parse(f.payload).response.Ok;
    });
  });
  return { sent, got, ops: (op: string) => sent.filter((r) => r.op === op) };
}

async function pick(app: Page, to: string) {
  await app.locator('[data-picker="model"]').click();
  const menu = app.locator('[data-menu="model"]');
  await app.locator('.pk-pop').getByRole('tab', { name: to === 'codex' ? 'Codex' : 'Claude', exact: true }).click(); // another agent's hand-off is in its own tab
  await expect(menu.getByText('Hand off to another agent · starts on Enter')).toBeVisible();
  await menu.locator(`[data-item="handoff-${to}"]`).click();
}

for (const [role, label, model, name] of [
  ['default Lead', 'Lead', 'sonnet', 'Sonnet'],
  ['named Lead', 'Planner', 'sonnet', 'Planner'],
  ['bot Lead', 'Lead', 'sonnet', 'Bot'],
  ['unknown model', 'Lead', null, 'Claude'],
  ['no Lead', 'claude', null, ''],
] as const) {
  test(`picker hand-off notice for ${role}`, async ({ app, core }) => {
    fakeAgents(core);
    const s = start(core, 'claude');
    const project = sessions(core).find((row) => row.id === s.id)!.project;
    const bot = { id: 'lead-bot', name: 'Bot', job: 'lead', kind: 'claude', lead: true, project };
    const team = {
      home: '',
      teammates: role === 'bot Lead' ? [bot] : [],
      coordinators: name && role !== 'bot Lead' ? { [project]: s.id } : {},
    };
    const w = watch(app);
    await app.routeWebSocket(/\/ws$/, (ws) => {
      const server = ws.connectToServer();
      ws.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (frame.request?.op === 'team_list') return ws.send(JSON.stringify({ id: frame.id, response: { Ok: team } }));
        server.send(raw);
      });
      server.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (frame.event !== 'snapshot') return ws.send(raw);
        for (const row of frame.sessions) if (row.id === s.id) {
          Object.assign(row, { label, model });
          if (role === 'bot Lead') row.teammate = bot.id;
        }
        ws.send(JSON.stringify(frame));
      });
    });
    await openWindow(app);
    await pick(app, 'codex');
    await expect(app.locator('[data-handoff-chip]')).toContainText('prompts');
    const notice = app.locator('.hoff-lead');
    if (name && role !== 'bot Lead') await expect(notice).toHaveText('The new session becomes the Lead.');
    else await expect(notice).toHaveCount(0);
    expect(w.ops('handoff_send')).toHaveLength(0);
    await app.getByRole('button', { name: 'Cancel handoff' }).click();
    await expect(notice).toHaveCount(0);
    if (!name) return;
    await expect(app.locator('.tree [data-coordinator] .nm')).toHaveText(name);
    await expect(app.locator('.shead > b')).toHaveText(name);
    await expect(app.locator(`.tab[data-tab="${s.id}"] .tname`)).toHaveText(name);
    const badge = app.locator('.shead .coord-badge');
    await expect(badge).toHaveText('Lead');
    await expect(badge.locator('svg')).toHaveCount(0);
    const style = (e: Element) => {
      const css = getComputedStyle(e);
      return [css.color, css.border, css.borderRadius, css.fontSize, css.fontWeight];
    };
    expect(await badge.evaluate(style)).toEqual(await app.locator('.tree .coord-badge').evaluate(style));
    await app.locator('#icon-board').click();
    const board = app.locator('.board');
    await expect(board.locator('.bcoordn')).toHaveText(name);
    await board.getByRole('button', { name: /^Conversation/ }).click();
    await expect(board.locator(`.room-seat[data-seat="${s.id}"]`)).toContainText(name);
    await expect(board.getByRole('combobox', { name: 'To' }).locator('option:checked')).toHaveText(`@${name} (lead)`);
    await expect(board.getByRole('textbox', { name: 'Message', exact: true })).toHaveAttribute('placeholder', `Message to ${name}`);
  });
}

for (const scenario of ['new', 'reused', 'back', 'newer choice', 'failed hand-off', 'failed choice', 'bot Lead', 'no Lead', 'fork', 'side chat',
  'newer Lead before Undo', 'newer Lead before Undo of Stop leading'] as const) {
  test(`Lead on hand-off: ${scenario}`, async ({ app, core }) => {
    fakeAgents(core);
    const separate = scenario === 'fork' || scenario === 'side chat';
    const named = scenario !== 'bot Lead' && scenario !== 'no Lead';
    // The core checks the live target's permission mode on reuse. Give both fixtures a known Ask mode.
    if (scenario === 'reused' || scenario === 'back') {
      for (const agent of ['claude', 'codex']) ownerOk(core, { op: 'agent_permission_set', agent, choice: 'ask' });
    }
    const project = core.project('demo');
    const choose = (text: string) => ownerOk(core, { op: 'task', project, operation: 'coordinator', text });
    const lead = () => ownerOk(core, { op: 'task', project, operation: 'list' }).place.coordinator;
    if (separate) {
      fs.writeFileSync(agentsToml(core), tomlEntry('talker', fakeAcp(core, 'talker', 'talker 1.0')));
      ownerOk(core, { op: 'acp_agent_grant', name: 'talker', hash: ownerOk(core, { op: 'acp_agent_status', name: 'talker' }).view.hash });
    }
    const s = separate
      ? ownerOk(core, { op: 'start', session: { kind: 'acp', project, args: ['talker'], model: null, effort: null, resume: null } }).session as { id: string }
      : start(core, 'claude', '--', '--fixture-footer');
    const prior = scenario === 'reused' ? ownerOk(core, { op: 'handoff_send', from: s.id, to: 'codex', text: 'first hand-off' }).session.id : undefined;
    const other = scenario === 'newer choice' ? core.agent(project, 'other', 'never').id : undefined;
    if (named) choose(s.id);
    const bot = { id: 'lead-bot', name: 'Bot', job: 'lead', kind: 'claude', lead: true, project };
    const choices: string[] = [];
    let sends = 0;
    await app.routeWebSocket(/\/ws$/, (ws) => {
      const server = ws.connectToServer();
      ws.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        const req = frame.request;
        if (req?.op === 'handoff_send') sends++;
        if (req?.operation === 'coordinator') choices.push(req.text);
        if (scenario === 'bot Lead' && req?.op === 'team_list') return ws.send(JSON.stringify({ id: frame.id, response: { Ok: { home: '', teammates: [bot] } } }));
        if (req?.op === 'handoff_send' && scenario === 'failed hand-off') return ws.send(JSON.stringify({ id: frame.id, response: { Err: 'hand-off refused' } }));
        if (req?.operation === 'coordinator' && scenario === 'failed choice') return ws.send(JSON.stringify({ id: frame.id, response: { Err: 'choice refused' } }));
        server.send(raw);
      });
      server.onMessage((raw) => {
        const frame = JSON.parse(String(raw));
        if (other && frame.response?.Ok?.type === 'switched') choose(other);
        if (scenario !== 'bot Lead' || frame.event !== 'snapshot') return ws.send(raw);
        for (const row of frame.sessions) if (row.id === s.id) row.teammate = bot.id;
        ws.send(JSON.stringify(frame));
      });
    });
    await openWindow(app);
    await app.locator(`.tab[data-tab="${s.id}"]`).click();
    if (named) await expect(app.locator('.shead [data-coordinator]')).toBeVisible();
    if (separate) {
      await app.locator('#composer').fill('say:original');
      await app.locator('#composer').press('Enter');
      const row = app.locator('.chat:not([data-off]) .message-row').filter({ hasText: 'say:original' });
      await expect(row).toBeVisible();
      if (scenario === 'fork') {
        await row.hover();
        await row.getByRole('button', { name: 'Fork from here' }).click();
      } else await app.getByRole('button', { name: 'Side chat', exact: true }).click();
      await expect(app.locator('[data-handoff-chip]')).toBeVisible();
      const box = app.locator('.cbox').filter({ has: app.locator('[data-handoff-chip]') }).locator('textarea').first();
      await box.fill('say:separate');
      await box.press('Enter');
      await expect(app.locator('[data-handoff-chip]')).toHaveCount(0);
      expect(sends).toBe(0);
      expect(choices).toEqual([]);
      expect(lead()).toBe(s.id);
      return;
    }
    const transfer = async (to: string) => {
      await pick(app, to);
      await expect(app.locator('[data-handoff-chip]')).toContainText('prompts');
      await expect(app.locator('.hoff-lead')).toHaveCount(named ? 1 : 0);
      if (named) await expect(app.locator('.hoff-lead')).toHaveText('The new session becomes the Lead.');
      const box = app.locator('#composer');
      await box.fill('go on');
      if (scenario === 'reused') {
        await app.getByRole('button', { name: 'View/Edit' }).click();
        await app.getByRole('textbox', { name: 'Handoff text' }).press('Enter');
      } else await box.press('Enter');
    };
    await transfer('codex');
    if (scenario === 'failed hand-off') {
      await expect(app.locator('.hoff-err')).toBeVisible();
      expect(choices).toEqual([]);
      expect(lead()).toBe(s.id);
      return;
    }
    await expect.poll(() => sessions(core).find((row) => row.kind === 'codex')?.id).toBeTruthy();
    const target = sessions(core).find((row) => row.kind === 'codex')!.id;
    if (prior) expect(target).toBe(prior);
    await expect(app.locator(`.tab[data-tab="${target}"]`)).toHaveAttribute('aria-selected', 'true');
    if (scenario === 'failed choice') {
      await expect(app.getByText('The lead did not change. Try again.')).toBeVisible();
      expect(sends).toBe(1);
      await expect(app.locator('[data-handoff-chip]')).toHaveCount(0);
      await expect(app.locator('#composer')).toHaveValue('');
      expect(choices).toEqual([target]);
      expect(lead()).toBe(s.id);
    } else if (other || !named) {
      if (other) await expect.poll(lead).toBe(other);
      expect(choices).toEqual([]);
      expect(lead() ?? null).toBe(other ?? null);
    } else {
      await expect.poll(lead).toBe(target);
      await expect(app.locator('.coord-line')).toBeVisible();
      if (scenario === 'back') {
        await transfer('claude');
        await expect.poll(lead).toBe(s.id);
        expect(choices).toEqual([target, s.id]);
      } else if (scenario === 'newer Lead before Undo' || scenario === 'newer Lead before Undo of Stop leading') {
        const stop = scenario === 'newer Lead before Undo of Stop leading';
        if (stop) {
          await app.locator('.shead .hmore').click();
          await app.locator('[data-command="session.stop-coordinate"]').click();
          await expect.poll(() => lead() ?? '').toBe('');
        }
        const undo = app.locator(stop ? 'footer.status .undoline' : '.coord-line').getByRole('button', { name: 'Undo' });
        await expect(undo).toBeVisible();
        const newer = core.agent(project, 'other', 'never').id;
        choose(newer);
        await undo.click();
        await expect(app.locator('footer.status .undoline')).toHaveCount(0);
        await expect(app.locator('.coord-line')).toHaveCount(0);
        expect(lead()).toBe(newer);
        expect(choices).toEqual(stop ? [target, ''] : [target]);
      } else {
        expect(choices).toEqual([target]);
        await app.locator('.coord-line').getByRole('button', { name: 'Undo' }).click();
        await expect.poll(lead).toBe(s.id);
      }
    }
  });
}

test('Lead on hand-off: an external choice in an open Antigravity chat follows the hand-off to Claude', async ({ app, core }) => {
  fakeAgents(core);
  const project = core.project('demo');
  const name = 'antigravity';
  fs.writeFileSync(agentsToml(core), tomlEntry(name, fakeAcp(core, name, 'agent 1.0')));
  ownerOk(core, { op: 'acp_agent_grant', name, hash: ownerOk(core, { op: 'acp_agent_status', name }).view.hash });
  const source = ownerOk(core, { op: 'start', session: { kind: 'acp', project, args: [name], model: null, effort: null, resume: null } }).session;
  await openWindow(app);
  await app.locator(`.tab[data-tab="${source.id}"]`).click();
  const box = app.locator('#composer');
  await box.fill('say:ready');
  await box.press('Enter');
  await expect(app.locator('.chat:not([data-off])')).toContainText('ready');
  const badge = app.locator('.shead [data-coordinator]');
  await expect(badge).toHaveCount(0);
  ownerOk(core, { op: 'task', operation: 'coordinator', project, text: source.id });
  await expect(app.locator('.tree [data-coordinator]')).toBeVisible();
  await expect(badge).toBeVisible();
  // Choosing a Lead sends an inbox notice to the agent. Its own prompt is a second
  // turn: wait for that turn to finish before exercising the idle hand-off path.
  await expect.poll(() => {
    const row = core.cli('snapshot', '--json').sessions.find((s: { id: string }) => s.id === source.id);
    return row?.state === 'running' && row.attention.completion_seq >= 2 && !row.attention.working;
  }).toBe(true);
  await pick(app, 'claude');
  await expect(app.locator('.hoff-lead')).toHaveText('The new session becomes the Lead.');
  await box.fill('go on');
  await box.press('Enter');
  const target = () => sessions(core).find((row) => row.kind === 'claude')?.id;
  await expect.poll(target).toBeTruthy();
  await expect.poll(() => ownerOk(core, { op: 'task', project, operation: 'list' }).place.coordinator).toBe(target());
  await expect(app.locator('.coord-line').getByRole('button', { name: 'Undo' })).toBeVisible();
});

test('handoff-chip: counts from the preview, Esc and ✕ cancel, nothing typed before Enter', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, 'claude');
  const w = watch(app);
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  const typed = reads(core, s.id).length;
  // The model group stays as it was (V1A-10); the hand-off group lists Codex with its model and account.
  await app.locator('[data-picker="model"]').click();
  await expect(app.locator('[data-menu="model"]').getByRole('menuitemradio')).toHaveCount(4); // W35 mockup 2: no Default row
  await app.locator('.pk-pop').getByRole('tab', { name: 'Codex', exact: true }).click();
  await expect(app.locator('[data-item="handoff-codex"]')).toHaveText('Codex · Default'); // B21 (ticket 991): no model named, so only the account reads Default
  await expect(app.locator('[data-item="manage"]')).toHaveText('Add or manage agents…');
  await app.keyboard.press('Escape');
  await expect(app.locator('.pk-pop')).toHaveCount(0);

  await pick(app, 'codex');
  await expect.poll(() => w.got.preview).not.toBeNull();
  const p = w.got.preview!;
  const chip = app.locator('[data-handoff-chip]');
  await expect(chip).toHaveText(`Handoff from Claude · prompts ${p.prompts} · files ${p.files} · ${(p.bytes / 1024).toFixed(1)} KB`);
  for (const width of [1440, 640]) {
    await app.setViewportSize({ width, height: 800 });
    const tree = app.getByRole('button', { name: 'Show left sidebar' });
    if (await tree.isVisible()) await tree.click();
    await app.screenshot({ path: path.join(REPO, `.scratch/shots/chip-${test.info().project.name}-${width}.png`), animations: 'disabled' });
    expect(await chip.evaluate((el) => Math.max(el.scrollWidth - el.clientWidth, el.scrollHeight - el.clientHeight))).toBeLessThanOrEqual(1);
  }
  await app.setViewportSize({ width: 1440, height: 800 });
  await expect(app.getByRole('separator').filter({ hasText: 'Switching to Codex · handoff' })).toBeVisible();
  // Esc in the composer drops it.
  await app.locator('#composer').focus();
  await app.keyboard.press('Escape');
  await expect(chip).toHaveCount(0);
  // ✕ drops it too.
  await pick(app, 'codex');
  await expect(chip).toBeVisible();
  await app.getByRole('button', { name: 'Cancel handoff' }).click();
  await expect(chip).toHaveCount(0);
  // Choosing, browsing and cancelling started nothing and typed nothing.
  await app.waitForTimeout(300);
  expect(sessions(core)).toHaveLength(1);
  expect(reads(core, s.id)).toHaveLength(typed);
  expect(w.ops('handoff_send')).toHaveLength(0);
  expect(w.ops('handoff_preview')).toHaveLength(2);

  // The palette command "Hand off to Codex" does the same as the picker; Claude is not offered (the session's own).
  await app.getByRole('button', { name: 'Open command palette' }).click();
  const search = app.getByRole('combobox', { name: 'Command palette search' });
  const dialog = app.getByRole('dialog', { name: 'Command palette' });
  await search.fill('Hand off to');
  await expect(dialog.locator('[data-command="handoff.claude"]')).toHaveAttribute('aria-disabled', 'true');
  await search.fill('Hand off to Codex');
  await search.press('Enter');
  await expect(chip).toBeVisible();
  await expect.poll(() => w.ops('handoff_preview').length).toBe(3);
  expect(sessions(core)).toHaveLength(1);
});

test('handoff-chip: a refused handoff keeps the words typed since', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, 'claude');
  const waiting: (() => void)[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op === 'handoff_send') return void waiting.push(() => ws.send(JSON.stringify({ id: msg.id, response: { Err: 'the core took nothing' } })));
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  await pick(app, 'codex');
  const chip = app.locator('[data-handoff-chip]');
  await expect(chip).toContainText('prompts');
  const box = app.locator('#composer');
  await box.fill('go on there');
  await box.press('Enter');
  await expect(chip).toHaveCount(0);
  await box.fill('typed since');
  await expect.poll(() => waiting.length).toBe(1);
  waiting[0]();
  await expect(chip).toBeVisible();
  await expect(box).toHaveValue('go on there\ntyped since');
});

test('handoff-chip: editable, Hangul composes, Enter while composing does not send, Enter sends one message', { tag: '@chromium' }, async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, 'claude');
  const w = watch(app);
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  const typed = reads(core, s.id).length;
  await pick(app, 'codex');
  await expect.poll(() => w.got.preview).not.toBeNull();
  const p = w.got.preview!;
  await app.getByRole('button', { name: 'View/Edit' }).click();
  const editor = app.getByRole('textbox', { name: 'Handoff text' });
  await expect(editor).toHaveValue(p.text);
  await editor.focus();
  await editor.evaluate((el: HTMLTextAreaElement) => el.setSelectionRange(el.value.length, el.value.length));
  const cdp = await app.context().newCDPSession(app);
  await cdp.send('Input.insertText', { text: '메모: ' });
  for (const t of ['ㄴ', '누']) await cdp.send('Input.imeSetComposition', { text: t, selectionStart: 1, selectionEnd: 1 });
  // Enter while the IME still composes "누": the IME's key; nothing is sent.
  await app.keyboard.press('Enter');
  await app.waitForTimeout(300);
  expect(w.ops('handoff_send')).toHaveLength(0);
  await cdp.send('Input.insertText', { text: '눈' });
  // Chromium's synthetic Enter still adds its line break inside the textarea (a real IME keeps it); the syllable is whole.
  await expect.poll(() => editor.inputValue()).toMatch(/메모: 눈\n?$/);
  const edited = await editor.inputValue();
  expect(edited.startsWith(`${p.text}메모: 눈`)).toBe(true);
  expect(sessions(core)).toHaveLength(1);

  // Enter in the composer: one handoff_send with the edited text and the typed message.
  await app.locator('#composer').fill('계속해');
  await app.locator('#composer').press('Enter');
  await expect.poll(() => w.ops('handoff_send').length).toBe(1);
  expect(w.ops('handoff_send')[0]).toEqual({ op: 'handoff_send', from: s.id, to: 'codex', text: `${edited}\n\n계속해` });
  expect(w.ops('folder_offer')).toHaveLength(0); // a handoff's words carry another seat's text: no folder grant
  await expect(app.locator('[data-handoff-chip]')).toHaveCount(0);
  await expect.poll(() => sessions(core).length).toBe(2);
  const codex = sessions(core).find((x) => x.kind === 'codex')!;
  expect(codex.conversation).toBeTruthy();
  expect(sessions(core).find((x) => x.id === s.id)!.conversation).toBe(codex.conversation);
  // Codex got it as one message (its fixture acknowledges each line it reads); Claude got nothing.
  await expect.poll(() => core.read(codex.id)).toContain('ACK:계속해');
  expect(reads(core, s.id)).toHaveLength(typed);
  // The tab follows the conversation to Codex.
  await expect(app.locator('.tab[aria-selected="true"]')).toHaveCount(1);
  await expect.poll(() => app.locator('[data-picker="model"]').getAttribute('aria-label')).toBe('Model: Codex · Default');
});

test('handoff shots: picker group, chip, editor, chain after the switch', async ({ app, core }) => {
  fakeAgents(core);
  const s = start(core, 'claude');
  const w = watch(app);
  await openWindow(app);
  await expect.poll(() => core.read(s.id)).toContain('❯');
  const out = path.join(REPO, '.scratch/shots');
  fs.mkdirSync(out, { recursive: true });
  const above = async (name: string, extra: number) => {
    const box = (await app.locator('.composer').boundingBox())!;
    await app.screenshot({ path: path.join(out, name), clip: { x: box.x, y: box.y - extra, width: box.width, height: box.height + extra } });
  };
  await app.locator('[data-picker="model"]').click();
  await app.locator('.pk-pop').getByRole('tab', { name: 'Codex', exact: true }).click();
  await above('handoff-picker-menu.png', 300);
  await app.keyboard.press('Escape');
  await app.keyboard.press('Escape');
  await pick(app, 'codex');
  await expect.poll(() => w.got.preview).not.toBeNull();
  await above('handoff-chip.png', 10);
  await app.getByRole('button', { name: 'View/Edit' }).click();
  await above('handoff-chip-edit.png', 10);
  await app.locator('#composer').fill('continue');
  await app.locator('#composer').press('Enter');
  await expect(app.locator('.chat:not([data-off]) .conv-div')).toBeVisible();
  await app.screenshot({ path: path.join(out, 'handoff-chain.png') });
});

test('handoff: a conversation tab shows its most urgent session; the chain ends with the one switched from', async () => {
  const { chain, tabStatus } = await import('../src/chat/conversation');
  const at = (id: string, kind: 'claude' | 'codex', last: number, extra: Record<string, unknown> = {}) =>
    ({ id, kind, conversation: 'c', state: 'running', pending: [], attention: { working: false, waiting: false, stale: false, failed: false, last_activity: last }, ...extra }) as never;
  const old = at('a', 'claude', 1, { attention: { working: true, waiting: false, stale: false, failed: false, last_activity: 1 } });
  const from = at('b', 'claude', 5);
  const now = at('c', 'codex', 9);
  expect(chain(now, [from, now, old]).map((x) => x.id)).toEqual(['a', 'b', 'c']);
  expect(tabStatus(chain(now, [old, from, now]))).toBe('working');
  expect(tabStatus([now])).toBe('idle');
});
