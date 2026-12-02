// A worktree branch with local commits ahead of a bare origin, and a Claude session in it (git-push.spec.ts, and the
// themes sweep).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { REPO, type Core } from './fixtures';

export const git = (dir: string, ...args: string[]) =>
  execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.com', '-c', 'gc.auto=0', ...args], { encoding: 'utf8' }).trim();

/** A project on `main` pushed to a bare origin, a worktree on `fix-login` with `n` local commits, a Claude session in it.
 *  No gh on PATH, so the button is Push (a PR needs gh). */
export function setup(core: Core, n: number) {
  const origin = core.project('origin.git');
  git(origin, 'init', '-q', '--bare', '-b', 'main');
  const project = core.project('demo');
  git(project, 'init', '-q', '-b', 'main');
  fs.writeFileSync(path.join(project, 'login.ts'), 'export const a = 1;\n');
  git(project, 'add', '-A');
  git(project, 'commit', '-q', '-m', 'init');
  git(project, 'remote', 'add', 'origin', origin);
  git(project, 'push', '-q', '-u', 'origin', 'main');
  git(project, 'remote', 'set-head', 'origin', 'main');
  fs.copyFileSync(path.join(REPO, 'crates/nunchiro/tests/fixtures/claude-picker'), path.join(core.home, 'bin/claude'));
  const w = (core.cli('worktree', 'create', '--project', project, '--branch', 'fix-login', '--no-focus').worktrees as { path: string; branch: string }[]).find((x) => x.branch === 'fix-login')!;
  const s = core.cli('session', 'start', '--kind', 'claude', '--project', w.path, '--label', 'calm').session as { id: string; cwd: string };
  for (let i = 0; i < n; i++) git(s.cwd, 'commit', '-q', '--allow-empty', '-m', `change ${i}`);
  return { origin, s };
}
