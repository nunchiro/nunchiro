# Gate stages run from a Nunchiro session, 2026-12-02 (p26 MD1)

Verdict: every gate stage passes when run from a session (through scripts/test.sh, which is the documented way).

Commit 1faee9e. This is origin/main 98806b5 plus this change and the commits of the open ratchets pull request (#323),
which is merged in until it lands. Machine: a MacBook Pro (MacBookPro18,1).
Run by a Claude Code agent inside a Nunchiro session. Its process tree runs up to `nunchiro hold`, and the core that
holds it is `nunchiro 0.1.1 (1aa9c3abe)`.
Session variables (values not printed): NUNCHIRO_SESSION set, NUNCHIRO_TOKEN set, NUNCHIRO_HOME set, NUNCHIRO_MACHINE
unset.
The run started at 00:19 AEST and ended at 00:59 AEST. Other seats' builds and a merge-queue runner shared the machine:
the 1-minute load was about 4 at the start and 21 at the end.
CARGO_TARGET_DIR was a folder outside the checkout, and cargo ran with 3 jobs. Each stage ran one after another as
`sh scripts/test.sh sh -c '<command>'`.
The stages are those of .github/workflows/ci.yml, in job order. The Rust test stage is the local form of rust-build's
archive plus both rust-test partitions: one `cargo nextest run` with the same config file.

| Stage | Command | Exit | Summary line | Time |
|---|---|---|---|---|
| lint: ratchets | `python3 -B .github/scripts/ratchets.py origin/main` | 0 | `ratchets: ok` | 53 s |
| lint: ratchet self-tests | `python3 -B .github/scripts/ratchets.py --self-test && python3 -B scripts/fn-sizes.py --self-test` | 0 | `fn-sizes: self-test ok` | 0 s |
| lint: reuse ledger | `sh scripts/check-reuse-ledger.sh --self-test && sh scripts/check-reuse-ledger.sh` | 0 | `check-reuse-ledger self-test: ok` | 5 s |
| lint: export links | `python3 -B -m unittest tests/scenario/test_export_links.py` | 0 | `OK` | 14 s |
| lint: fmt | `cargo fmt --all --check` | 0 | no output (nothing to format) | 3 s |
| lint: sh -n | `sh -n` on each `scripts/scenario/*.sh` | 0 | `ok` | 1 s |
| lint: gitleaks | `gitleaks git --redact --no-banner --log-opts=origin/main..HEAD .` | 0 | `no leaks found` | 0 s |
| rust-build: setup | `scripts/setup-worktree.sh` | 0 | `Already up to date` (packages), web/dist built | 7 s |
| lint: typecheck | `pnpm typecheck` (web) | 0 | `tsc --noEmit`, no errors | 2 s |
| rust-build: clippy | `cargo clippy --workspace --all-targets -- -D warnings` | 0 | `Finished dev profile`, no warnings | 60 s |
| rust-build: doctests | `cargo test --workspace --doc` | 0 | `test result: ok. 0 passed; 0 failed` (the workspace has no doctests) | 40 s |
| rust-build: stamped core | `NUNCHIRO_BUILD=2 cargo build --locked -p nunchiro` | 0 | `Finished dev profile` | 40 s |
| web: core set | `.github/scripts/web-core.sh` | 0 | `268 passed (5.2m)` | 314 s |
| web: cli docs | `NUNCHIRO_BIN=<target>/debug/nunchiro scripts/check-cli-docs.sh` | 0 | `cli docs cover 142 help commands` | 0 s |
| web: scenario | `SCENARIO_JOBS=2 scripts/scenario-tests.sh` | 0 | `84 units, 563 tests, 0 failing, skipped=2` | 168 s |
| app | `scripts/check-app.sh` | 0 | `gen-notices: licenses/ is up to date` | 33 s |
| rust-test | `NUNCHIRO_STAMPED_CORE=<stamped core> cargo nextest run --workspace --config-file scripts/nextest.toml --no-tests fail --test-threads 4` | 0 | `3734 tests run: 3734 passed (1 slow), 0 skipped` | 1649 s |

Without scripts/test.sh, with the four session variables still set: not run, because the test could see the real home.
scripts/test.sh's header says: "Drops NUNCHIRO_SESSION, NUNCHIRO_TOKEN, NUNCHIRO_ARTIFACTS and NUNCHIRO_HOME (in a
session that is the owner's home, so nothing run here reaches ~/.nunchiro)". In a session, NUNCHIRO_HOME is the
owner's real home, so a test run outside the runner could read it or write to it.

Earlier runs of the same day, on commit 1920761 (before the merge of main), at a load of 50 to 80:
- An unfinished nextest run (stopped on request at test 2819 of 3729) failed two tests:
  `server::tests::an_answer_sent_before_the_request_was_read_is_still_the_reply` and
  `account_check_churn closed_windows_check_joiners_are_counted_and_end`. Both passed in the run above.
- The scenario stage failed `test_red_first.py` on its own 300-second limit. It passed in the run above.
- The ratchets stage failed only because origin/main had moved on past the branch's base. Merging main cleared it.

These failures came under a load no gate runner has. None was caused by something scripts/test.sh misses, so the
runner is unchanged.
