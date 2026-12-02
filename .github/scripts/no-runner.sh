#!/bin/sh
# ci.yml jobs `runner-1` and `runner-2`: which macOS jobs of this run got no runner, so that their copy runs once more.
# Usage: no-runner.sh <suffix>: "" judges the first try (rust-build, rust-test (n), app, web), "-2" the second
# (rust-build-2, ...). A job got no runner when it is completed with conclusion `cancelled`, ran no step, and carries
# GitHub's annotation NOT_ACQUIRED below, word for word. A job that ran one step is never one: a real failure stays one.
# Writes build, app, web, test (true|false), parts (the rust-test partitions, a JSON list) and any (true|false) to
# $GITHUB_OUTPUT. Everything false unless every failed or cancelled job of this run attempt got no runner and is a
# macOS job that has a copy: one real failure anywhere and nothing runs again. A failed read retries nothing (`gate`
# then judges the first result, as before). Always exits 0.
# Not judged: the MacBook jobs (continue-on-error), `route` and the watchers (`gate` passes them with any result), and
# these two jobs. Env: GH_TOKEN (actions: read, checks: read), REPO, RUN_ID, ATTEMPT.
# Fails closed on a lagging list: a judged job (lint, changes, rust-build, rust-test (n), app, web, and for "-2" also
# their -2 copies) that the API does not yet list as completed may still fail, so nothing runs again. That matters for
# rust-test: `needs` reads `abandoned` for a matrix whose other partition failed, so gate cannot see that failure.
NOT_ACQUIRED='The job was not acquired by Runner of type hosted even after multiple attempts'
sfx=${1-}
build=false app=false web=false test=false parts='[]'
why="no job got no runner"
ok=true none=""
judged() {
  case $1 in
    lint | changes | rust-build | rust-test | "rust-test ("*")" | app | web) return 0 ;;
    rust-build-2 | rust-test-2 | "rust-test-2 ("*")" | app-2 | web-2) [ "$sfx" = -2 ] ;;
    *) return 1 ;;
  esac
}
passed() { printf '%s' "$jobs" | jq -e --arg n "$1" 'any(.jobs[]; .name == $n and .conclusion == "success")' > /dev/null 2>&1; }
if jobs=$(gh api "repos/$REPO/actions/runs/$RUN_ID/attempts/$ATTEMPT/jobs?per_page=100" 2>/dev/null) && failed=$(printf '%s' "$jobs" | jq -r '.jobs[]
    | select(.status != "completed" or (.conclusion != "success" and .conclusion != "skipped"))
    | select(.name | test("-mac$|^route$|^watch-|^runner-") | not)
    | "\(.id)\t\(.status)\t\(.conclusion)\t\(.steps | length)\t\(.name)"' 2>/dev/null); then
  while IFS='	' read -r id status conclusion steps name; do
    [ -n "$id" ] || continue
    if [ "$status" != completed ]; then
      judged "$name" || continue
      ok=false
      why="$name is $status, not completed: it may still fail"
      continue
    fi
    case $name in
      rust-build | rust-build-2 | app | app-2 | web | web-2 | "rust-test ("[12]")" | "rust-test-2 ("[12]")") copy=true ;;
      *) copy=false ;;
    esac
    case $id in *[!0-9]*) copy=false ;; esac
    if [ "$copy" = true ] && [ "$conclusion" = cancelled ] && [ "$steps" = 0 ] \
      && gh api "repos/$REPO/check-runs/$id/annotations" 2>/dev/null | jq -r '.[].message' 2>/dev/null | grep -qxF "$NOT_ACQUIRED"; then
      none="$none$name
"
    else
      ok=false
      why="$name: $conclusion after $steps steps, not a job that got no runner"
    fi
  done <<EOF
$failed
EOF
else
  ok=false
  why="could not read this run's jobs"
fi
has() { printf '%s' "$none" | grep -qxF "$1"; }
if [ "$ok" = true ] && [ -n "$none" ]; then
  has "rust-build$sfx" && build=true
  has "app$sfx" && app=true
  has "web$sfx" && web=true
  # A build that got no runner left its tests skipped: after its copy, every partition runs that has not passed yet.
  # That is both, but for the Intel build (rust-build-2), which also runs for one test partition after an arm64
  # build that passed: the other partition passed in the first try and is not run again.
  p=""
  for n in 1 2; do
    if [ "$build" = true ]; then passed "rust-test ($n)" || p="${p:+$p, }$n"; else
      has "rust-test$sfx ($n)" && p="${p:+$p, }$n"
    fi
  done
  parts="[$p]"
  [ "$parts" = '[]' ] || test=true
  why="got no runner: $(printf '%s' "$none" | tr '\n' ' ')"
fi
any=false
case "$build$app$web$test" in *true*) any=true ;; esac
echo "build=$build app=$app web=$web test=$test parts=$parts ($why)"
printf 'build=%s\napp=%s\nweb=%s\ntest=%s\nparts=%s\nany=%s\n' "$build" "$app" "$web" "$test" "$parts" "$any" >> "$GITHUB_OUTPUT"
exit 0
