// The Diff header's Commit, run by the app: the button opens a form under the header; Write with AI fills the message
// from the uncommitted changes (one print-mode run of the session's Claude, not a prompt in its conversation); the
// person edits it, and Commit commits every change with that message through the app's own git. No agent prompt.
import type { Page } from '@playwright/test';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { expect, openWindow, REPO, test, type Core } from './fixtures';

const git = (dir: string, ...args: string[]) =>
  execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'gc.auto=0', ...args], { encoding: 'utf8' }).trim();

const ANSWER = JSON.stringify({ type: 'result', is_error: false, result: JSON.stringify({ title: 'Fix the login check', body: 'It compared the wrong field.' }) });

/** A project on `main`, no remote; a worktree on `fix-login` with an edit and a new file; a Claude session in it whose
 *  `claude -p` (Write with AI) logs its stdin and answers ANSWER. */
function setup(core: Core) {
  const project = core.project('demo');
  git(project, 'init', '-q', '-b', 'main');
  fs.writeFileSync(path.join(project, 'login.ts'), 'export const a = 1;\n');
  git(project, 'add', '-A');
  git(project, 'commit', '-q', '-m', 'init');
  const bin = path.join(core.home, 'bin');
  fs.copyFileSync(path.join(REPO, 'crates/nunchiro/tests/fixtures/claude-picker'), path.join(bin, 'claude-picker'));
  fs.writeFileSync(path.join(core.home, 'claude-out'), ANSWER);
  fs.writeFileSync(
    path.join(bin, 'claude'),
    `#!/bin/sh\nif [ "$1" = -p ]; then /bin/cat > '${core.home}/claude-stdin'; /bin/cat '${core.home}/claude-out'; exit; fi\nexec '${bin}/claude-picker' "$@"\n`,
    { mode: 0o700 },
  );
  const w = (core.cli('worktree', 'create', '--project', project, '--branch', 'fix-login', '--no-focus').worktrees as { path: string; branch: string }[]).find((x) => x.branch === 'fix-login')!;
  const s = core.cli('session', 'start', '--kind', 'claude', '--project', w.path, '--label', 'calm').session as { id: string; cwd: string };
  git(s.cwd, 'config', 'user.name', 't');
  git(s.cwd, 'config', 'user.email', 't@example.com');
  fs.writeFileSync(path.join(s.cwd, 'login.ts'), 'export const a = 2;\n');
  fs.writeFileSync(path.join(s.cwd, 'check.ts'), 'export const b = 1;\n');
  return s;
}

/** Every request the window sends, by op. */
async function spy(app: Page) {
  const sent: { op: string; [k: string]: unknown }[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op) sent.push(msg.request);
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
  });
  return sent;
}

const diffIcon = (page: Page) => page.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Diff', exact: true });
const shot = (page: Page, name: string) => page.screenshot({ path: path.join(REPO, '.scratch/shots', `git-commit-${name}-${test.info().project.name}.png`) });

test('git commit: Write with AI fills the message, the person edits it, and the app commits every change', async ({ app, core }) => {
  const s = setup(core);
  const head = git(s.cwd, 'rev-parse', 'HEAD');
  const sent = await spy(app);
  await openWindow(app);
  await diffIcon(app).click();
  const dock = app.getByRole('complementary', { name: 'Diff' });
  await dock.getByRole('button', { name: 'Commit', exact: true }).click();
  const form = dock.getByRole('form', { name: 'Commit' });
  const field = form.getByRole('textbox', { name: 'Commit message' });
  await expect(field).toBeFocused();
  // An empty subject commits nothing.
  await expect(form.getByRole('button', { name: 'Commit all files', exact: true })).toHaveAttribute('aria-disabled', 'true');
  await form.getByRole('button', { name: 'Write with AI' }).click();
  await expect(field).toHaveValue('Fix the login check\n\nIt compared the wrong field.');
  await expect(form).toContainText('Written by Claude from the diff.');
  await expect(form).toContainText('2 of 2 files');
  // The run read the uncommitted changes, the new file too, fenced as data.
  const stdin = fs.readFileSync(path.join(core.home, 'claude-stdin'), 'utf8');
  expect(stdin).toMatch(/^Write a git commit message/);
  expect(stdin).toContain('?? check.ts');
  expect(stdin).toContain('+export const a = 2;');
  // The new file's opening, so the message can say what it adds.
  expect(stdin).toMatch(/name="new files">\n--- check\.ts\nexport const b = 1;/);
  await shot(app, 'written');
  await field.fill('Fix the login check\n\nIt compared the wrong field; now it reads the user id.');
  await form.getByRole('button', { name: 'Commit all files', exact: true }).click();
  const done = dock.getByRole('status').filter({ hasText: 'Committed' });
  await expect(done).toContainText(': Fix the login check');
  const now = git(s.cwd, 'rev-parse', 'HEAD');
  await expect(done).toContainText(`Committed ${now.slice(0, 7)}: Fix the login check`);
  expect(now).not.toBe(head);
  expect(git(s.cwd, 'log', '-1', '--format=%B')).toBe('Fix the login check\n\nIt compared the wrong field; now it reads the user id.');
  expect(git(s.cwd, 'status', '--porcelain')).toBe('');
  expect(git(s.cwd, 'show', '--name-only', '--format=', 'HEAD').split('\n').sort()).toEqual(['check.ts', 'login.ts']);
  expect(sent.filter((r) => r.op === 'agent_prompt')).toEqual([]);
  expect(sent.filter((r) => r.op === 'commit_draft')).toMatchObject([{ session: s.id }]);
  expect(sent.filter((r) => r.op === 'git_commit')).toMatchObject([{ session: s.id, head, changes: expect.stringMatching(/^[0-9a-f]{64}$/) }]);
  await shot(app, 'committed');
});

test('git commit: a commit made after the form opened is refused; Esc cancels and keeps the typed message', async ({ app, core }) => {
  const s = setup(core);
  await openWindow(app);
  await diffIcon(app).click();
  const dock = app.getByRole('complementary', { name: 'Diff' });
  const button = dock.getByRole('button', { name: 'Commit', exact: true });
  await button.click();
  const form = dock.getByRole('form', { name: 'Commit' });
  await form.getByRole('textbox', { name: 'Commit message' }).fill('Mine');
  await app.keyboard.press('Escape');
  await expect(form).toHaveCount(0);
  await button.click();
  await expect(form.getByRole('textbox', { name: 'Commit message' })).toHaveValue('Mine');
  await expect(form.getByRole('button', { name: 'Commit all files', exact: true })).not.toHaveAttribute('aria-disabled', 'true');
  git(s.cwd, 'commit', '-q', '--allow-empty', '-m', 'made after the form opened');
  const now = git(s.cwd, 'rev-parse', 'HEAD');
  await form.getByRole('button', { name: 'Commit all files', exact: true }).click();
  await expect(form).toContainText(`Not committed: the branch changed after this was shown (new head ${now.slice(0, 7)}). Look again.`);
  expect(git(s.cwd, 'rev-parse', 'HEAD')).toBe(now);
  expect(git(s.cwd, 'status', '--porcelain')).not.toBe('');
});

test('git commit: a file written after the form opened is refused, nothing staged; reopening takes it in', async ({ app, core }) => {
  const s = setup(core);
  const head = git(s.cwd, 'rev-parse', 'HEAD');
  await openWindow(app);
  await diffIcon(app).click();
  const dock = app.getByRole('complementary', { name: 'Diff' });
  const button = dock.getByRole('button', { name: 'Commit', exact: true });
  await button.click();
  const form = dock.getByRole('form', { name: 'Commit' });
  await form.getByRole('textbox', { name: 'Commit message' }).fill('Fix the login check');
  const commit = form.getByRole('button', { name: 'Commit all files', exact: true });
  await expect(commit).not.toHaveAttribute('aria-disabled', 'true'); // the form has what it opened on
  // An agent's turn writes a file the person never saw in this form.
  fs.writeFileSync(path.join(s.cwd, 'agent.ts'), 'export const c = 1;\n');
  await commit.click();
  await expect(form).toContainText('Not committed: the files changed since you opened this. Review them again.');
  expect(git(s.cwd, 'rev-parse', 'HEAD')).toBe(head);
  expect(git(s.cwd, 'diff', '--cached', '--name-only')).toBe('');
  await app.keyboard.press('Escape');
  await button.click();
  await expect(commit).not.toHaveAttribute('aria-disabled', 'true');
  await commit.click();
  await expect(dock.getByRole('status').filter({ hasText: 'Committed' })).toContainText(': Fix the login check');
  expect(git(s.cwd, 'show', '--name-only', '--format=', 'HEAD').split('\n').sort()).toEqual(['agent.ts', 'check.ts', 'login.ts']);
});

/** Two edited files, one renamed, one new: the picks of the tests below. */
function several(core: Core) {
  const s = setup(core);
  fs.mkdirSync(path.join(s.cwd, 'src'));
  fs.writeFileSync(path.join(s.cwd, 'src/old name.ts'), Array.from({ length: 30 }, (_, i) => `export const v${i} = ${i};\n`).join(''));
  git(s.cwd, 'add', 'src');
  git(s.cwd, 'commit', '-q', '-m', 'src');
  git(s.cwd, 'mv', 'src/old name.ts', 'src/new name.ts');
  return s;
}
async function openForm(app: Page) {
  await openWindow(app);
  await diffIcon(app).click();
  const dock = app.getByRole('complementary', { name: 'Diff' });
  await dock.getByRole('button', { name: 'Commit', exact: true }).click();
  const form = dock.getByRole('form', { name: 'Commit' });
  await form.getByRole('textbox', { name: 'Commit message' }).fill('Fix the login check');
  return { dock, form };
}

test('git commit: only the chosen files go in, a rename with both its names; the others stay as they were', async ({ app, core }) => {
  const s = several(core);
  const sent = await spy(app);
  const { dock, form } = await openForm(app);
  const box = (name: RegExp) => form.getByRole('checkbox', { name });
  await expect(form.getByRole('checkbox')).toHaveCount(3);
  for (const b of await form.getByRole('checkbox').all()) await expect(b).toBeChecked();
  await expect(form).toContainText('3 of 3 files');
  const rows = form.locator('label:has(input[type="checkbox"])');
  const at = async (i: number) => (await rows.nth(i).boundingBox())!;
  const [one, two] = [await at(0), await at(1)];
  expect(two.y, 'the rows stand below each other').toBeGreaterThanOrEqual(one.y + one.height);
  expect((await rows.first().locator('..').boundingBox())!.height, 'the list is higher than one row').toBeGreaterThan(one.height);
  await expect(rows).toHaveText([/^login\.ts\s*\+1 −1$/, /^new name\.ts src\s*\+0 −0$/, /^check\.ts\s*new file$/]);
  await shot(app, 'all');
  // None: nothing to commit, the button is off and a click sends nothing.
  await form.getByRole('button', { name: 'None', exact: true }).click();
  const none = form.getByRole('button', { name: 'Commit', exact: true });
  await expect(none).toHaveAttribute('aria-disabled', 'true');
  await none.click({ force: true }); // a plain click waits until the button is on
  await form.getByRole('button', { name: 'All', exact: true }).click();
  await expect(form).toContainText('3 of 3 files');
  await box(/login/).uncheck();
  await expect(form).toContainText('1 file stays uncommitted.');
  await box(/check/).uncheck();
  await expect(form).toContainText('1 of 3 files');
  await expect(form).toContainText('2 files stay uncommitted.');
  await shot(app, 'some');
  await form.getByRole('button', { name: 'Commit 1 file', exact: true }).click();
  await expect(dock.getByRole('status').filter({ hasText: 'Committed' })).toContainText(': Fix the login check');
  expect(git(s.cwd, 'show', '--no-renames', '--name-status', '--format=', 'HEAD')).toBe('A\tsrc/new name.ts\nD\tsrc/old name.ts');
  expect(git(s.cwd, 'status', '--porcelain')).toBe('M login.ts\n?? check.ts');
  const asks = sent.filter((r) => r.op === 'git_commit');
  expect(asks).toHaveLength(1);
  expect(asks[0]).toMatchObject({ some: { files: ['src/new name.ts'], changes: expect.stringMatching(/^[0-9a-f]{64}$/) } });
  expect(asks[0]).not.toHaveProperty('changes'); // an older core finds no fingerprint and refuses
});

test('git commit: Write with AI reads only the chosen files', async ({ app, core }) => {
  const s = several(core);
  fs.writeFileSync(path.join(s.cwd, 'left.ts'), 'export const left = 1;\n');
  const { form } = await openForm(app);
  await form.getByRole('checkbox', { name: /login/ }).uncheck();
  await form.getByRole('checkbox', { name: /left/ }).uncheck();
  await form.getByRole('button', { name: 'Write with AI' }).click();
  await expect(form.getByRole('textbox', { name: 'Commit message' })).toHaveValue('Fix the login check\n\nIt compared the wrong field.');
  const stdin = fs.readFileSync(path.join(core.home, 'claude-stdin'), 'utf8');
  expect(stdin).toContain('new name.ts');
  expect(stdin).toContain('--- check.ts\nexport const b = 1;');
  expect(stdin).not.toMatch(/login\.ts|left/);
});

test('git commit: a change of a file that is not chosen is refused too', async ({ app, core }) => {
  const s = several(core);
  const head = git(s.cwd, 'rev-parse', 'HEAD');
  const { form } = await openForm(app);
  await form.getByRole('checkbox', { name: /login/ }).uncheck();
  fs.writeFileSync(path.join(s.cwd, 'login.ts'), 'export const a = 3;\n');
  await form.getByRole('button', { name: 'Commit 2 files', exact: true }).click();
  await expect(form).toContainText('Not committed: the files changed since you opened this. Review them again.');
  expect(git(s.cwd, 'rev-parse', 'HEAD')).toBe(head);
});

test('git commit: an older core sends no list, so the form offers only every change', async ({ app, core }) => {
  const s = several(core);
  const sent: { op: string; [k: string]: unknown }[] = [];
  await app.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const msg = typeof m === 'string' ? JSON.parse(m) : null;
      if (msg?.request?.op === 'git_commit') sent.push(msg.request);
      server.send(m);
    });
    server.onMessage((m) => ws.send(typeof m === 'string' && m.includes('"commit_draft"') ? m.replace(/,"files":\[.*?\](?=[,}])/, '') : m));
  });
  const { dock, form } = await openForm(app);
  await expect(form).toContainText('Commits every change in this repository, new files too.');
  await expect(form.getByRole('checkbox')).toHaveCount(0);
  await form.getByRole('button', { name: 'Commit', exact: true }).click();
  await expect(dock.getByRole('status').filter({ hasText: 'Committed' })).toContainText(': Fix the login check');
  expect(git(s.cwd, 'status', '--porcelain')).toBe('');
  expect(sent).toMatchObject([{ changes: expect.stringMatching(/^[0-9a-f]{64}$/) }]);
  expect(sent[0]).not.toHaveProperty('some');
});

/** The Inspector's git block, on the real core: its branch, Commit and counts come from `diff_list`'s git facts. */
async function inspector(app: Page) {
  await openWindow(app);
  await app.getByRole('navigation', { name: 'Right bar' }).getByRole('button', { name: 'Inspector', exact: true }).click();
  const w = app.locator('.sbar[data-widget="inspector"] .insp');
  await expect(w.getByRole('button', { name: 'Select ref' })).toHaveText('fix-login');
  return w;
}

test('git commit: the Inspector shows the branch, opens the form with the choice of files, and commits only the chosen ones', async ({ app, core }) => {
  const s = setup(core);
  const sent = await spy(app);
  const state = () => [git(s.cwd, 'rev-parse', 'HEAD'), git(s.cwd, 'status', '--porcelain')];
  const before = state();
  const w = await inspector(app);
  const button = w.getByRole('button', { name: 'Commit', exact: true });
  await button.click();
  // The press opens the Diff's form with its list of files, and commits nothing by itself.
  const form = w.getByRole('form', { name: 'Commit' });
  await expect(form).toContainText('2 of 2 files');
  await expect(form.getByRole('checkbox')).toHaveCount(2);
  for (const b of await form.getByRole('checkbox').all()) await expect(b).toBeChecked();
  const all = form.getByRole('button', { name: 'Commit all files', exact: true });
  await expect(all).toHaveAttribute('aria-disabled', 'true'); // no message yet
  await all.click({ force: true });
  await app.waitForTimeout(500);
  expect(sent.filter((r) => r.op === 'git_commit')).toEqual([]);
  expect(state()).toEqual(before);
  await form.getByRole('textbox', { name: 'Commit message' }).fill('Fix the login check');
  await form.getByRole('checkbox', { name: 'check.ts' }).uncheck();
  await form.getByRole('button', { name: 'Commit 1 file', exact: true }).click();
  await expect(form).toHaveCount(0);
  expect(git(s.cwd, 'log', '-1', '--format=%s')).toBe('Fix the login check');
  expect(git(s.cwd, 'show', '--name-only', '--format=', 'HEAD')).toBe('login.ts');
  // The file that stayed keeps Commit on; with it in, there is nothing left to commit.
  await button.click();
  await form.getByRole('textbox', { name: 'Commit message' }).fill('Add the check');
  await form.getByRole('button', { name: 'Commit all files', exact: true }).click();
  await expect(form).toHaveCount(0);
  expect(git(s.cwd, 'status', '--porcelain')).toBe('');
  await expect(button).toBeDisabled();
});

test('git commit: the Inspector says why Commit is off on the default branch and on no branch', async ({ app, core }) => {
  const s = setup(core);
  git(s.cwd, 'config', 'init.defaultBranch', 'fix-login');
  await app.clock.install();
  const w = await inspector(app);
  const button = w.getByRole('button', { name: 'Commit', exact: true });
  await expect(button).toHaveAttribute('data-tip', 'Not available on the default branch (fix-login). Work in a worktree.');
  await expect(button).toHaveAttribute('aria-disabled', 'true');
  await button.dispatchEvent('click');
  await expect(w.getByRole('form', { name: 'Commit' })).toHaveCount(0);
  git(s.cwd, 'checkout', '-q', '--detach');
  await app.reload();
  await app.getByRole('navigation', { name: 'Right bar' }).waitFor();
  await expect(button).toHaveAttribute('data-tip', 'Create a branch first.');
  // The branch goes away while the form is open: the next read turns Commit off, and the typed message stays.
  const branch = async (...to: string[]) => {
    git(s.cwd, 'checkout', '-q', ...to);
    await app.clock.fastForward(31_000);
  };
  git(s.cwd, 'config', '--unset', 'init.defaultBranch');
  await branch('fix-login');
  await button.click();
  const message = w.getByRole('textbox', { name: 'Commit message' });
  await message.fill('Mine');
  await branch('--detach');
  await expect(button).toHaveAttribute('data-tip', 'Create a branch first.');
  await expect(button).toHaveAttribute('aria-disabled', 'true');
  await expect(message).toHaveCount(0);
  await branch('fix-login');
  await expect(message).toHaveValue('Mine');
  // An agent commits everything while the form is open: nothing is left to commit, so the form goes away too.
  git(s.cwd, 'add', '-A');
  git(s.cwd, 'commit', '-q', '-m', 'By the agent');
  await app.clock.fastForward(31_000);
  await expect(message).toHaveCount(0);
  await expect(button).toBeDisabled();
});
