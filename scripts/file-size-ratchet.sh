#!/bin/sh
# File size ratchet (ticket 1147, scorecard p26 "files over 2,000 lines"): a source file listed in
# scripts/file-sizes.baseline may shrink, never grow, and an unlisted one may not pass 2,000 lines. "Source" and
# "lines" are the scorecard judge's own (scripts/measure/scorecard.py SOURCE/NOT_SOURCE over `git ls-files`, wc -l),
# so moving tests to a sibling tests.rs counts the way the judge counts it. Peer: Orca's max-lines baseline.
# The CI lint job checks the same rule (.github/scripts/ratchets.py): a listed file may also stay at origin/main's own
# count when main is already over its baseline (it got there before the gate; that is main's own fix), so this script
# and the CI gate agree. Without an origin/main the baseline alone judges.
# Pass --enforce-tighten to fail when a listed file shrank below its baseline without lowering the baseline.
# Exit 0 pass, 1 a file grew or is new (or un-tightened with --enforce-tighten), 2 usage.
set -u
enforce_tighten=0
if [ "${1:-}" = "--enforce-tighten" ]; then
  enforce_tighten=1
  shift
fi
[ $# -eq 0 ] || { echo "usage: $0 [--enforce-tighten]" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
base=$root/scripts/file-sizes.baseline
[ -f "$base" ] || { echo "file-size ratchet: $base missing" >&2; exit 2; }
cd "$root" && exec python3 - "$base" "$enforce_tighten" <<'PY'
import subprocess, sys
sys.path.insert(0, "scripts/measure")
from scorecard import SOURCE, NOT_SOURCE

LIMIT = 2000
base = {}
for line in open(sys.argv[1]):
    if line.strip() and not line.startswith("#"):
        n, p = line.split(None, 1)
        base[p.strip()] = int(n)
def main_count(p):  # origin/main's own count of p, 0 when there is no origin/main or no such file there
    r = subprocess.run(["git", "show", "origin/main:" + p], capture_output=True)
    return r.stdout.count(b"\n") if r.returncode == 0 else 0


files = subprocess.run(["git", "ls-files", "-z"], capture_output=True, check=True).stdout.decode().split("\0")
bad, lower = [], []
for p in files:
    if not p or not SOURCE.search(p) or NOT_SOURCE.search(p):
        continue
    try:
        with open(p, "rb") as f:
            n = f.read().count(b"\n")
    except FileNotFoundError:  # deleted in the work tree, not yet in the index
        continue
    if p in base:
        if n > base[p]:
            on_main = main_count(p)
            if n <= on_main:
                print(f"file-size ratchet: {p}: {n} lines, over its baseline {base[p]} as on origin/main ({on_main}): split it")
            else:
                bad.append(f"{p}: grew from {base[p]} to {n} lines" + (f" (origin/main has {on_main})" if on_main > base[p] else ""))
        elif n < base[p]:
            lower.append(f"{p}: {n} (baseline {base[p]})")
    elif n > LIMIT:
        bad.append(f"{p}: {n} lines, over {LIMIT} and not in the baseline")
enforce_tighten = sys.argv[2] == "1"
for l in lower:
    if enforce_tighten:
        bad.append(f"tighten baseline in scripts/file-sizes.baseline: {l}")
    else:
        print(f"file-size ratchet: tighten baseline (lower scripts/file-sizes.baseline): {l}")
if not bad:
    print("file-size ratchet: ok")
    sys.exit(0)
for b in bad:
    print(f"file size: {b}", file=sys.stderr)
print("file-size ratchet failed: split the file or move its tests to a sibling tests.rs (scripts/file-sizes.baseline)", file=sys.stderr)
sys.exit(1)
PY
