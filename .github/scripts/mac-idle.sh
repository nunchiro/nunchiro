#!/bin/sh
# ci.yml job `watch-idle`: which rust-test partitions of this merge-queue run go to the self-hosted MacBook right now?
# Writes mac= and hosted= (JSON lists that together hold partitions 1 and 2), any= (true when mac is not empty) and
# decided_at= (seconds: the clock of the 180 s rule) to $GITHUB_OUTPUT, and always exits 0.
# The rule: as many partitions as MacBook runners are idle at this moment, the rest start on macos-latest at once. The
# run's token cannot list the runners (that needs administration rights), so "idle" is read from what it can list, the
# jobs of this repository's open merge-queue runs (this run first, at most 10 runs):
#   seen    = runners that took a MacBook job (label nunchiro-queue-mac) in the last 30 minutes, or are running one
#   busy    = runners running a MacBook job now
#   waiting = MacBook jobs offered in the last 180 s that no runner has taken (one will, before a job offered now);
#             an older one was given up by its watcher and stops at its second step
#   idle    = seen that are not busy, less waiting
# So a MacBook that has shown itself in no open run (away, or no job of the switch has reached it) is offered nothing,
# and nothing waits for it. It counts runner processes, not labels: a process seen on a build is taken to carry the
# test label too. A failed or unreadable read offers nothing.
# Env: GH_TOKEN (actions: read), REPO, RUN_ID.
now=$(date +%s)
idle=0
why="could not read the open merge-queue runs"
lists=
if open=$(gh api "repos/$REPO/actions/runs?event=merge_group&per_page=30" 2>/dev/null) && ids=$(printf '%s' "$open" \
  | jq -r --arg me "${RUN_ID:-}" '[$me] + [.workflow_runs[] | select(.status != "completed") | .id | tostring | select(. != $me)] | .[:10][]' 2>/dev/null); then
  set -f # an id is a word, never a file pattern
  for id in $ids; do
    case $id in '' | *[!0-9]*) lists= && break ;; esac
    jobs=$(gh api "repos/$REPO/actions/runs/$id/jobs?per_page=100" 2>/dev/null) || { lists= && break; }
    lists="$lists$jobs
"
  done
  why="could not read a run's jobs"
  if [ -n "$lists" ] && counts=$(printf '%s' "$lists" | jq -rs --argjson now "$now" '
      [.[] | .jobs[] | select(any(.labels[]?; . == "nunchiro-queue-mac"))] as $mac
      | ([$mac[] | select(.status == "in_progress") | .runner_name // "" | select(. != "")] | unique) as $busy
      | ([$mac[] | select(((.started_at // "") | try fromdateiso8601 catch 0) > $now - 1800) | .runner_name // "" | select(. != "")]
          + $busy | unique) as $seen
      | ([$mac[] | select(.status != "completed" and .status != "in_progress"
          and ((.created_at // "") | try fromdateiso8601 catch $now) > $now - 180)] | length) as $waiting
      | "\(($seen - $busy | length) - $waiting) \($seen | length) \($busy | length) \($waiting)"' 2>/dev/null); then
    read -r idle seen busy waiting <<EOF
$counts
EOF
    why="MacBook runners seen in the last 30 minutes: $seen, busy: $busy; MacBook jobs just offered and waiting: $waiting"
  fi
fi
case $idle in
  1) mac='[1]' hosted='[2]' ;;
  [2-9] | [1-9][0-9]*) mac='[1,2]' hosted='[]' ;;
  *) mac='[]' hosted='[1,2]' ;;
esac
any=true
[ "$mac" != '[]' ] || any=false
echo "rust-test partitions offered to the MacBook: $mac, on macos-latest at once: $hosted ($why)"
printf 'mac=%s\nhosted=%s\nany=%s\ndecided_at=%s\n' "$mac" "$hosted" "$any" "$(date +%s)" >> "$GITHUB_OUTPUT"
exit 0
