# ADR 0005: Test Layout and Build-Free Structural Ratchets

- **Status:** Accepted
- **Date:** 2026-12-11

## Context

Nunchiro's CI lint job runs on Linux without compiling the macOS-only Rust workspace. Ratchets that guard file size, function size, design-token discipline, and architectural boundaries must therefore remain build-free, agree with the protected scorecard counters (`scripts/measure/scorecard.py`), start at today's measured values with zero day-one breakage, and resist silent weakening by the PR under check.

## Decision

1. **Scorecard alignment & file/function size caps:**
   - File-size enforcement keeps the `2,000`-line cap and `scripts/measure/scorecard.py`'s exact `SOURCE`/`NOT_SOURCE` classification and raw newline count.
   - `scripts/fn-sizes.py` keeps the `100` code-line cap (`clippy::too_many_lines` equivalent) and keys methods by `<path>::<Type>::<name>` (free functions by `<path>::<name>`) to eliminate same-file method-name collisions, tracked in `architecture/fn-sizes.baseline` while preserving backward compatibility with `scripts/fn-sizes.baseline`.
   - Tighten-on-shrink is enforced as a gate failure (exit 1): shrinking a touched baselined file (`scripts/file-sizes.baseline`), a touched baselined function (`architecture/fn-sizes.baseline`), or any `architecture/` baseline (`back-edges.baseline`, `inline-tests.baseline`, `path-attr.baseline`, `metrics.baseline`) without lowering or removing the baseline entry in the same PR fails `.github/scripts/ratchets.py` and `scripts/file-size-ratchet.sh`.
2. **Inline test layout (`architecture/inline-tests.baseline`):**
   - Small unit tests (`<= 50` lines) may sit inline beside pure functions.
   - Any newly added inline `#[cfg(test)]` body over `50` lines in an unlisted production `.rs` file fails; existing files over `50` inline test lines are tracked per file in `architecture/inline-tests.baseline` and may only shrink. Move larger suites to sibling `*_tests.rs` or `tests.rs` files.
3. **`#[path]` restriction (`architecture/path-attr.baseline`):**
   - `#[path = "..."]` under `crates/*/src/` and `app/src-tauri/src/` is allowed without listing only on `#[cfg(test)]` items pointing to a sibling `*_tests.rs` or `tests/fixtures/`.
   - Existing production and legacy uses are recorded per entry in `architecture/path-attr.baseline` and may only be removed.
4. **Layer back edges & structural baselines (`architecture/layers.toml`, `architecture/back-edges.baseline`, `architecture/metrics.baseline`):**
   - `scripts/arch-edges.py` checks every production top-level module in `crates/nunchiro-core/src/lib.rs` against `architecture/layers.toml`: no unassigned modules, no new directed back-edge pair, per-pair reference counts only fall, and production `use super::*` only falls.
   - `scripts/arch-ratchet.py` tracks structural debt metrics (`r3_transport_request_refs`, `r4_mutex_sessions_refs`, `r5_web_op_literals`, `r5_tauri_json_op`, `r7_include_str_rs`, `r8_sessions_fields`, `r8_sessions_visible_methods`, `r8_sessions_impl_files`, `r11_sessions_tests_*`) starting at exact measured counts that may only fall, plus report-only registration-tax warnings when a PR introduces a new `Request::` variant named in more than 3 hand-written non-test files.
5. **Self-protection & accept/reject fixtures:**
   - CI executes the base commit's copy of `.github/scripts/ratchets.py` alongside the base commit's counters, layer ranks, and baselines, preventing a PR from loosening its own gate.
   - Every checker (`ratchets.py`, `fn-sizes.py`, `arch-edges.py`, `arch-ratchet.py`) ships a `--self-test` suite proving both valid changes pass and forbidden regressions fail.
6. **Evidence-gated integration test consolidation:**
   - Consolidating integration test binaries under `crates/*/tests/` is gated on measured build/link timings and a pilot harness proving exact test-inventory equality (including `#[ignore]` tests) and at least a 20% test-build speedup.
   - `measure`-gated tests, `live`-gated tests, the `version` target (feature-unification anchor), and suites mutating process env, cwd, or signals always stay separate.
7. **Retirement criteria for legacy text-scan tests:**
   - Legacy permission lists and `http/browser.rs::request_allowed` retire at the exhaustive access-table cutover.
   - Source-text variant counting in `api/schema_tests.rs` retires when per-domain `OPS` tables and fragment freshness checks own completeness.
   - `gate_memory_tests.rs` retires per gate only after its pure `nunchiro-safety` replacement is proved through every ingress; the file is deleted at zero remaining gates.
   - `web/tests/core-reasons.ts` and its legacy ledger retire when regex pattern matching in `errors.tsx` reaches zero.

## Consequences

- Every architectural invariant starts green on `main`, runs in seconds without compiling Rust, and blocks regressions deterministically.
- Debt baselines above zero that remain stagnant are surfaced during periodic maintenance; zero-baseline rules remain permanently active.
