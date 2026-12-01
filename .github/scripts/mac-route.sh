#!/bin/sh
# ci.yml job `route`: may the self-hosted MacBook take this merge-queue run's `rust-build` and `web` jobs?
# Writes build=, web= (true or false) and decided_at= (seconds) to $GITHUB_OUTPUT and always exits 0. A job goes to the
# MacBook only when the switch (WANT, the repository variable QUEUE_MAC_JOBS) names it as a whole word and the slot's
# runner is online and idle. Everything else is false, which means macos-latest: no token, an API error, bad JSON.
# Env: GH_TOKEN (may list the repository's runners: administration, read), REPO (owner/name), WANT.
# The token and the API's error text are never printed: gh's stderr is dropped, and its output is only read by jq.
build=false
web=false
want_build=false
want_web=false
set -f # WANT is split into words, never expanded as a file pattern
for word in ${WANT:-}; do
  case $word in rust-build) want_build=true ;; web) want_web=true ;; esac
done
if [ -n "${GH_TOKEN:-}" ] && runners=$(gh api "repos/$REPO/actions/runners?per_page=100" 2>/dev/null); then
  idle() {
    printf '%s' "$runners" | jq -e --arg label "$1" \
      'any(.runners[]; .status == "online" and .busy == false and any(.labels[]; .name == $label))' > /dev/null 2>&1
  }
  if [ "$want_build" = true ] && idle nunchiro-queue-mac-build; then build=true; fi
  if [ "$want_web" = true ] && idle nunchiro-queue-mac-web; then web=true; fi
fi
echo "rust-build on the MacBook: $build; web on the MacBook: $web"
{ echo "build=$build"; echo "web=$web"; echo "decided_at=$(date +%s)"; } >> "$GITHUB_OUTPUT"
exit 0
