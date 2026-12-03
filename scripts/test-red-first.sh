#!/bin/sh
# Tests for scripts/red-first.sh on a throwaway Cargo repository under .scratch/: a real red-first fix is accepted; a
# test that stays green on the old code, a test the old code cannot compile and a dirty worktree are refused; the
# worktree is the branch again after every run. Local only, like red-first.sh. Builds go to $CARGO_TARGET_DIR if set.
# Usage: scripts/test-red-first.sh. Prints `ok <case>` / `FAIL <case>: why`; exit 1 on a FAIL.
set -u
root=$(cd "$(dirname "$0")/.." && pwd)
script=$root/scripts/red-first.sh
mkdir -p "$root/.scratch"
t=$(mktemp -d "$root/.scratch/red-first-XXXXXX")
trap 'rm -rf "$t"' EXIT
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$t/target}"
fails=0
fail() { echo "FAIL $case: $*"; fails=$((fails + 1)); }
g() { git -C "$t/r" -c user.name=t -c user.email=t@example.invalid -c commit.gpgsign=false -c core.hooksPath=/dev/null "$@"; }

# main: add() is off by one. Each case is a branch from main.
git init -q -b main "$t/r" || exit 1
printf '[package]\nname = "fx"\nversion = "0.1.0"\nedition = "2021"\n\n[workspace]\n' >"$t/r/Cargo.toml"
printf 'target/\nCargo.lock\n' >"$t/r/.gitignore"
mkdir -p "$t/r/src" "$t/r/tests"
printf 'pub fn add(a: i32, b: i32) -> i32 {\n    a + b + 1\n}\n' >"$t/r/src/lib.rs"
mkdir -p "$t/r/src/extra"; echo "// not built" >"$t/r/src/extra/unused.rs"; echo "// gone" >"$t/r/tests/zz.rs"
echo "kept" >"$t/r/src/local.txt"
g add -A; g commit -qm main
# A case that failed may leave the fixture dirty; start each case clean so it cannot hide the next one.
fresh() { g reset -q --hard; g clean -fdq; }
branch() {
  fresh
  g checkout -q -b "$1" main
  mkdir -p "$t/r/tests"
  printf '%s\n' "$2" >"$t/r/src/lib.rs"
  printf '%s\n' "$3" >"$t/r/tests/add.rs"
  g add -A; g commit -qm "$1"
}
check() {
  f0=$fails
  out=$(cd "$t/r" && sh "$script" main 2>&1); code=$?
  [ $code = "$1" ] || fail "exit $code, not $1: $out"
  case $out in *"$2"*) ;; *) fail "no '$2' in: $out" ;; esac
  [ -z "$(g status --porcelain)" ] || fail "the worktree is not clean after the run: $(g status --porcelain)"
  [ "$(g show HEAD:src/lib.rs)" = "$(cat "$t/r/src/lib.rs")" ] || fail "src/lib.rs is not the branch copy after the run"
  if ! g cat-file -e HEAD:src/extra/unused.rs 2>/dev/null && [ -e "$t/r/src/extra" ]; then fail "src/extra is left behind"; fi
  [ $fails = "$f0" ] && echo "ok $case"
  [ -n "${VERBOSE:-}" ] && printf '%s\n' "$out"
}

case=real-fix-is-proven
branch fix 'pub fn add(a: i32, b: i32) -> i32 {
    a + b
}' '#[test]
fn two_and_two_make_four() {
    assert_eq!(fx::add(2, 2), 4);
}'
check 0 "Red first: tests/add.rs"

case=green-on-old-code-is-refused
branch green 'pub fn add(a: i32, b: i32) -> i32 {
    a + b
}' '#[test]
fn add_is_positive() {
    assert!(fx::add(1, 1) > 0);
}'
check 1 "no changed test fails on the old code"

case=compile-error-on-old-code-is-refused
branch compile 'pub fn add(a: i32, b: i32) -> i32 {
    a + b + 1
}
pub fn sub(a: i32, b: i32) -> i32 {
    a - b
}' '#[test]
fn sub_works() {
    assert_eq!(fx::sub(3, 1), 2);
}'
check 1 "the old code does not compile the changed tests"

case=branch-that-aborts-is-not-proven
# Fails its assert on the old code; on the branch it passes the assert and then aborts: no FAILED line, no pass.
branch abort 'pub fn add(a: i32, b: i32) -> i32 {
    a + b
}' '#[test]
fn two_and_two_then_abort() {
    assert_eq!(fx::add(2, 2), 4);
    std::process::abort();
}'
check 1 "does not pass on the branch"

case=deleted-source-file-is-put-back-and-removed-again
branch delsrc 'pub fn add(a: i32, b: i32) -> i32 {
    a + b
}' '#[test]
fn two_and_two_make_four() {
    assert_eq!(fx::add(2, 2), 4);
}'
g rm -q src/extra/unused.rs; g commit -qm "delete a source file"
check 0 "Red first: tests/add.rs"

case=deleted-test-file-last-in-the-diff
fresh; g checkout -q -b deltest fix
g rm -q tests/zz.rs; g commit -qm "delete a test file"
check 0 "Red first: tests/add.rs"

case=one-red-file-that-never-passes-is-not-proven
# tests/add.rs is red then green; tests/b.rs is red on the old code and aborts on the branch.
branch onenone 'pub fn add(a: i32, b: i32) -> i32 {
    a + b
}' '#[test]
fn two_and_two_make_four() {
    assert_eq!(fx::add(2, 2), 4);
}'
printf '#[test]\nfn one_and_one_then_abort() {\n    assert_eq!(fx::add(1, 1), 2);\n    std::process::abort();\n}\n' >"$t/r/tests/b.rs"
g add -A; g commit -qm "a second test file"
check 1 "does not pass on the branch"

case=ignored-local-copy-of-a-deleted-path-is-refused; f0=$fails
fresh; g checkout -q -b untrack main
g rm -q --cached src/local.txt; echo "src/local.txt" >>"$t/r/.gitignore"; g add .gitignore; g commit -qm "untrack a file"
out=$(cd "$t/r" && sh "$script" main 2>&1); code=$?
[ $code = 2 ] || fail "exit $code, not 2: $out"
[ "$(cat "$t/r/src/local.txt" 2>/dev/null)" = kept ] || fail "the local copy of src/local.txt changed or is gone"
[ $fails = "$f0" ] && echo "ok $case"

case=dirty-worktree-is-refused; f0=$fails
echo "// edit" >>"$t/r/src/lib.rs"
(cd "$t/r" && sh "$script" main >/dev/null 2>&1); code=$?
[ $code = 2 ] || fail "exit $code, not 2"
[ $fails = "$f0" ] && echo "ok $case"

[ $fails = 0 ]
