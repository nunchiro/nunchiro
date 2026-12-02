// A small git project for the ⌘P finder (quick-open.spec.ts, and the themes sweep).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Core } from './fixtures';

export const put = (dir: string, rel: string, text = 'x\n') => {
  fs.mkdirSync(path.dirname(path.join(dir, rel)), { recursive: true });
  fs.writeFileSync(path.join(dir, rel), text);
};

export function setup(core: Core, extra?: (p: string) => void) {
  const p = core.project('quick');
  execFileSync('git', ['init', '-q'], { cwd: p }); // its own repo: the checkout's .gitignore (.scratch) must not hide every file
  put(p, '.gitignore', 'dist/\n');
  put(p, 'dist/tree-bundle.js');
  put(p, 'src/tree/Tree.tsx', 'export const tree = 1;\n');
  put(p, 'src/tree/index.ts');
  put(p, 'src/subtree.ts');
  put(p, 'docs/treehouse.md');
  put(p, 'README.md');
  extra?.(p);
  return core.shell(p, 'quick');
}
