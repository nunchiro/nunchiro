// The end of a run names a core that still runs (global-setup.ts). The next run may not show it again, so the error itself
// must hold what tells who started it. No page and no real core: a socket and a stub stand in for them.
import { expect, test } from '@playwright/test';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { leftovers } from './global-setup';

const SCRATCH = path.resolve(import.meta.dirname, '../../.scratch');

test('a core left behind is named with its start and the last lines of its log', async () => {
  fs.mkdirSync(SCRATCH, { recursive: true });
  const dir = fs.mkdtempSync(path.join(SCRATCH, 'left-'));
  const cwd = process.cwd();
  const server = net.createServer();
  try {
    const home = path.join(dir, 'home');
    fs.mkdirSync(path.join(home, 'logs'), { recursive: true });
    fs.writeFileSync(path.join(home, 'logs/core.log'), Array.from({ length: 12 }, (_, i) => `line ${i + 1}\n`).join(''));
    process.chdir(home); // a long checkout path passes the limit of a socket's path
    await new Promise<void>((done) => server.listen('core.sock', done));
    process.chdir(cwd);
    const [list, bin] = [path.join(dir, 'list'), path.join(dir, 'bin')];
    fs.writeFileSync(list, `${home}\n`);
    fs.writeFileSync(bin, '#!/bin/sh\nexit 0\n', { mode: 0o700 });
    const error = await leftovers(list, bin).then(() => '', (e: Error) => e.message);
    expect(error).toContain(`a core on ${home}\n  started 2`);
    expect(error).toContain('no core.log of the Core fixture');
    expect(error).toContain('  | line 3\n');
    expect(error).toContain('  | line 12');
    expect(error).not.toContain('  | line 2\n');
  } finally {
    process.chdir(cwd);
    await new Promise((done) => server.close(done));
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
