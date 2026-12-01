#!/bin/sh
# ci.yml job `route`: which jobs of this merge-queue run does the switch offer to the self-hosted MacBook?
# Writes rust=, web= (true or false) and decided_at= (seconds) to $GITHUB_OUTPUT and always exits 0. A job is offered
# only when the switch (WANT, the repository variable QUEUE_MAC_JOBS) names it as a whole word: `rust`, `web`.
# `rust` is the whole Rust slot as one job (the build, then both test partitions, in one work folder): a test binary
# holds its build machine's paths, so an archive runs only where it was built. The old words `rust-build` and
# `rust-test` asked for one half on the MacBook and the other on GitHub: either one is an error here, said in the log,
# and nothing of Rust is offered while it stands in the switch.
# It asks nobody whether the MacBook is there, and needs no token: the watcher (mac-watch.sh) counts from decided_at and
# sends a job that is not running 180 s later to macos-latest.
rust=false
web=false
old=
set -f # WANT is split into words, never expanded as a file pattern
for word in ${WANT:-}; do
  case $word in rust) rust=true ;; web) web=true ;; rust-build | rust-test) old=$word ;; esac
done
if [ -n "$old" ]; then
  rust=false
  echo "::error::QUEUE_MAC_JOBS holds the old word $old: the MacBook takes the Rust jobs only as one job, by the word rust. Nothing of Rust is offered."
fi
echo "the Rust slot offered to the MacBook: $rust; web offered to the MacBook: $web"
{ echo "rust=$rust"; echo "web=$web"; echo "decided_at=$(date +%s)"; } >> "$GITHUB_OUTPUT"
exit 0
