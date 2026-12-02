// The page-free specs (.github/scripts/page-free.txt) on a machine with no core: web/playwright.config.ts without its
// global setup (which compiles the core, macOS only) and its web server (the window build a page would load). The
// specs import '@playwright/test' from web/node_modules; this file imports nothing, so it loads from anywhere.
export default {
  testDir: '../../web/tests',
  timeout: 45_000,
  reporter: [['list']],
  outputDir: '../../.scratch/pw-page-free',
  projects: [{ name: 'chromium', grepInvert: /@shots|@live|@webkit/ }],
};
