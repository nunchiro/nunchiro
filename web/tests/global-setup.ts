import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const REPO = path.resolve(import.meta.dirname, '../..');

/** Where the fixtures run the core (`target/debug/nunchiro` of this checkout), and where cargo puts it. */
export function binPaths(env: NodeJS.ProcessEnv, repo = REPO) {
  const dir = env.CARGO_TARGET_DIR ? path.resolve(repo, env.CARGO_TARGET_DIR) : path.join(repo, 'target');
  return { built: path.join(dir, 'debug/nunchiro'), used: path.join(repo, 'target/debug/nunchiro') };
}

// Stops what the test homes listed in "$1" (one a line; fixtures.ts `Core` adds its own) still run, through each home
// alone, never by a process name: a core that still answers is asked to stop by "$2" (`serve stop` ends its sessions
// and status commands, and never starts a core); where no core answers, the session holders' sockets go, and each
// holder then ends on its own (ticket 416: socket gone for 30 s). Prints one line per home it had to clean.
const SWEEP = `while IFS= read -r h; do
  [ -d "$h" ] && [ ! -L "$h" ] || continue
  if [ -S "$h/core.sock" ] && env -u NUNCHIRO_TOKEN -u NUNCHIRO_SESSION -u NUNCHIRO_MACHINE NUNCHIRO_HOME="$h" HOME="$h/sentinel-home" "$2" serve stop >/dev/null 2>&1; then echo "a core on $h"
  elif [ ! -L "$h/holders" ] && ls "$h"/holders/*.sock >/dev/null 2>&1; then rm -f "$h"/holders/*.sock; echo "session holders of $h"; fi
done < "$1"`;

/** Processes whose command line names one of `homes` (a fake agent, or a core's status command of one). */
function naming(homes: string[]) {
  const ps = execFileSync('/bin/ps', ['-axo', 'pid=,command='], { encoding: 'utf8', maxBuffer: 64 << 20 });
  return ps.split('\n').filter((l) => l.includes(`${path.sep}.scratch${path.sep}p`) && homes.some((h) => l.includes(h + path.sep)));
}

/** The end of a run: fails, naming them, when a test home still has a process, a core or session holders. A core is
 *  stopped and holders are let go here all the same, so a failed run leaves nothing either. Looks only at this run's homes. */
async function leftovers(list: string, bin: string) {
  const homes = [...new Set(fs.readFileSync(list, 'utf8').split('\n').filter(Boolean))];
  const swept = execFileSync('/bin/sh', ['-c', SWEEP, 'sh', list, bin], { encoding: 'utf8' }).split('\n').filter(Boolean);
  // An agent whose core died in its test (a spec's kill -9) ends with its holder, up to 30 s after its home went.
  let left = naming(homes);
  for (const end = Date.now() + 35_000; left.length && Date.now() < end; left = naming(homes)) await new Promise((r) => setTimeout(r, 250));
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
  // sweep once this process is gone.
  const list = path.join(REPO, '.scratch', `web-homes-${process.pid}`);
  fs.mkdirSync(path.dirname(list), { recursive: true });
  fs.writeFileSync(list, '');
  process.env.NUNCHIRO_WEB_HOMES = list; // the workers inherit it
  spawn('/bin/sh', ['-c', `while kill -0 "$3" 2>/dev/null; do sleep 1; done; [ -f "$1" ] || exit 0\n${SWEEP}\nrm -f "$1"`, 'sh', list, used, String(process.pid)], { detached: true, stdio: 'ignore' }).unref();
  return () => leftovers(list, used);
}
