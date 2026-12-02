#!/bin/sh
# Stops what the test homes of one web test run still run, through each home alone and never by a process name
# (web/tests/global-setup.ts calls it; tests/scenario/test_web_test_homes.py).
#   sh scripts/web-test-homes.sh sweep LIST BIN        now; prints one line per home it had to clean
#   sh scripts/web-test-homes.sh watch LIST BIN PID    the same once process PID is gone, then removes LIST
# LIST holds one test home a line (fixtures.ts `Core` adds its own). A line that does not name a folder under this
# checkout's .scratch/ is skipped, and so is one that leads out of it through a link: BIN, the nunchiro binary, is run
# on a test home only.
# - A core that still answers is asked to stop (`serve stop` ends its sessions and status commands, and never starts
#   a core).
# - Where no core answers, the session holders' sockets go, and each holder then ends on its own (socket gone for
#   30 s): <home>/holders/*.sock and, for a home whose path is too long for a socket there, the holders' other place,
#   /tmp/nunchiro-<uid>/<first 12 hex of the sha256 of the home>-*.sock (holder/mod.rs `socket_path`).
set -u
[ $# -ge 3 ] || { echo "usage: sh scripts/web-test-homes.sh sweep|watch LIST BIN [PID]" >&2; exit 2; }
mode=$1 list=$2 bin=$3
here=$(cd "$(dirname "$0")/.." && pwd) || exit 2
real=$(cd "$here" && pwd -P) || exit 2
tmp=/tmp/nunchiro-$(id -u)

# By its text: under this checkout's .scratch/, with no `..` step.
named() {
  case $1 in
    */../* | */..) return 1 ;;
    "$here"/.scratch/?* | "$real"/.scratch/?*) return 0 ;;
  esac
  return 1
}
sha12() { if command -v shasum >/dev/null 2>&1; then shasum -a 256; else sha256sum; fi | cut -c1-12; }

sweep() {
  while IFS= read -r h; do
    named "$h" || continue
    at=$h
    if [ -d "$h" ]; then
      [ ! -L "$h" ] || continue
      at=$(cd "$h" 2>/dev/null && pwd -P) || continue
      case $at in "$real"/.scratch/?*) ;; *) continue ;; esac
      if [ -S "$h/core.sock" ] && env -u NUNCHIRO_TOKEN -u NUNCHIRO_SESSION -u NUNCHIRO_MACHINE \
        NUNCHIRO_HOME="$h" HOME="$h/sentinel-home" "$bin" serve stop >/dev/null 2>&1; then
        echo "a core on $h"
        continue
      fi
    fi
    gone=
    if [ -d "$h/holders" ] && [ ! -L "$h/holders" ]; then
      for s in "$h"/holders/*.sock; do [ -S "$s" ] && rm -f "$s" && gone=1; done
    fi
    # /tmp is shared: only a real folder of this user's is read. The home as listed and as it really lies: the holder
    # hashed the one its core was given.
    if [ -d "$tmp" ] && [ ! -L "$tmp" ] && [ -O "$tmp" ]; then
      for k in "$h" "$at"; do
        for s in "$tmp/$(printf %s "$k" | sha12)"-*.sock; do [ -S "$s" ] && rm -f "$s" && gone=1; done
      done
    fi
    [ -z "$gone" ] || echo "session holders of $h"
  done <"$list"
}

named "$list" || { echo "web-test-homes: $list is not under this checkout's .scratch/" >&2; exit 2; }
case $mode in
  sweep)
    [ -f "$list" ] && [ ! -L "$list" ] || exit 0
    sweep
    ;;
  watch)
    pid=${4:?web-test-homes: watch needs a PID}
    while kill -0 "$pid" 2>/dev/null; do sleep 1; done
    # The run's own end removes the list: nothing is left to do then.
    [ -f "$list" ] && [ ! -L "$list" ] || exit 0
    sweep >/dev/null
    rm -f "$list"
    ;;
  *)
    echo "web-test-homes: unknown mode $mode" >&2
    exit 2
    ;;
esac
