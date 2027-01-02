#!/bin/sh
# ci.yml jobs `watch-rust` and `watch-web`: did the MacBook's job of this run finish green?
# Usage: mac-watch.sh <job name> <pick-up seconds> <cap seconds>. Writes one line to $GITHUB_OUTPUT, result=ok, red or
# fallback, and always exits 0. `ok` only when the job is completed with conclusion success and its step named
# `mac-done` passed. `red` (no hosted job runs and `gate` fails) when one of the two MacBook jobs, this one or the other,
# failed in its test steps (`tests` below) and nowhere else, and came to its own end. Of 26 such queue runs 13 were
# cancelled; of the other 13 the hosted repeat made 2 green. A web step that could not build the core counts too.
# `fallback` (the GitHub-hosted job runs) when the job ended any other way, when it is still waiting
# for a runner more than <pick-up> seconds after the routing decision, when more than <cap> seconds have passed since
# the decision, or when 5 reads in a row failed or did not list the job. A watcher that is stopped writes nothing,
# which the hosted job also reads as "not ok".
# Env: GH_TOKEN (actions: read), REPO, RUN_ID, ATTEMPT, DECIDED_AT (seconds, from `route`), MAC_WATCH_INTERVAL
# (seconds between reads, default 60; the tests set 0). 60, not less: the 1,000 requests an hour of the run's token are
# shared by every run of the repository. A waiting job past its 180 s is so seen at the next read, at most 60 s later.
job=${1:-}
pickup=${2:-}
cap=${3:-}
result=fallback
# The names the jobs API gives the test steps of ci.yml (test_ci_ratchets.py holds them together).
tests='["cargo nextest run (both partitions, on the MacBook)", "Run .github/scripts/web-core.sh",
  "Run scripts/check-cli-docs.sh", "Run scripts/scenario-tests.sh"]'
why="no routing decision time"
misses=0
case ${DECIDED_AT:-} in '' | *[!0-9]*) ;; *)
  while :; do
    state=
    if jobs=$(gh api "repos/$REPO/actions/runs/$RUN_ID/attempts/$ATTEMPT/jobs?per_page=100" 2>/dev/null); then
      state=$(printf '%s' "$jobs" | jq -r --arg name "$job" --argjson tests "$tests" '
        def failed: [.steps[]? | select(.conclusion == "failure").name];
        first(.jobs[] | select((.name == "rust-mac" or .name == "web-mac") and .status == "completed" and .conclusion == "failure"
            and (failed | length > 0 and all(IN($tests[]))) and any(.steps[]; .name == "Complete job" and .conclusion == "success"))
          | "red \(.name) failed in: \(failed | join(", "))"),
        first(.jobs[] | select(.name == $name)
        | if .status != "completed" then (if .status == "in_progress" then "running" else "waiting" end)
          elif .conclusion == "success" and any(.steps[]?; .name == "mac-done" and .conclusion == "success") then "ok"
          else "ended" end)' 2>/dev/null | head -n 1)
    fi
    age=$(($(date +%s) - DECIDED_AT))
    case $state in
      ok)
        result=ok
        why="$job finished green"
        break
        ;;
      red\ *)
        result=red
        why=${state#red }
        echo "::error::$why"
        break
        ;;
      ended)
        why="$job ended without a green mac-done step"
        break
        ;;
      running | waiting) misses=0 ;;
      *)
        misses=$((misses + 1))
        why="5 reads in a row failed or did not list $job"
        [ "$misses" -lt 5 ] || break
        ;;
    esac
    # `! -le`, not `-gt`: a limit that is not a number also ends the wait
    why="$job not finished $age s after the decision (cap $cap)"
    if ! [ "$age" -le "$cap" ] 2>/dev/null; then break; fi
    why="$job not picked up $age s after the decision"
    if [ "$state" = waiting ] && ! [ "$age" -le "$pickup" ] 2>/dev/null; then break; fi
    sleep "${MAC_WATCH_INTERVAL:-60}"
  done
  ;;
esac
echo "$result: $why"
echo "result=$result" >> "$GITHUB_OUTPUT"
exit 0
