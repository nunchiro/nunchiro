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

test('landing_composer_queues_behind_the_trust_question: Cancel gives the words to that session, once', async ({ app, core }) => {
  await landing(app, core, true);
  await box(app).fill('take it back');
  await box(app).press('Enter');
  await app.locator('.composer .queued.held').getByRole('button').click();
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
