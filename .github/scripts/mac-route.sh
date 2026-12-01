#!/bin/sh
# ci.yml job `route`: which jobs of this merge-queue run does the switch offer to the self-hosted MacBook?
# Writes build=, web=, test= (true or false) and decided_at= (seconds) to $GITHUB_OUTPUT and always exits 0. A job is
# offered only when the switch (WANT, the repository variable QUEUE_MAC_JOBS) names it as a whole word: `rust-build`,
# `web`, `rust-test`. It asks nobody whether the MacBook is there, and needs no token: for the build and web the watcher
# (mac-watch.sh) counts from decided_at and sends a job that is not running 180 s later to macos-latest. `test` only
# lets the idle check run after the build (mac-idle.sh): that one decides which partitions are offered, and when.
# `rust-build` and `rust-test` count only together: a test binary holds its build machine's paths, so the MacBook's
# archive runs only in test jobs on the MacBook, and those run no other archive. One word without the other offers
# neither (a MacBook build nobody can test, or MacBook tests with nothing to run).
build=false
web=false
test=false
set -f # WANT is split into words, never expanded as a file pattern
for word in ${WANT:-}; do
  case $word in rust-build) build=true ;; web) web=true ;; rust-test) test=true ;; esac
done
if [ "$build$test" != truetrue ]; then
  build=false
  test=false
fi
echo "rust-build offered to the MacBook: $build; web offered to the MacBook: $web; rust-test may be offered: $test"
{ echo "build=$build"; echo "web=$web"; echo "test=$test"; echo "decided_at=$(date +%s)"; } >> "$GITHUB_OUTPUT"
exit 0
