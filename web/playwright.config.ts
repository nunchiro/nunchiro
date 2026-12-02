import { defineConfig, devices } from '@playwright/test';
import os from 'node:os';
import path from 'node:path';
import { browsersPath } from './browsers-path';

// Browsers live in the user cache; from the external SSD headless Chromium renders no frames (web/README.md).
process.env.PLAYWRIGHT_BROWSERS_PATH = browsersPath(process.env, os.homedir());
// Another checkout's preview may hold 4173: NUNCHIRO_WEB_PORT moves this run (tests read it through fixtures.ts).
const port = process.env.NUNCHIRO_WEB_PORT ?? '4173';
// Each run builds and serves its own copy of the page (fixtures.ts DIST, same path). In web/dist, a second run's build
// in the same checkout emptied the folder under the first run's server: its windows loaded no script and never showed
// "Connected", more often on a busy Mac, where a build takes longer.
const dist = path.resolve(import.meta.dirname, `../.scratch/web-dist-${port}`);
// Ticket 262: the test build's known sha (about-page.spec.ts `about_page_shows_build_sha`); an outer value is kept.
process.env.NUNCHIRO_BUILD_SHA ??= '5ca1ab1e0d15ea5e';
// A run started with these set points every fixture's `git init` and commit at the caller's repository (11-10: a lane's
// run wrote 44 commits and a core.worktree line into the shared clone). The specs make their own repositories.
for (const k of ['GIT_DIR', 'GIT_WORK_TREE', 'GIT_INDEX_FILE', 'GIT_COMMON_DIR', 'GIT_OBJECT_DIRECTORY', 'GIT_CONFIG_PARAMETERS', 'GIT_CONFIG_COUNT']) delete process.env[k];

export default defineConfig({
  testDir: 'tests',
  globalSetup: './tests/global-setup.ts',
  timeout: 45_000,
  workers: 4,
  reporter: [['list']],
  outputDir: '../.scratch/pw-results',
  use: { baseURL: `http://127.0.0.1:${port}`, trace: 'off' },
  webServer: {
    // Playwright starts this shell as the leader of a process group of its own and ends that group only on its own
    // orderly exit: after a killed run the page server ran on for days. The first part ends the group (this shell's,
    // never another) once the runner, this shell's parent, is gone. It holds neither output pipe: Playwright waits for
    // both to close, so a page build that fails would otherwise be reported only at the 120 s limit, as a timeout.
    command: `(while kill -0 $PPID 2>/dev/null; do sleep 1; done; kill -- -$$) >/dev/null 2>&1 & VITE_FEATURE_FIXTURES=1 pnpm exec vite build --logLevel error --outDir '${dist}' --emptyOutDir && pnpm exec vite preview --outDir '${dist}' --port ${port}`,
    url: `http://127.0.0.1:${port}`,
    reuseExistingServer: false,
    timeout: 120_000,
  },
  // Ticket 1144: a test leaves a run by its tag, never by an inline skip. @chromium and @webkit run in that browser only;
  // @shots (pictures, sweeps, measures, walks on request) and @live (real agents, started by scripts/scenario) run only in
  // their own Chromium project, which exists only when PW_OPT_IN names it (PW_OPT_IN=live ... --project live), so a plain
  // run never starts one.
  projects: [
    { name: 'chromium', grepInvert: /@shots|@live|@webkit/, use: { ...devices['Desktop Chrome'], viewport: { width: 1440, height: 900 } } },
    { name: 'webkit', grepInvert: /@shots|@live|@chromium/, use: { ...devices['Desktop Safari'], viewport: { width: 1440, height: 900 } } },
    ...['shots', 'live']
      .filter((name) => (process.env.PW_OPT_IN ?? '').split(',').includes(name))
      .map((name) => ({ name, grep: new RegExp(`@${name}`), use: { ...devices['Desktop Chrome'], viewport: { width: 1440, height: 900 } } })),
  ],
});
