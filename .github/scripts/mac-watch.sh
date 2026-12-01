#!/bin/sh
# ci.yml jobs `watch-build`, `watch-web` and `watch-test`: did the MacBook's job of this run finish green?
# Usage: mac-watch.sh <job name> <pick-up seconds> <cap seconds> [output name]. Writes one line to $GITHUB_OUTPUT,
# result=ok or result=fallback (under <output name> when given: a matrix leg writes its own, p1 or p2), and always
# exits 0. `ok` only when the job is completed with conclusion success and its step named
# `mac-done` passed. `fallback` (the GitHub-hosted job runs) when the job ended any other way, when it is still waiting
# for a runner more than <pick-up> seconds after the routing decision, when more than <cap> seconds have passed since
# the decision, or when 5 reads in a row failed or did not list the job. A watcher that is stopped writes nothing,
# which the hosted job also reads as "not ok".
# RIVAL (optional, `watch-build` sets rust-build): the hosted job that runs beside this one. Once it is completed while
# the MacBook's job is not, the result is `fallback` at once, so the hosted tests never wait for a slower MacBook.
# Env: GH_TOKEN (actions: read), REPO, RUN_ID, ATTEMPT, DECIDED_AT (seconds, from `route`), MAC_WATCH_INTERVAL
# (seconds between reads, default 60; the tests set 0). 60, not less: the 1,000 requests an hour of the run's token are
# shared by every run of the repository. A waiting job past its 180 s is so seen at the next read, at most 60 s later.
job=${1:-}
pickup=${2:-}
cap=${3:-}
result=fallback
why="no routing decision time"
misses=0
case ${DECIDED_AT:-} in '' | *[!0-9]*) ;; *)
  while :; do
    state=
    if jobs=$(gh api "repos/$REPO/actions/runs/$RUN_ID/attempts/$ATTEMPT/jobs?per_page=100" 2>/dev/null); then
      state=$(printf '%s' "$jobs" | jq -r --arg name "$job" --arg rival "${RIVAL:-}" '
        any(.jobs[]; .name == $rival and .status == "completed") as $beaten | first(.jobs[] | select(.name == $name))
        | if .status != "completed" then (if $beaten then "beaten" elif .status == "in_progress" then "running" else "waiting" end)
          elif .conclusion == "success" and any(.steps[]?; .name == "mac-done" and .conclusion == "success") then "ok"
          else "ended" end' 2>/dev/null)
    fi
    age=$(($(date +%s) - DECIDED_AT))
    case $state in
      ok)
        result=ok
        why="$job finished green"
        break
        ;;
      ended)
        why="$job ended without a green mac-done step"
        break
        ;;
      beaten)
        why="$RIVAL ended first: nothing waits for $job any longer"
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
case ${4:-} in p[12]) out=$4 ;; *) out=result ;; esac
echo "$out=$result" >> "$GITHUB_OUTPUT"
exit 0
