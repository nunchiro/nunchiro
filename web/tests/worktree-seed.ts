// A git project `repo` with one commit, for the worktree rows (worktree-row-names.spec.ts, and the themes sweep).
import { execFileSync } from 'node:child_process';
import type { Core } from './fixtures';

export const git = (dir: string, ...a: string[]) => execFileSync('git', ['-C', dir, '-c', 'user.name=t', '-c', 'user.email=t@example.invalid', ...a], { encoding: 'utf8' });
export const repo = (core: Core) => {
  const p = core.project('repo');
  git(p, 'init', '-q', '-b', 'main');
  git(p, 'commit', '-q', '--allow-empty', '-m', 'init');
  return p;
};
