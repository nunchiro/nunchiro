# Gate stages run from a Nunchiro session, 2026-12-03 (p26 MD1)

Verdict: 21 of 22 gate stages passed; 1 failed: rust-test (exit 100) (note: `lint: typecheck` passed on rerun with `pnpm -C web typecheck` matching ci.yml `working-directory: web`; initial invocation omitted `-C web`)

Commit `c9e81f46e` (`github/main`, full SHA `c9e81f46ece6b578ed02d5901ef67d2bfb6d8b60`). Machine: `Mac16,10`.
Run inside an isolated temporary Nunchiro session (temporary `NUNCHIRO_HOME` under `/tmp`, never the owner's `~/.nunchiro`).
Process tree verified under `nunchiro hold`: `True` (core binary `nunchiro 0.1.1 (c9e81f46e)`).
Session variables (values not printed): NUNCHIRO_SESSION set, NUNCHIRO_TOKEN set, NUNCHIRO_HOME set, NUNCHIRO_MACHINE unset.
Run window: 19:16  to 19:41  (1-min load 6.17 at start, 3.71 at end). `TMPDIR=/tmp`, `CARGO_TARGET_DIR` outside the checkout, `CARGO_BUILD_JOBS=3`.
Each stage ran sequentially as `sh scripts/test.sh sh -c '<command>'`.

| Stage | Command | Exit | Summary line | Time |
|---|---|---|---|---|
| lint: check-messages | `scripts/check-messages.sh <landing-message>` | 0 | `(no output)` | 1 s |
| lint: personal-data | `sh scripts/check-personal-data.sh --all && sh scripts/check-personal-data.sh --range HEAD^..HEAD` | 0 | `(no output)` | 5 s |
| lint: personal-data unittest | `python3 -B -m unittest tests/scenario/test_check_personal_data.py` | 0 | `OK` | 10 s |
| lint: export links | `python3 -B -m unittest tests/scenario/test_export_links.py` | 0 | `OK` | 1 s |
| lint: ratchets | `python3 -B .github/scripts/ratchets.py HEAD^` | 0 | `ratchets: ok` | 49 s |
| lint: ratchet self-tests | `python3 -B .github/scripts/ratchets.py --self-test && python3 -B scripts/fn-sizes.py --self-test` | 0 | `fn-sizes: self-test ok` | 0 s |
| lint: reuse ledger | `sh scripts/check-reuse-ledger.sh --self-test && sh scripts/check-reuse-ledger.sh` | 0 | `check-reuse-ledger self-test: ok` | 4 s |
| lint: fmt | `cargo fmt --all --check` | 0 | `(no output)` | 4 s |
| lint: sh -n | `for f in scripts/scenario/*.sh; do sh -n "$f"; done && echo ok` | 0 | `ok` | 1 s |
| lint: shellcheck | `shellcheck --shell=sh scripts/build-release.sh scripts/supply-chain.sh && shellcheck --shell=sh scripts/check-personal-data.sh .githooks/pre-push && echo ok` | 0 | `ok` | 1 s |
| lint: gitleaks | `gitleaks git --redact --no-banner --log-opts=HEAD^..HEAD .` | 0 | `7:17PM INF no leaks found` | 0 s |
| lint: typecheck | `pnpm -C web typecheck` (ci.yml `working-directory: web`) | 0 | `tsc --noEmit, no errors` | 2 s |
| lint: page-free web specs | `WEB_CORE_LIST=.github/scripts/page-free.txt .github/scripts/web-core.sh --config ../.github/scripts/page-free.config.ts` | 0 | `22 passed (15.0s)` | 16 s |
| rust-build: setup | `scripts/setup-worktree.sh` | 0 | `dist/assets/polar-C7UOKdEL.js                             4.66 kB │ gzip:   1.12 kB` | 7 s |
| rust-build: clippy | `cargo clippy --workspace --all-targets -- -D warnings` | 0 | `Finished `dev` profile [unoptimized + debuginfo] target(s) in 41.57s` | 42 s |
| rust-build: doctests | `cargo test --workspace --doc` | 0 | `Finished `test` profile [unoptimized + debuginfo] target(s) in 5.11s` | 7 s |
| rust-build: stamped core | `CARGO_TARGET_DIR=<stamped-target> NUNCHIRO_BUILD=2 cargo build --locked -p nunchiro` | 0 | `Finished `dev` profile [unoptimized + debuginfo] target(s) in 52.14s` | 53 s |
| web: core set | `.github/scripts/web-core.sh` | 0 | `272 passed (3.6m)` | 215 s |
| web: cli docs | `NUNCHIRO_BIN=<target>/debug/nunchiro scripts/check-cli-docs.sh` | 0 | `cli docs cover 143 help commands` | 1 s |
| web: scenario | `SCENARIO_JOBS=2 scripts/scenario-tests.sh` | 0 | `scenario: 113 units, 824 tests, 0 failing, skipped=0, 2 at a time, 163s` | 164 s |
| app | `scripts/check-app.sh` | 0 | `Finished `test` profile [unoptimized + debuginfo] target(s) in 57.61s` | 119 s |
| rust-test | `NUNCHIRO_STAMPED_CORE=<stamped-target>/debug/nunchiro cargo nextest run --workspace --config-file scripts/nextest.toml --no-tests fail --test-threads 4` | 100 | `error: test run failed` | 828 s |

Without `scripts/test.sh`, with the session variables still set: not run (by rule, `scripts/test.sh` drops `NUNCHIRO_SESSION`, `NUNCHIRO_TOKEN`, `NUNCHIRO_ARTIFACTS`, and `NUNCHIRO_HOME` and detaches from the holder process tree).
