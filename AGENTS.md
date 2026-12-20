# Agent instructions

Nunchiro is a macOS desktop app for running coding agents in parallel. See `CONTRIBUTING.md` for full PR and CI rules.

- **Layout:** `crates/nunchiro-core` (macOS daemon/core), `crates/nunchiro` (CLI), `app/src-tauri` (Tauri shell), `web/` (React/Vite UI), `plugin/` (agent skills), `scripts/` and `tests/scenario/` (checks and scenario tests).
- **Docs:** `ARCHITECTURE.md` (layer map, invariants, ADRs), `docs/product.md` (direction), `docs/cli.md` (CLI reference), `docs/agents.md` (supported agents), `GLOSSARY.md` (terms).
- **Worktree setup:** run `scripts/setup-worktree.sh` once in a fresh worktree before building or testing.
- **Session isolation:** inside a Nunchiro session, wrap checks with `sh scripts/test.sh <cmd>` so `NUNCHIRO_*` variables are cleared and child processes run outside the session holder.
- **Checks:** `pnpm -C web typecheck`, `sh scripts/test.sh cargo nextest run --workspace`, `sh scripts/changed-tests.sh`, `scripts/check-app.sh` (for `app/`), `scripts/scenario-tests.sh`, `sh scripts/check-guidance.sh`.
- **Public hygiene:** run `sh scripts/check-personal-data.sh --all`, `scripts/check-messages.sh`, and `python3 -B .github/scripts/ratchets.py <base>`. Never commit secrets, personal paths, private handles, or internal tracking IDs.
- **Changelog & ratchets:** add user-visible entries as `changelog.d/<slug>.md` (never edit `CHANGELOG.md`); never raise ratchet baselines under `scripts/` to pass a check.
- **Protected measurement files:** do not modify `scripts/measure/scorecard.py`, `scripts/measure/paint.py`, or `web/measure/paint.spec.ts` (including `stream8` and paint harnesses under `scripts/measure/` and `web/measure/`) unless explicitly tasked with measurement work.
- **Tests:** fix root causes rather than loosening timeouts; use `wait_until` or `wait_for` in `crates/nunchiro-core/tests/fixtures/home.rs` for Rust waits.
- **Layout requirements:** when a UI layout or hierarchy requirement changes, update the reference spec or mockup and add a mechanical layout or Playwright guard in the same change.
- **Visual checks:** verify that the reference mockup matches the current requirements, and measure parent-to-child column alignment on tree and list views.
