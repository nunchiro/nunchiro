#!/bin/sh
# ci.yml job `watch-idle`: is the MacBook's one Rust runner free for this merge-queue run right now?
# Usage: mac-idle.sh <label of the job that would be offered>. Writes free=true or free=false to $GITHUB_OUTPUT and
# always exits 0. `false` sends the whole Rust slot to macos-latest at once, with no 180 s wait.
# The run's token cannot list the runners (that needs administration rights), so this reads what it can list: the jobs
# of this repository's open merge-queue runs (this run first, at most 10 runs). Not free when
#   - a job with that label is running or still waiting for a runner there. One MacBook Rust job at a time: the queue
#     builds up to 3 entries at once, and the second and third then run on GitHub. A job that has waited for hours also
#     counts: the MacBook is away, and the next runs do not wait for it. It clears them when it is back.
#   - a runner known to carry that label (it took a job with it) is running another MacBook job.
#   - a read fails or cannot be understood.
# A MacBook that is away with no job waiting is not seen here: the first run then waits its 180 s (mac-watch.sh).
# Env: GH_TOKEN (actions: read), REPO, RUN_ID.
label=${1:-}
free=false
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
  if [ -n "$lists" ] && [ -n "$label" ] && counts=$(printf '%s' "$lists" | jq -rs --arg label "$label" '
      [.[] | .jobs[] | select(any(.labels[]?; . == "nunchiro-queue-mac"))] as $mac
      | [$mac[] | select(any(.labels[]?; . == $label))] as $mine
      | ([$mine[] | .runner_name // "" | select(. != "")] | unique) as $runners
      | "\([$mine[] | select(.status != "completed")] | length) \([$mac[] | select(.status == "in_progress"
          and ((.runner_name // "") as $r | $runners | index($r) != null))] | length)"' 2>/dev/null); then
    read -r held busy <<EOF
$counts
EOF
    why="jobs with the label $label running or waiting: $held; MacBook jobs running on a runner with that label: $busy"
    [ "$held$busy" != 00 ] || free=true
  fi
fi
echo "the MacBook's runner for $label is free: $free ($why)"
echo "free=$free" >> "$GITHUB_OUTPUT"
exit 0
