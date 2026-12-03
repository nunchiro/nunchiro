#!/bin/sh
# Proves that a fix PR's tests are red first: they fail on the old code and pass on the branch.
# Usage: scripts/red-first.sh BASE     (BASE: the branch point, e.g. origin/main; needs a clean worktree)
# It puts the BASE copy of every non-test file the branch changed into the worktree, runs only the tests the branch
# added or changed, and needs at least one to fail. Then it restores the branch and needs them to pass. A compile
# error on the old code is "not proven", not red: the old code never ran the test.
# Test files: paths under tests/, tests.rs, *_test.*, *_tests.rs, *.test.*, *.spec.*. A test written inline in a
# changed source file goes back to BASE with that file, so it cannot be proven here; move it into a test file.
# Runners: Rust (cargo test, the changed test functions as filters) and Playwright specs (the whole spec file).
# Local only: it builds and runs tests, which hosted CI already does for the branch.
# Exit 0 proven; 1 not proven; 2 on bad usage or a dirty worktree. The last block is for the PR body.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
[ $# -eq 1 ] || { echo "usage: $0 BASE" >&2; exit 2; }
git rev-parse -q --verify "$1^{commit}" >/dev/null || { echo "red-first: no such commit: $1" >&2; exit 2; }
[ -z "$(git status --porcelain)" ] || { echo "red-first: commit or set aside your changes first" >&2; exit 2; }
cd "$(git rev-parse --show-toplevel)"
base=$(git merge-base "$1" HEAD)
short=$(git rev-parse --short "$base")
log=$(git rev-parse --absolute-git-dir)/red-first.log
: >"$log"
tmp=$(mktemp -d "${TMPDIR:-/tmp}/red-first.XXXXXX")

is_test() { case $1 in tests/*|*/tests/*|*/tests.rs|*_test.*|*_tests.rs|*.test.*|*.spec.*) return 0 ;; esac; return 1; }
git diff --name-only --no-renames "$base" HEAD | while IFS= read -r f; do
  if is_test "$f"; then
    if [ -f "$f" ]; then echo "$f" >>"$tmp/tests"; fi
  else echo "$f" >>"$tmp/src"; fi
done
touch "$tmp/tests" "$tmp/src"

# Put each source file in the state of commit $1: its copy there, or no file when it did not exist there. Through git,
# so the index stays clean, and with emptied folders removed: an empty crates/<name>/ breaks the cargo workspace.
put() {
  while IFS= read -r f; do
    if git cat-file -e "$1:$f" 2>/dev/null; then git checkout -q "$1" -- "$f"
    else git rm -qf --ignore-unmatch -- "$f"; rmdir -p "$(dirname "$f")" 2>/dev/null || true; fi
  done <"$tmp/src"
}
# A path the branch deleted but the worktree still holds is an ignored local copy; restoring the branch would delete it.
while IFS= read -r f; do
  if ! git cat-file -e "HEAD:$f" 2>/dev/null && [ -e "$f" ]; then
    echo "red-first: $f is not in HEAD but is in the worktree; move it away first" >&2; rm -rf "$tmp"; exit 2
  fi
done <"$tmp/src"
# Runs on every exit, so an error or Ctrl-C never leaves the old code in the worktree.
trap 'put HEAD; rm -rf "$tmp"' EXIT
trap 'exit 130' INT TERM

# The names of the tests around the lines the branch changed in test file $1: the nearest test start above each line.
names() {
  git diff -U0 "$base" HEAD -- "$1" | sed -n 's/^@@ -[0-9,]* +\([0-9]*\),\{0,1\}\([0-9]*\) @@.*/\1 \2/p' >"$tmp/hunks"
  awk -v kind="$2" 'NR == FNR { n = ($2 == "" ? 1 : $2); for (i = 0; i < (n ? n : 1); i++) want[$1 + i] = 1; next }
    kind == "rs" && match($0, /fn [A-Za-z0-9_]+/) { name = substr($0, RSTART + 3, RLENGTH - 3) }
    want[FNR] && name != "" && !seen[name]++ { print name }' "$tmp/hunks" "$1"
}

# Runs the changed tests of file $1 and prints one word: red, green, compile (did not build) or none (no test ran).
run() {
  case $1 in
    *.rs)
      d=$(dirname "$1"); while [ ! -f "$d/Cargo.toml" ] && [ "$d" != . ]; do d=$(dirname "$d"); done
      # shellcheck disable=SC2046 # one argument per test name
      set -- "$1" $(names "$1" rs)
      [ $# -gt 1 ] || { echo none; return; }
      f=$1; shift
      sh "$here/test.sh" cargo test --manifest-path "$d/Cargo.toml" -- "$@" >"$tmp/out" 2>&1 && code=0 || code=$? ;;
    *.spec.ts|*.spec.tsx)
      # shortcut: the whole spec file runs, not only the changed tests; pass -g titles when specs grow slow.
      (cd web && sh "$here/test.sh" pnpm exec playwright test "${1#web/}") >"$tmp/out" 2>&1 && code=0 || code=$? ;;
    *) echo none; return ;;
  esac
  cat "$tmp/out" >>"$log"
  # Not "^error:": cargo also ends a run with failed tests that way.
  if grep -qE '^error\[E[0-9]+\]|could not compile|Error: (Cannot find|Transform failed)' "$tmp/out"; then echo compile
  elif [ "$code" -ne 0 ] && grep -qE '\.\.\. FAILED$|^ +[0-9]+ failed' "$tmp/out"; then echo red
  elif [ "$code" -eq 0 ] && grep -qE '\.\.\. ok$|^ +[0-9]+ passed' "$tmp/out"; then echo green
  else echo none; fi
}

put "$base"
while IFS= read -r f; do echo "$f $(run "$f")"; done <"$tmp/tests" >"$tmp/old"
put HEAD
while IFS= read -r f; do echo "$f $(run "$f")"; done <"$tmp/tests" >"$tmp/new"

echo "Red-first check against $short ($(wc -l <"$tmp/src" | tr -d ' ') source files put back):"
paste -d ' ' "$tmp/old" "$tmp/new" | while read -r f o _ n; do echo "  $f: old code $o, branch $n"; done
reds=$(paste -d ' ' "$tmp/old" "$tmp/new" | grep -c ' red [^ ]* green$' || true)
bad=$(paste -d ' ' "$tmp/old" "$tmp/new" | grep -cE ' (red|compile)$| red [^ ]* none$' || true)
proven_list() {
  paste -d ' ' "$tmp/old" "$tmp/new" | while read -r f o _ n; do
    [ "$o" = red ] && [ "$n" = green ] || continue
    case $f in
      *.rs) fn=$(names "$f" rs | sed -n '1p') ;;
      *) fn="" ;;
    esac
    if [ -n "$fn" ]; then printf "%s (\`%s\`), " "$f" "$fn"
    else printf '%s, ' "$f"; fi
  done | sed 's/, $//'
}
proven=$(proven_list)
if [ ! -s "$tmp/tests" ]; then why="the branch adds or changes no test file"
elif [ "$reds" -eq 0 ] && grep -q ' compile$' "$tmp/old"; then why="the old code does not compile the changed tests"
elif [ "$reds" -eq 0 ] && grep -q ' red$' "$tmp/old"; then why="a changed test that was red on the old code does not pass on the branch"
elif [ "$reds" -eq 0 ]; then why="no changed test fails on the old code"
elif [ "$bad" -ne 0 ]; then why="a changed test does not pass on the branch"
else echo "Red first: $proven failed at $short ($reds test file(s) failed on the old code and passed on the branch)"; exit 0; fi
echo "Red first: not proven, $why (test output: $log)"
exit 1
