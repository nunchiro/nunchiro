// V2-9a: owner-socket tree edits a spec makes before the window opens (a second window sees an edit at its next load).
// The owner socket answers one request per connection, so each edit connects afresh.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { expect, type Core } from './fixtures';

const OWNER = `const net = require('net'), fs = require('fs'), path = require('path'); const [h, edits] = [process.argv[1], JSON.parse(process.argv[2])];
const token = fs.readFileSync(path.join(h, 'core.token'), 'utf8').trim();
const one = (edit) => new Promise((ok, no) => { const s = net.connect(path.join(h, 'core.sock')); let b = '';
  s.on('connect', () => s.write(JSON.stringify({ token, request: { op: 'tree_edit', edit } }) + '\\n'));
  s.on('data', (d) => { b += d; if (b.includes('\\n')) { s.destroy(); const r = JSON.parse(b); r.Ok ? ok() : no(new Error(JSON.stringify(r))); } }); s.on('error', no); });
(async () => { for (const e of edits) await one(e); })().catch((e) => (console.error(String(e)), process.exit(1)));`;
export const seed = (core: Core, ...edits: object[]) => execFileSync(process.execPath, ['-e', OWNER, core.home, JSON.stringify(edits)], { timeout: 10_000 });

// ponytail: the Other projects line is gone (ticket 370, item 361), so this only writes stale `quiet:` keys the tree ignores; delete it with its callers in specs other lanes own.
export const openQuiet = (core: Core, ...lines: string[]) => seed(core, ...['', ...lines].map((n) => ({ op: 'fold', key: `quiet:${n}`, folded: true })));

/** A project's folder and every worktree of it. */
export function checkouts(dir: string) {
  const list = fs.existsSync(path.join(dir, '.git')) ? execFileSync('git', ['-C', dir, 'worktree', 'list', '--porcelain'], { encoding: 'utf8' }) : '';
  return [...new Set([dir, ...[...list.matchAll(/^worktree (.+)$/gm)].map((m) => m[1])])];
}
/** Lets a project's fake agents ask (`Core.agent`): the trigger file where each of them runs. */
export const arrive = (dir: string, trigger: string) => checkouts(dir).forEach((at) => fs.writeFileSync(path.join(at, trigger), ''));

/** alpha holds the active session; beta was added from its folder and started nothing (project-menu.spec.ts, and the themes sweep). */
export function added(core: Core) {
  const alpha = core.project('alpha');
  const beta = core.project('beta');
  core.shell(alpha, 'notes');
  seed(core, { op: 'add', project: beta, added: true });
  openQuiet(core);
  return { alpha, beta };
}

/** Runs a palette command by its title (tree-groups.spec.ts, and the themes sweep). */
export async function palette(app: Page, query: string) {
  // A name or picker dialog wears the class "palette" too and stays up until the core answers its edit: wait for it to go, or
  // `.palette input` matches two inputs (strict-mode violation) and Meta+K opens the palette over it.
  await expect(app.locator('.palette')).toHaveCount(0);
  await app.keyboard.press('Meta+KeyK');
  const box = app.getByRole('dialog', { name: 'Command palette' });
  await box.getByRole('combobox').fill(query);
  await app.keyboard.press('Enter');
  await expect(box).toHaveCount(0); // the command ran; a dialog it opens is a different element
}
