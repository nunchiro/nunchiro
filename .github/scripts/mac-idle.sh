#!/bin/sh
# ci.yml job `watch-idle`: is at least one self-hosted macOS Rust runner free for this merge-queue run right now?
# Usage: mac-idle.sh <label of the job that would be offered>. Writes free=true or free=false to $GITHUB_OUTPUT and
# always exits 0. `false` sends the whole Rust slot to macos-latest at once, with no 180 s wait.
# The run's token cannot list the runners (that needs administration rights), so this reads what it can list: the jobs
# of this repository's open merge-queue runs (this run first, at most 10 runs). Free only when fewer than
# QUEUE_MAC_RUST_SLOTS (default 1) jobs are:
#   - running or waiting with that label, or
#   - running on a self-hosted runner known to carry that label.
# A job that has waited for hours also counts, so when all local runners are away the next runs go straight to GitHub.
# A failed or unreadable API read, or a non-positive/non-numeric QUEUE_MAC_RUST_SLOTS, fails closed (`free=false`).
# Env: GH_TOKEN (actions: read), REPO, RUN_ID, QUEUE_MAC_RUST_SLOTS (optional positive int, default 1).
label=${1:-}
slots=${QUEUE_MAC_RUST_SLOTS:-1}
free=false
why="could not read the open merge-queue runs"
case $slots in
  '' | *[!0-9]* | 0)
    why="invalid QUEUE_MAC_RUST_SLOTS: $slots"
    slots=
    ;;
esac
lists=
if [ -n "$slots" ] && open=$(gh api "repos/$REPO/actions/runs?event=merge_group&per_page=30" 2>/dev/null) && ids=$(printf '%s' "$open" \
  | jq -r --arg me "${RUN_ID:-}" '[$me] + [.workflow_runs[] | select(.status != "completed") | .id | tostring | select(. != $me)] | .[:10][]' 2>/dev/null); then
  set -f # an id is a word, never a file pattern
  for id in $ids; do
    case $id in '' | *[!0-9]*) lists= && break ;; esac
    jobs=$(gh api "repos/$REPO/actions/runs/$id/jobs?per_page=100" 2>/dev/null) || { lists= && break; }
    lists="$lists$jobs
"
  done
  why="could not read a run's jobs"
  if [ -n "$lists" ] && [ -n "$label" ] && active=$(printf '%s' "$lists" | jq -rs --arg label "$label" '
      [.[] | .jobs[] | select(any(.labels[]?; . == "nunchiro-queue-mac"))] as $mac
      | [$mac[] | select(any(.labels[]?; . == $label))] as $mine
      | ([$mine[] | .runner_name // "" | select(. != "")] | unique) as $runners
      | [$mac[] | select(.status != "completed" and (any(.labels[]?; . == $label)
          or (.status == "in_progress" and ((.runner_name // "") as $r | $runners | index($r) != null))))]
      | length' 2>/dev/null); then
    case $active in
      '' | *[!0-9]*) ;;
      *)
        why="active jobs holding $label runners: $active / slots: $slots"
        if [ "$active" -lt "$slots" ]; then free=true; fi
        ;;
    esac
  fi
fi
echo "a self-hosted runner for $label is free: $free ($why)"
echo "free=$free" >> "$GITHUB_OUTPUT"
exit 0
