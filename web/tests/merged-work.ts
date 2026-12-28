// Merged worktrees for the tree and Tidy specs: the project's origin is a GitHub repository "as last fetched" (the refs are
// written here, no network), so the real core proves the work of a folder merged and nothing of it is faked.
import type { Core } from './fixtures';
import { git } from './worktree-seed';

const TRUNK = 'refs/remotes/origin/main';

/** New worktrees with merged work and no session. */
export function mergedFolders(core: Core, project: string, ...names: string[]) {
  const all = names.map((branch) => (core.cli('worktree', 'create', '--project', project, '--branch', branch, '--no-focus').worktrees as { path: string; branch: string }[]).find((w) => w.branch === branch)!);
  land(project, ...all);
  return all;
}

/** Commits once in each folder, then merges its branch into origin's main. Call it after the folders were made. */
export function land(project: string, ...folders: { path: string; branch: string }[]) {
  if (!git(project, 'remote').trim()) {
    git(project, 'remote', 'add', 'origin', 'https://github.com/acme/app.git');
    git(project, 'update-ref', TRUNK, 'refs/heads/main');
    git(project, 'symbolic-ref', 'refs/remotes/origin/HEAD', TRUNK);
  }
  for (const f of folders) {
    git(f.path, 'commit', '-q', '--allow-empty', '-m', `work on ${f.branch}`);
    const merge = git(project, 'commit-tree', `${TRUNK}^{tree}`, '-p', TRUNK, '-p', `refs/heads/${f.branch}`, '-m', `merge ${f.branch}`).trim();
    git(project, 'update-ref', TRUNK, merge);
  }
}

/** A message on its way to the window, its folders without the time they were made: work of a folder that had no session
 *  and is less than a day old keeps its row. */
export function aged(msg: { response?: { Ok?: { worktrees?: { facts?: { made_at?: number } }[] } } }) {
  for (const l of msg.response?.Ok?.worktrees ?? []) delete l.facts?.made_at;
  return msg;
}
