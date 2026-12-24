import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const REPO = path.resolve(import.meta.dirname, '../..');

/** Where the fixtures run the core (`target/debug/nunchiro` of this checkout), and where cargo puts it. */
export function binPaths(env: NodeJS.ProcessEnv, repo = REPO) {
  const dir = env.CARGO_TARGET_DIR ? path.resolve(repo, env.CARGO_TARGET_DIR) : path.join(repo, 'target');
  return { built: path.join(dir, 'debug/nunchiro'), used: path.join(repo, 'target/debug/nunchiro') };
}

/** Processes whose command line names one of `homes` (a fake agent, or a core's status command of one). */
function naming(homes: string[]) {
  const ps = execFileSync('/bin/ps', ['-axo', 'pid=,command='], { encoding: 'utf8', maxBuffer: 64 << 20 });
  return ps.split('\n').filter((l) => l.includes(`${path.sep}.scratch${path.sep}p`) && homes.some((h) => l.includes(h + path.sep)));
}

/** What tells who started the core on `home`; null when no socket is there. The Core fixture opens `core.log` in the home
 *  before it starts one; a core that a CLI command started has only its own `logs/core.log`. */
function coreNote(home: string): string | null {
  const at = fs.statSync(path.join(home, 'core.sock'), { throwIfNoEntry: false })?.birthtime;
  if (!at) return null;
  const by = fs.existsSync(path.join(home, 'core.log')) ? 'the core.log of the Core fixture is there' : 'no core.log of the Core fixture: something else started it';
  const log = path.join(home, 'logs/core.log');
  const last = fs.existsSync(log) ? fs.readFileSync(log, 'utf8').trimEnd().split('\n').slice(-10) : ['(no logs/core.log)'];
  return [`  started ${at.toISOString()}; ${by}`, ...last.map((l) => `  | ${l}`)].join('\n');
}

/** The end of a run: fails, naming them, when a test home still has a process, a core or session holders. A core is
 *  stopped and holders are let go here all the same (scripts/web-test-homes.sh, which prints a line for each), so a
 *  failed run leaves nothing either. Looks only at this run's homes. */
export async function leftovers(list: string, bin: string) {
  const homes = [...new Set(fs.readFileSync(list, 'utf8').split('\n').filter(Boolean))];
  const notes = new Map(homes.map((h) => [`a core on ${h}`, coreNote(h)])); // read first: the sweep stops the core
  const swept = execFileSync('/bin/sh', [path.join(REPO, 'scripts/web-test-homes.sh'), 'sweep', list, bin], { encoding: 'utf8' }).split('\n').filter(Boolean).map((l) => (notes.get(l) ? `${l}\n${notes.get(l)}` : l));
  // An agent whose core died in its test (a spec's kill -9) ends with its holder: 30 s after its socket went, plus the holder's ticks.
  let left = naming(homes);
  for (const end = Date.now() + 45_000; left.length && Date.now() < end; left = naming(homes)) await new Promise((r) => setTimeout(r, 250));
  fs.rmSync(list, { force: true });
  if (swept.length || left.length) throw new Error(`this run left behind:\n${[...swept, ...left].join('\n')}`);
}

// The fixtures drive the real core binary. It builds where CARGO_TARGET_DIR says (a build folder off the internal disk),
// and only the one binary is linked at target/debug/nunchiro: a symlinked target/ folder breaks the start_secrets tests.
export default function setup() {
  execFileSync('cargo', ['build', '-q', '-p', 'nunchiro'], { cwd: REPO, stdio: 'inherit' });
  const { built, used } = binPaths(process.env);
  if (!fs.existsSync(used) || fs.realpathSync(used) !== fs.realpathSync(built)) {
    fs.mkdirSync(path.dirname(used), { recursive: true });
    fs.rmSync(used, { force: true });
    fs.symlinkSync(built, used);
    if (fs.realpathSync(used) !== fs.realpathSync(built)) throw new Error(`${used} does not reach ${built}`);
  }
  // This run's test homes, for the check at its end (returned: Playwright runs it as the global teardown). A run that
  // is killed never reaches that check, nor a fixture's stop: its cores, their sessions and hung status commands then
  // ran for days. So one watcher, in a session of its own (the signal that ends the run does not end it), does the same
  // sweep once this process is gone (the same script, `watch`).
  const list = path.join(REPO, '.scratch', `web-homes-${process.pid}`);
  fs.mkdirSync(path.dirname(list), { recursive: true });
  fs.writeFileSync(list, '');
  process.env.NUNCHIRO_WEB_HOMES = list; // the workers inherit it
  spawn('/bin/sh', [path.join(REPO, 'scripts/web-test-homes.sh'), 'watch', list, used, String(process.pid)], { detached: true, stdio: 'ignore' }).unref();
  return () => leftovers(list, used);
}
