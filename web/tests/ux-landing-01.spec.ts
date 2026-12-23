// The start screen's composer (no tab in front): typing and Enter starts a session in the shown project and sends the
// words as its first prompt. Behind an agent's folder-trust question the words wait in the core; "No" brings them back.
// With no project it offers the Add project chooser. A real core and a fake `claude`.
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, goTab, openWindow, test, type Core } from './fixtures';
import { gitRepo } from './decision-rows-seed';

// A folder holding `untrusted` gets Claude's trust question first: Enter or 1 trusts it, Esc or 2 exits. Every byte that
// arrives past the question goes to the folder's `got`. Past it the fake draws Claude's input mark, which the core waits
// for before it types.
const FAKE = `#!/usr/bin/python3
import os, signal, sys, tty
if sys.argv[1:] == ['--version']:
    print('2.1.310 (Claude Code)'); sys.exit(0)
if sys.argv[1:3] == ['auth', 'status']:
    sys.exit(2)
tty.setraw(0)
asking = os.path.exists('untrusted')
def draw(*_):
    trust = ' Accessing workspace:\\r\\n\\r\\n ' + os.getcwd() + '\\r\\n\\r\\n Quick safety check: Is this a project you created or one you trust?\\r\\n\\r\\n \\u276f 1. Yes, I trust this folder\\r\\n   2. No, exit\\r\\n'
    os.write(1, ('\\x1b[2J\\x1b[H' + (trust if asking else 'fake agent ready\\r\\n\\u276f ')).encode())
signal.signal(signal.SIGWINCH, draw)
draw()
while True:
    b = os.read(0, 4096)
    if not b:
        break
    if not asking:
        with open('got', 'ab') as f:
            f.write(b)
    elif b in (b'\\x1b', b'2', b'\\x1b[27u'):
        sys.exit(1)
    elif b'\\r' in b or b'1' in b:
        asking = False
        draw()
`;

type SendRow = { id: string; status: string };
type Snap = { state: string; agent_ended?: boolean; send_queue?: SendRow[]; send_log?: SendRow[] };
type Frame = { id?: number; request?: { op: string; [k: string]: unknown }; response?: { Ok?: unknown; Err?: string }; event?: string; sessions?: Snap[] };
type Wire = {
  /** A request of the page's: a frame returned here answers it, and the core never sees it. */
  out?: (frame: Frame) => { Ok: unknown } | { Err: string } | undefined;
  /** A frame of the core's, changed in place before the page sees it. */
  in?: (frame: Frame) => void;
};

/** Sits between the page and its core. Call it before the window opens. */
const wire = (app: Page, hooks: Wire) =>
  app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const frame = typeof m === 'string' ? (JSON.parse(m) as Frame) : undefined;
      const answer = frame && hooks.out?.(frame);
      if (answer) ws.send(JSON.stringify({ id: frame.id, response: answer }));
      else server.send(m);
    });
    server.onMessage((m) => {
      if (typeof m !== 'string') return ws.send(m);
      const frame = JSON.parse(m) as Frame;
      hooks.in?.(frame);
      ws.send(JSON.stringify(frame));
    });
  });

/** The snapshot's held rows move to the send log with `status`, as the core retires them. */
const retire = (frame: Frame, status: string, live: boolean) => {
  for (const s of frame.event === 'snapshot' ? (frame.sessions ?? []) : []) {
    if ((s.state === 'running' && !s.agent_ended) !== live) continue;
    const rows = [...(s.send_queue ?? []), ...(s.send_log ?? [])].map((r) => (r.status === 'queued' || r.status === 'canceled' ? { ...r, status } : r));
    if (rows.length) [s.send_queue, s.send_log] = [[], rows];
  }
};

const KEY = 'nunchiro.composer.landing.v1';
const stored = (app: Page) => app.evaluate((k) => localStorage.getItem(k) ?? '[]', KEY);
const landingBox = (page: Page) => page.locator('.composer[data-landing] textarea');

/** The words wait behind the trust question: the question's card is up. */
async function heldAtTrust(app: Page, text: string) {
  await box(app).fill(text);
  await box(app).press('Enter');
  await expect(app.locator('.composer .deccard.docked [data-act="deny"]')).toBeVisible({ timeout: 15_000 });
  await expect(app.locator('.composer .queued.held')).toContainText(text.split('\n')[0]);
}

type Row = { id: string; kind: string; project: string; state: string };
const agents = (core: Core) => (core.cli('snapshot', '--json').sessions as Row[]).filter((s) => s.kind === 'claude');
const got = (project: string) => (fs.existsSync(path.join(project, 'got')) ? fs.readFileSync(path.join(project, 'got'), 'utf8') : '');
const box = (page: Page) => page.locator('.composer textarea').first();

/** The front tab's own ✕, drawn on hover. */
async function closeTab(app: Page) {
  await app.locator('.tab[data-tab][aria-selected="true"]').hover();
  await app.locator('[aria-label^="Close tab "]').first().click();
}

/** The start screen of a window that has a project: its one tab, a shell, is closed. */
async function landing(app: Page, core: Core, untrusted = false) {
  fs.writeFileSync(path.join(core.home, 'bin/claude'), FAKE, { mode: 0o700 });
  const project = gitRepo(core, 'repo');
  if (untrusted) fs.writeFileSync(path.join(project, 'untrusted'), '');
  core.shell(project, 'sh');
  await openWindow(app);
  await closeTab(app);
  await expect(app.locator('.tab[data-tab]')).toHaveCount(0);
  return project;
}

test('landing_composer_starts_a_session_and_sends_the_first_prompt', async ({ app, core }) => {
  const project = await landing(app, core);
  await expect(box(app)).toBeEnabled();
  await expect(box(app)).toHaveAttribute('placeholder', 'Ask anything to start a session in repo');
  await box(app).fill('hello from the start screen');
  await box(app).press('Enter');
  await expect.poll(() => agents(core).length).toBe(1);
  await expect(app.locator(`.tab[data-tab="${agents(core)[0].id}"]`)).toHaveAttribute('aria-selected', 'true');
  await expect.poll(() => got(project)).toContain('hello from the start screen');
  await expect(box(app)).toHaveValue(''); // the new session's own box
  // Handed off: the start screen's box does not hold the words any more.
  await closeTab(app);
  await expect(box(app)).toHaveValue('');
});

test('landing_composer_send_button_and_shift_enter', async ({ app, core }) => {
  const project = await landing(app, core);
  await box(app).fill('first line');
  await box(app).press('Shift+Enter');
  await box(app).pressSequentially('second line');
  expect(agents(core)).toHaveLength(0);
  await app.locator('.composer button.send').click();
  await expect.poll(() => got(project)).toContain('second line');
  expect(got(project)).toContain('first line');
  expect(agents(core)).toHaveLength(1);
});

test('landing_composer_queues_behind_the_trust_question: Yes sends the queued prompt', async ({ app, core }) => {
  const project = await landing(app, core, true);
  await box(app).fill('wait for trust');
  await box(app).press('Enter');
  const card = app.locator('.composer .deccard.docked');
  await expect(card.locator('[data-act="trust"]')).toBeVisible({ timeout: 15_000 });
  await expect(app.locator('.composer .queued.held')).toContainText('wait for trust');
  expect(got(project)).toBe('');
  await card.locator('[data-act="trust"]').click();
  await expect.poll(() => got(project)).toContain('wait for trust');
  await expect(app.locator('.composer .queued.held')).toHaveCount(0);
});

test('landing_composer_queues_behind_the_trust_question: No brings the words back to the start screen', async ({ app, core }) => {
  const project = await landing(app, core, true);
  await box(app).fill('keep my words');
  await box(app).press('Enter');
  const card = app.locator('.composer .deccard.docked');
  await expect(card.locator('[data-act="deny"]')).toBeVisible({ timeout: 15_000 });
  await card.locator('[data-act="deny"]').click();
  await expect(app.locator('.composer[data-landing] textarea')).toHaveValue('keep my words', { timeout: 15_000 });
  expect(got(project)).toBe('');
  await expect(app.locator('.pane-status')).toContainText('your text is back');
});

test('landing_composer_queues_behind_the_trust_question: a reload keeps the words for a No', async ({ app, core }) => {
  await landing(app, core, true);
  await box(app).fill('still here after a reload');
  await box(app).press('Enter');
  const no = app.locator('.composer .deccard.docked [data-act="deny"]');
  await expect(no).toBeVisible({ timeout: 15_000 });
  await app.reload();
  await no.click();
  await expect(app.locator('.composer[data-landing] textarea')).toHaveValue('still here after a reload', { timeout: 15_000 });
});

test('landing_composer_queues_behind_the_trust_question: Edit gives the words to that session, once', async ({ app, core }) => {
  await landing(app, core, true);
  await box(app).fill('take it back');
  await box(app).press('Enter');
  await app.locator('.composer .queued.held').getByRole('button', { name: 'Edit' }).click();
  await expect(box(app)).toHaveValue('take it back');
  await box(app).blur(); // the card waits while the owner types
  const no = app.locator('.composer .deccard.docked [data-act="deny"]');
  await no.click();
  await expect(no).toHaveCount(0, { timeout: 15_000 });
  await closeTab(app);
  await expect(app.locator('.composer[data-landing] textarea')).toHaveValue('');
});

test('landing_composer_starts_in_the_selected_project', async ({ app, core }) => {
  fs.writeFileSync(path.join(core.home, 'bin/claude'), FAKE, { mode: 0o700 });
  const first = gitRepo(core, 'repo');
  const other = gitRepo(core, 'other');
  core.shell(first, 'sh');
  const second = core.shell(other, 'ot');
  await openWindow(app);
  await goTab(app, core, second.id);
  await closeTab(app);
  await expect(box(app)).toHaveAttribute('placeholder', 'Ask anything to start a session in other');
  await box(app).fill('in the other one');
  await box(app).press('Enter');
  await expect.poll(() => got(other)).toContain('in the other one');
  expect(agents(core)[0].project).toBe(other);
});

test('landing_composer_keeps_the_words_when_the_start_fails, over a reload', async ({ app, core }) => {
  const project = await landing(app, core);
  await expect(box(app)).toBeEnabled();
  fs.rmSync(project, { recursive: true, force: true });
  await box(app).fill('do not lose me');
  await box(app).press('Enter');
  await expect(app.getByText(/Not started:/)).toBeVisible();
  await expect(box(app)).toHaveValue('do not lose me');
  await app.reload();
  await expect(box(app)).toHaveValue('do not lose me');
});

test('landing_composer_with_no_project_offers_add_project', async ({ app }) => {
  await openWindow(app);
  await expect(box(app)).toBeEnabled();
  await expect(box(app)).toHaveAttribute('placeholder', 'Add a project to start a session');
  const add = app.locator('.composer button[type="button"]', { hasText: 'Add project' });
  await add.click();
  const chooser = app.getByRole('dialog', { name: 'Add project' });
  await expect(chooser).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(chooser).toHaveCount(0);
  await box(app).fill('typed before a project');
  await box(app).press('Enter');
  await expect(chooser).toBeVisible();
  await app.keyboard.press('Escape');
  await expect(box(app)).toHaveValue('typed before a project');
});

test('landing_composer_stays_hidden_on_a_view_tab', async ({ app, core }) => {
  await landing(app, core);
  await expect(app.locator('.composer')).toHaveCount(1);
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Schedules' }).click();
  await app.getByRole('button', { name: 'Open as a tab' }).click();
  await expect(app.getByRole('tab', { name: 'Schedules' })).toHaveAttribute('aria-selected', 'true');
  await expect(app.locator('.composer')).toHaveCount(0);
});

test('landing_composer_double_send_starts_one_session_and_sends_once', async ({ app, core }) => {
  const ops: string[] = [];
  await wire(app, { out: (f) => void (f.request && ops.push(f.request.op)) });
  const project = await landing(app, core);
  const count = (op: string) => ops.filter((o) => o === op).length;
  const once = async (text: string, total: number) => {
    await expect.poll(() => got(project)).toContain(text);
    expect([count('start'), count('agent_prompt'), agents(core).length]).toEqual([total, total, total]);
  };
  await box(app).fill('only once');
  // Both presses in one task: no render comes between them to disable the button.
  await app.locator('.composer button.send').evaluate((b: HTMLButtonElement) => (b.click(), b.click()));
  await once('only once', 1);
  await closeTab(app);
  await box(app).fill('enter once');
  await box(app).evaluate((el) => {
    for (let i = 0; i < 2; i++) el.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }));
  });
  await once('enter once', 2);
});

test('landing_composer_declined_in_the_background: the dead tab closes and focus stays', async ({ app, core }) => {
  const project = await landing(app, core, true);
  await heldAtTrust(app, 'keep my words');
  const id = agents(core)[0].id;
  const other = core.shell(project, 'other');
  await goTab(app, core, other.id);
  core.run(['agent', 'send-keys', id, 'esc']);
  await expect(app.locator('.pane-status')).toContainText('your text is back', { timeout: 15_000 });
  await expect(app.locator(`.tab[data-tab="${id}"]`)).toHaveCount(0);
  await expect(app.locator(`.tab[data-tab="${other.id}"]`)).toHaveAttribute('aria-selected', 'true');
  await closeTab(app);
  await expect(landingBox(app)).toHaveValue('keep my words');
});

test('landing_composer_on_a_remote_session_sends_the_prompt_through_remote', async ({ app, core }) => {
  const sent: Frame['request'][] = [];
  const starts = new Set<number>();
  await wire(app, {
    out: (f) => {
      if (f.request?.op === 'start') starts.add(f.id!);
      if (f.request?.op === 'agent_prompt' || (f.request?.op === 'remote' && (f.request.request as { op: string }).op === 'agent_prompt')) {
        sent.push(f.request);
        return { Ok: {} };
      }
    },
    // The core has no second machine: its start reply is given one.
    in: (f) => {
      const ok = f.response?.Ok as { session?: { machine?: string } } | undefined;
      if (starts.has(f.id!) && ok?.session) ok.session.machine = 'far';
    },
  });
  await landing(app, core);
  await box(app).fill('over there');
  await box(app).press('Enter');
  await expect.poll(() => sent.length).toBe(1);
  expect(sent[0]).toEqual({ op: 'remote', machine: 'far', request: { op: 'agent_prompt', id: agents(core)[0].id, text: 'over there' } });
});

test('landing_composer_retries_a_screen_that_is_not_settled', async ({ app, core }) => {
  let prompts = 0;
  await wire(app, { out: (f) => (f.request?.op === 'agent_prompt' && ++prompts <= 2 ? { Err: 'screen not current, try again' } : undefined) });
  const project = await landing(app, core);
  await box(app).fill('after the redraw');
  await box(app).press('Enter');
  await expect.poll(() => got(project)).toContain('after the redraw');
  expect(prompts).toBe(3); // the third one reached the core's own send
});

test('landing_composer_failed_send_while_running: the words go to that session box', async ({ app, core }) => {
  let fail = false;
  await wire(app, { in: (f) => void (fail && retire(f, 'failed', true)) });
  const project = await landing(app, core, true);
  await heldAtTrust(app, 'did not go in');
  fail = true;
  core.shell(project, 'poke'); // a new snapshot
  await expect(box(app)).toHaveValue('did not go in', { timeout: 15_000 });
  await expect(app.locator('.pane-status')).toContainText('did not take your message');
  await expect(app.locator('.composer button.send')).toBeEnabled();
  await expect.poll(() => stored(app)).toBe('[]');
});

test('landing_composer_failed_send_of_an_ended_session: the words go to the start screen', async ({ app, core }) => {
  await wire(app, { in: (f) => retire(f, 'failed', false) });
  await landing(app, core, true);
  await heldAtTrust(app, 'failed and gone');
  await app.locator('.composer .deccard.docked [data-act="deny"]').click();
  await expect(landingBox(app)).toHaveValue('failed and gone', { timeout: 15_000 });
});

/** A window that sees the held row canceled while the agent still runs, from `cancel()` on. */
async function canceledWhileRunning(app: Page, core: Core, text: string) {
  let on = false;
  await wire(app, { in: (f) => void (on && retire(f, 'canceled', true)) });
  const project = await landing(app, core, true);
  await heldAtTrust(app, text);
  const id = agents(core)[0].id;
  on = true;
  core.shell(project, 'poke'); // a new snapshot
  await expect(app.locator('.composer .queued.held')).toHaveCount(0);
  return () => core.run(['agent', 'send-keys', id, 'esc']);
}

/** Closes every tab in front, down to the start screen. */
async function closeAll(app: Page) {
  while (await app.locator('.tab[data-tab][aria-selected="true"]').count()) await closeTab(app);
}

test('landing_composer_canceled_while_running: a later exit does not bring the words back', async ({ app, core }) => {
  const exit = await canceledWhileRunning(app, core, 'canceled elsewhere');
  await app.waitForTimeout(5_500); // past CUT_MS: this cancel was no session end
  exit();
  await expect(app.locator('.composer .deccard.docked')).toHaveCount(0, { timeout: 15_000 });
  await expect.poll(() => stored(app)).toBe('[]');
  await closeAll(app);
  await expect(landingBox(app)).toHaveValue('');
});

test('landing_composer_canceled_just_before_the_agent_shows_ended: the words still come back', async ({ app, core }) => {
  const exit = await canceledWhileRunning(app, core, 'the end canceled it');
  exit();
  await expect(app.locator('.pane-status')).toContainText('your text is back', { timeout: 15_000 });
  await closeAll(app);
  await expect(landingBox(app)).toHaveValue('the end canceled it');
});

test('landing_composer_blocked_storage: a No still brings the words back', async ({ app, core }) => {
  await app.addInitScript((key) => {
    const set = Storage.prototype.setItem;
    Storage.prototype.setItem = function (k: string, v: string) {
      if (k === key) throw new DOMException('full', 'QuotaExceededError');
      set.call(this, k, v);
    };
  }, KEY);
  await landing(app, core, true);
  await heldAtTrust(app, 'kept in memory');
  await app.locator('.composer .deccard.docked [data-act="deny"]').click();
  await expect(landingBox(app)).toHaveValue('kept in memory', { timeout: 15_000 });
});

test('landing_composer_storage: a pasted env value is never stored, and still comes back', async ({ app, core }) => {
  const text = 'claude mcp add demo -e TOKEN=s3cr3t-value -- npx demo-server';
  await landing(app, core, true);
  await heldAtTrust(app, text);
  await expect.poll(() => stored(app)).toContain('claude mcp add demo');
  expect(await stored(app)).not.toContain('s3cr3t-value');
  await app.locator('.composer .deccard.docked [data-act="deny"]').click();
  await expect(landingBox(app)).toHaveValue(text, { timeout: 15_000 });
});

test('landing_composer_storage: an entry whose session never showed is dropped after a day', async ({ app }) => {
  const day = 24 * 60 * 60 * 1000;
  await app.addInitScript(
    ({ key, rows }) => localStorage.setItem(key, JSON.stringify(rows)),
    { key: KEY, rows: [{ id: 'gone-long-ago', send: 's1', text: 'old', at: Date.now() - 2 * day }, { id: 'gone-just-now', send: 's2', text: 'new', at: Date.now() }] },
  );
  await openWindow(app);
  await expect.poll(async () => (JSON.parse(await stored(app)) as { id: string }[]).map((h) => h.id)).toEqual(['gone-just-now']);
});

test('landing_composer_storage: a snapshot that changes nothing writes nothing', async ({ app, core }) => {
  await app.addInitScript((key) => {
    const set = Storage.prototype.setItem;
    Storage.prototype.setItem = function (k: string, v: string) {
      if (k === key) (window as unknown as { writes: number }).writes = ((window as unknown as { writes?: number }).writes ?? 0) + 1;
      set.call(this, k, v);
    };
  }, KEY);
  const writes = () => app.evaluate(() => (window as unknown as { writes?: number }).writes ?? 0);
  const project = await landing(app, core, true);
  await heldAtTrust(app, 'waiting');
  await expect.poll(() => stored(app)).toContain('"seen":true');
  const before = await writes();
  for (const label of ['one', 'two']) {
    const sh = core.shell(project, label);
    await goTab(app, core, sh.id); // the window has the new snapshot
  }
  expect(await writes()).toBe(before);
});
