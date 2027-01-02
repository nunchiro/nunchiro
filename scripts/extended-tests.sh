#!/bin/sh
# Weekly extended Rust run (ticket 1130 A2, TR1): the tests that leave the default suite through a Cargo feature instead
# of #[ignore]. Runs outside the merge gate, on a quiet host, beside scripts/supply-chain.sh. Each group runs with its
# own budget (the tests assert their own bounds) and the run appends one dated line to
# .scratch/extended-tests/log.txt: date, commit, 1-minute load, then pass, FAIL or skipped per group.
#   measure  6 measurements (idle_cpu x3, chat_performance, search_sessions_perf_500mb, observe_lock measure_), release
#   slowest  20 tests that were the slowest of the merge queue, each in its own process. Most of them protect the mode of a
#            resumed session and the words of a stopped Enter: a change there runs them by name with --features measure.
#            A test goes back to the default suite when it is fast.
#            One more waits in real time for a redraw: claude_2_1_337_own_add_dir_auto_accepts_down_then_enter goes back
#            when it has its own clock (TEST-REDRAW-3S-01).
#            Three of worktree_ahead need git to answer within the core's 3 seconds (TESTS-CLOCK-OUT-01).
#   floods   2 socket floods (owner_hardening refill); skipped when the 1-minute load is 15 or more (V1A-17 host rule)
#   live     3 real-agent and real-gh tests (agent_canary real_fresh_start, pr real_gh, artifact_skill deny rules):
#            need a signed-in claude, codex and gh and the network; one cheap Haiku call. Skipped when one is missing.
#            idle_cpu and search_sessions_perf_500mb serve an optimised nunchiro with debug assertions on (see `hook`
#            below), so their figures are close to, not exactly, the shipped build's.
# Exit 1 when a group failed, else 0. EXTENDED_DRY=1 prints the commands and runs nothing (the scenario test reads it).
# Schedule (the lead installs it; this script installs nothing): a LaunchAgent made like the supply-chain one,
#   Label com.me.nunchiro-extended-tests, ProgramArguments /bin/sh __REPO__/scripts/extended-tests.sh,
#   StartCalendarInterval Weekday 1, Hour 5, Minute 30 (after the 04:30 supply-chain run).
set -u
cd "$(dirname "$0")/.."
# The tests start their own cores on their own homes; no session or owner home may leak into them.
unset NUNCHIRO_SESSION NUNCHIRO_TOKEN NUNCHIRO_ARTIFACTS NUNCHIRO_HOME
out=.scratch/extended-tests
line="$(date '+%Y-%m-%d %H:%M') $(git rev-parse --short HEAD 2>/dev/null || echo unknown)"
load=$(sysctl -n vm.loadavg 2>/dev/null | awk '{print $2}')
line="$line load=${load:-unknown}"
failed=0

group() { # name, then one command per argument (each a whole shell command)
  name=$1; shift
  result=pass
  for cmd in "$@"; do
    if [ -n "${EXTENDED_DRY:-}" ]; then echo "$name: $cmd"; continue; fi
    echo "== $name: $cmd"
    sh -c "$cmd" || result=FAIL
  done
  [ "$result" = FAIL ] && failed=1
  line="$line $name=$result"
}

core='cargo test --release -p nunchiro-core --features measure'
# idle_cpu, search_sessions_perf_500mb and the floods open a window connection, which a release core grants only to the app's own
# binary (peer.rs is_app); a core built with debug assertions grants it to any owner peer on a test home. So those two
# serve an optimised core with debug assertions on, built in its own target folder so the release build stays as it is.
window=target/window-test-hook
hook="CARGO_TARGET_DIR=$window CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true"
# search_sessions_perf_500mb starts the nunchiro CLI (tests/fixtures/cli.rs: next to the test binary, so the release
# one); `cargo test -p nunchiro-core` never builds another package's binary, so a fresh checkout needs it built first.
group measure \
  'cargo build --release --locked -p nunchiro' \
  "$hook cargo test --release -p nunchiro --features measure --test idle_cpu -- --nocapture --test-threads=1" \
  "$core --test chat_performance -- --nocapture" \
  "$hook cargo build --release --locked -p nunchiro && NUNCHIRO_BIN=\"\$PWD/$window/release/nunchiro\" $core --test search_sessions search_sessions_perf_500mb -- --nocapture" \
  "$core --test observe_lock measure_snapshot_latency_during_a_bounded_firehose -- --nocapture"

slow='cargo test -p nunchiro-core --features measure'
lib=
for t in \
  sessions::tests::drop_closed_bounds_token_rows_and_keeps_their_origins \
  sessions::tests::limit_breaker_tests::typed_text_tests::the_table_of_typed_texts \
  sessions::tests::closed_rows_stay_bounded_after_200_closes \
  sessions::tests::claude_2_1_337_own_add_dir_auto_accepts_down_then_enter \
  sessions::tests::lead_switch_tests::start_again_tests::ended_bot_tests::a_worker_leaves_the_conversation_of_the_bot_as_it_is \
  sessions::tests::lead_switch_tests::start_again_tests::ended_bot_tests::a_worker_gets_no_lead_seat_with_the_conversation_of_the_bot \
  sessions::tests::lead_switch_tests::start_again_tests::ended_bot_tests::a_worker_resumes_no_conversation_of_a_bot \
  sessions::tests::hand_enter_tests::drop_wake_line_kept \
  sessions::tests::hand_enter_tests::drop_controls \
  sessions::tests::limit_breaker_tests::start_mode_tests::the_rule_only_lowers \
  sessions::tests::lead_switch_tests::start_again_tests::a_terminal_gives_the_next_session_of_a_lead_no_higher_mode \
  sessions::tests::lead_switch_tests::start_again_tests::running_tests::a_lead_that_the_user_restarts_while_it_runs_stays_the_lead \
  sessions::tests::lead_switch_tests::start_again_tests::the_next_session_of_a_lead_has_no_higher_mode \
  sessions::tests::hand_enter_tests::drop_left_enter_once \
  sessions::tests::hand_enter_tests::drop_orders \
  sessions::tests::limit_breaker_tests::window_click_tests::the_table_of_the_other_window_clicks_for_acp \
  sessions::tests::lead_switch_tests::start_again_tests::running_tests::a_restart_that_is_refused_stops_nothing \
  sessions::tests::lead_switch_tests::start_again_tests::the_next_session_of_a_lead_bot_has_no_higher_mode; do
  lib="$lib $t"
done
joined='pr_live::pr_link_from_terminal_output_needs_the_branch_check board_sources::board_sources_interval_runs_without_board_polling chat_store::chat_refresh_survives_transcript_rotation_mid_index worktree_ahead::ahead_takes_the_projects_checkout_too worktree_ahead::many_slow_projects_share_one_limit worktree_ahead::overlapping_lists_share_one_count'
# One process for each test, as in the default suite.
each() { echo "r=0; for t in $2; do $slow $1 -- --exact \$t || r=1; done; exit \$r"; }
group slowest 'cargo build --locked -p nunchiro' "$(each --lib "$lib")" "$(each '--test joined' "$joined")"

# The floods ask for window_auth from the test process too, so they take the same hook (and its CLI build).
flood="$hook cargo build --release --locked -p nunchiro && $hook $core --test owner_hardening -- --exact owner_hardening_handshake_refill_16 owner_hardening_handshake_refill_40 --test-threads=1"
if [ -z "${EXTENDED_DRY:-}" ] && ! awk -v l="${load:-99}" 'BEGIN { exit !(l < 15) }'; then
  line="$line floods=skipped"
else
  group floods "$flood"
fi

missing=
for tool in claude codex gh; do command -v "$tool" >/dev/null 2>&1 || missing="$missing $tool"; done
live='cargo test -p nunchiro-core --features live'
if [ -z "${EXTENDED_DRY:-}" ] && [ -n "$missing" ]; then
  line="$line live=skipped(no$missing)"
else
  group live "$live --lib -- --exact agent_canary::tests::real_fresh_start pr::tests::real_gh_output_parses" \
    "$live --test artifact_skill deny_rules_enforced_by_current_claude -- --nocapture"
fi

if [ -n "${EXTENDED_DRY:-}" ]; then exit 0; fi
mkdir -p "$out"
echo "$line" >> "$out/log.txt"
echo "$line"
exit $failed
