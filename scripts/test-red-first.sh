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
git init -q -b main "$t/r"
printf '[package]\nname = "fx"\nversion = "0.1.0"\nedition = "2021"\n\n[workspace]\n' >"$t/r/Cargo.toml"
printf 'target/\nCargo.lock\n' >"$t/r/.gitignore"
mkdir -p "$t/r/src" "$t/r/tests"
printf 'pub fn add(a: i32, b: i32) -> i32 {\n    a + b + 1\n}\n' >"$t/r/src/lib.rs"
g add -A; g commit -qm main
branch() {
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
check 0 "Red: proven at"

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

case=dirty-worktree-is-refused; f0=$fails
echo "// edit" >>"$t/r/src/lib.rs"
(cd "$t/r" && sh "$script" main >/dev/null 2>&1); code=$?
[ $code = 2 ] || fail "exit $code, not 2"
[ $fails = "$f0" ] && echo "ok $case"

[ $fails = 0 ]
