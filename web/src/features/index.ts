// Loads every feature file in this folder: each calls `registerSettingsPage` as it runs (the Vite build picks the files up
// by glob; the node test runner has no import.meta.glob, so it loads none).
const FIXTURE_FLAG: Record<string, string> = {
  'fields-probe.tsx': '__NUNCHIRO_FIELDS_PROBE__',
  'fixture-page.tsx': '__NUNCHIRO_FEATURE_FIXTURE__',
  'section-fixture.tsx': '__NUNCHIRO_SECTION_FIXTURE__',
  'sidepane-t-taken.tsx': '__NUNCHIRO_SIDEPANE_TAKEN__',
  'space-switch-panes.tsx': '__NUNCHIRO_SPACE_FIXTURE__',
};

try {
  import.meta.glob('./*.tsx', { eager: true });
  // The suite's fixture page lives under tests/ and is built in only when the suite asks (playwright.config.ts).
  // Gate flag-guarded fixtures so unused chunks (which depend on the entry bundle) are not preloaded on every page.
  if (import.meta.env.VITE_FEATURE_FIXTURES) {
    const w = window as unknown as Record<string, unknown>;
    for (const [file, load] of Object.entries(import.meta.glob('../../tests/feature-fixtures/*.tsx'))) {
      const flag = FIXTURE_FLAG[file.slice(file.lastIndexOf('/') + 1)];
      if (!flag || w[flag]) void load();
    }
  }
} catch {
  /* no Vite */
}
