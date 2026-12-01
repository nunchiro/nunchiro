#!/bin/sh
# ci.yml job `route`: which jobs of this merge-queue run does the switch offer to the self-hosted MacBook?
# Writes build=, web= (true or false) and decided_at= (seconds) to $GITHUB_OUTPUT and always exits 0. A job is offered
# only when the switch (WANT, the repository variable QUEUE_MAC_JOBS) names it as a whole word: `rust-build`, `web`.
# It asks nobody whether the MacBook is there, and needs no token: the watcher (mac-watch.sh) counts from decided_at and
# sends a job that is not running 180 s later to macos-latest.
build=false
web=false
set -f # WANT is split into words, never expanded as a file pattern
for word in ${WANT:-}; do
  case $word in rust-build) build=true ;; web) web=true ;; esac
done
echo "rust-build offered to the MacBook: $build; web offered to the MacBook: $web"
{ echo "build=$build"; echo "web=$web"; echo "decided_at=$(date +%s)"; } >> "$GITHUB_OUTPUT"
exit 0
