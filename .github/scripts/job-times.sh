#!/bin/sh
# ci.yml job `where`: a table of this run's Rust, web and app jobs for the run summary: where each ran (the MacBook,
# or the hosted runner's label), how long it waited for a runner (queued s: created to started) and how long it ran
# (run s: started to completed), as the jobs API reports them. The measure of the QUEUE_MAC_JOBS trial.
# A skipped job is left out; a job no runner took has no times. A failed read prints nothing. Always exits 0.
# Env: GH_TOKEN (actions: read), REPO, RUN_ID, ATTEMPT.
gh api "repos/$REPO/actions/runs/$RUN_ID/attempts/$ATTEMPT/jobs?per_page=100" 2>/dev/null | jq -r '
  def t: try fromdateiso8601 catch null;
  [.jobs[] | select(.conclusion != "skipped" and (.name | test("^(rust-build|rust-test|web|app)")))
    | (if any(.labels[]?; . == "nunchiro-queue-mac") then "MacBook" else (.labels // [] | join(" ")) end) as $where
    | (.created_at | t) as $c | (.started_at | t) as $s | (.completed_at | t) as $e
    | if (.runner_name // "") == "" or $s == null then "| \(.name) | \($where) | - | - | \(.conclusion // .status): no runner took it |"
      else "| \(.name) | \($where) | \($s - ($c // $s)) | \(if $e then $e - $s else "-" end) | \(.conclusion // .status) |" end]
  | if length == 0 then empty else "| job | where | queued s | run s | result |", "|---|---|---|---|---|", .[] end' 2>/dev/null
exit 0
