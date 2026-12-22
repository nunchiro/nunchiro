#!/usr/bin/env bash
# Rerun one test binary under CPU load and count failures per test.
# A pull request that repairs a flaky test pastes this script's counts from before and after the fix, with the same
# runs, burners and threads (CONTRIBUTING.md). The fix is the cause, never a longer time limit, a retry or a looser
# threshold. CI does not run this script.
#
#   scripts/load-flake.sh <test-binary> [runs=20] [burners=CPU count] [threads=4] [-- test filters...]
#   <test-binary>: a nunchiro-core test file, <package>:<test file>, or <package>:lib for that package's unit tests.
#   e.g. scripts/load-flake.sh pr_live 20 10 4 -- created_on_an_older_page pr_branch_found_pr
#        scripts/load-flake.sh nunchiro:machine_transport 20 10 4
#        scripts/load-flake.sh nunchiro-core:lib 20 10 4 -- team::tests::turnover
#
# Load is `yes > /dev/null` per burner, stopped by recorded PID on exit (never pkill). burners=0 runs without load.
# The binary runs whole (or with the filters) at `threads` test threads, as the gate does, so the tests compete.
set -u
bin=$1; runs=${2:-20}; burners=${3:-$(sysctl -n hw.ncpu)}; threads=${4:-4}
case $bin in *:*) pkg=${bin%%:*}; name=${bin#*:} ;; *) pkg=nunchiro-core; name=$bin ;; esac
kind=--test; [ "$name" = lib ] && kind=--lib && name=
shift $(( $# < 4 ? $# : 4 )); [ "${1:-}" = -- ] && shift
cd "$(dirname "$0")/.." || exit 1
module=
grep -qsx "mod $name;" "crates/$pkg/tests/joined.rs" && module=$name && name=joined
cargo build -q -p nunchiro || exit 1
# Only test artifacts (`profile.test == true`): package nunchiro also prints its plain `nunchiro` binary.
exe=$(cargo test -q -p "$pkg" "$kind" ${name:+"$name"} --no-run --message-format=json 2>/dev/null |
  python3 -B -c '
import json, sys
exe = ""
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") == "compiler-artifact" and m.get("profile", {}).get("test") is True and m.get("executable"):
        exe = m["executable"]
print(exe)
')
[ -x "$exe" ] || { echo "no test binary for $bin" >&2; exit 1; }
if [ -n "$module" ]; then
  flags=(); want=(); skip=(); exact=0; next=
  for a in "$@"; do
    case $next in skip) skip+=("$a"); next=; continue ;; flag) flags+=("$a"); next=; continue ;; esac
    case $a in
      --exact) exact=1 ;;
      --skip) next=skip ;;
      --skip=*) skip+=("${a#--skip=}") ;;
      --format|--color|--logfile|--shuffle-seed|-Z) flags+=("$a"); next=flag ;;
      -*) flags+=("$a") ;;
      *) want+=("$a") ;;
    esac
  done
  match() { if [ "$exact" = 1 ]; then [ "$1" = "$2" ]; else case $1 in *"$2"*) ;; *) return 1 ;; esac; fi; }
  names=()
  while IFS= read -r t; do
    short=${t#"$module"::}; keep=1
    [ "${#want[@]}" = 0 ] || keep=0
    for f in ${want[@]+"${want[@]}"}; do match "$short" "$f" && keep=1; done
    for f in ${skip[@]+"${skip[@]}"}; do match "$short" "$f" && keep=0; done
    [ "$keep" = 0 ] || names+=("$t")
  done < <("$exe" --list | sed -n "s/^\($module::.*\): test\$/\1/p")
  [ "${#names[@]}" -gt 0 ] || { echo "no test in $bin matches: $*" >&2; exit 1; }
  set -- --exact "${names[@]}" ${flags[@]+"${flags[@]}"}
fi
pids=()
# ${pids[@]+...}: macOS bash 3.2 under `set -u` calls an empty array unbound.
stop() { for p in ${pids[@]+"${pids[@]}"}; do kill "$p" 2>/dev/null; done; }
trap stop EXIT
# An interrupted run must not go on without its load and report clean counts.
trap 'stop; echo "interrupted: burners stopped, no counts" >&2; exit 130' INT TERM
# A counting loop: macOS `seq 1 0` prints "1 0", which started two burners for burners=0.
n=0; while [ "$n" -lt "$burners" ]; do yes > /dev/null & pids+=($!); n=$((n + 1)); done
echo "load: $burners burners (pids ${pids[*]+${pids[*]}}), uptime: $(uptime | sed 's/.*load/load/')"
log=$(mktemp -d)/runs
fails=0
i=0; while [ "$i" -lt "$runs" ]; do i=$((i + 1))
  if "$exe" --test-threads "$threads" "$@" > "$log.$i" 2>&1; then r=ok; else r=FAIL; fails=$((fails + 1)); fi
  echo "run $i: $r $(grep -o '[0-9]* passed; [0-9]* failed' "$log.$i")"
done
echo "== $bin: $fails of $runs runs failed (logs $log.*)"
echo "== failures per test:"
cat "$log".* | sed -n 's/^test \(.*\) \.\.\. FAILED$/\1/p' | sort | uniq -c
