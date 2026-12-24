#!/bin/sh
# Before a pull request is marked ready and before its first review: the checks CI's lint job runs on Linux, plus the
# tests scripts/changed-tests.py chooses for this change (its rules and blind spots: that script's header). The
# ratchets run beside the other checks. It runs tests and changes no tracked file.
#   sh scripts/pre-pr.sh [--web] [<base ref>]
# Base default: github/main when a `github` remote exists (origin may be a private mirror), else origin/main.
# Rust: the chosen tests run; when changed-tests chose the whole set, only the tests that read whole source folders run
# here (its `scans:` line) and the merge queue runs the rest. --web also runs the window specs it chose (they build
# the core: minutes); use it when the change touches web/src.
# Exit 1 when a check failed, 2 on a usage error. CI does not call it.
set -u
web=0
if [ "${1:-}" = --web ]; then web=1; shift; fi
[ $# -le 1 ] || { echo "usage: sh scripts/pre-pr.sh [--web] [<base ref>]" >&2; exit 2; }
if [ -n "${1:-}" ]; then base=$1
elif git remote get-url github >/dev/null 2>&1; then base=github/main
else base=origin/main; fi
head_sha=$(git rev-parse HEAD 2>/dev/null || echo unknown)
echo "pre-pr: HEAD $head_sha (base $base)"
if [ -n "$(git status --porcelain 2>/dev/null)" ]; then
  echo "pre-pr: WARNING working tree has uncommitted changes (local checks read the working tree)" >&2
fi
git fetch -q "${base%%/*}" "${base#*/}" 2>/dev/null || echo "pre-pr: no fetch, checking against the local $base" >&2
tmp=$(mktemp -d "${TMPDIR:-/tmp}/pre-pr.XXXXXX") || exit 2
trap 'rm -rf "$tmp"' EXIT
python3 -B .github/scripts/ratchets.py "$base" > "$tmp/ratchets" 2>&1 &
ratchets=$!
failed=0
step() {
  name=$1
  shift
  start=$(date +%s)
  if "$@" > "$tmp/out" 2>&1; then
    echo "pre-pr: ok   $name ($(($(date +%s) - start)) s)"
  else
    failed=1
    echo "pre-pr: FAIL $name"
    cat "$tmp/out"
  fi
}
git log --format=%B "$base..HEAD" > "$tmp/messages"
step "commit messages" sh scripts/check-messages.sh "$tmp/messages"
if [ -f .github/scripts/comment-check.py ] && [ -f architecture/comment-baseline.tsv ]; then
  step "comment-check (warn-only)" python3 -B .github/scripts/comment-check.py \
    --base "$base" --mode ratchet --baseline architecture/comment-baseline.tsv --warn-only
fi
step "cargo fmt --all --check" cargo fmt --all --check
step "web typecheck" pnpm --dir web typecheck
step "page-free web specs" env WEB_CORE_LIST=.github/scripts/page-free.txt \
  sh .github/scripts/web-core.sh --config ../.github/scripts/page-free.config.ts
# The app check compares the licence notices with the lock files, and it runs only in the merge queue. The same inputs
# (the list in check-app.sh) decide here. The generator works offline, so every locked crate is fetched first.
notices() {
  cargo fetch --locked && cargo fetch --locked --manifest-path app/src-tauri/Cargo.toml &&
    sh scripts/gen-notices.sh --check
}
sh scripts/check-app.sh --needed "$base" > "$tmp/needed" 2>&1
case $? in
  0) step "licence notices" notices ;;
  1) ;;
  *) failed=1; echo "pre-pr: FAIL licence notices: check-app.sh --needed"; cat "$tmp/needed" ;;
esac
python3 -B scripts/changed-tests.py "$base" --print > "$tmp/chosen" 2>&1 || { failed=1; cat "$tmp/chosen"; }
rust=$(sed -n 's/^nextest: //p' "$tmp/chosen")
scenario=$(sed -n 's/^scenario: //p' "$tmp/chosen")
specs=$(sed -n 's/^web: //p' "$tmp/chosen" | sed 's#web/tests/##g')
case $rust in
  '' | none) ;;
  'all()')
    echo "pre-pr: changed-tests chose the whole Rust set: only the source scans run here (the merge queue runs it)"
    scans=$(sed -n 's/^scans: //p' "$tmp/chosen")
    if [ -n "$scans" ]; then
      step "source-scan Rust tests" sh scripts/test.sh cargo nextest run --config-file scripts/nextest.toml -E "$scans"
    else
      failed=1
      echo "pre-pr: FAIL source-scan Rust tests: changed-tests printed no scans, so none ran"
    fi ;;
  *) step "chosen Rust tests" sh scripts/test.sh cargo nextest run --config-file scripts/nextest.toml -E "$rust" ;;
esac
# One test file or spec a word: the repository's test paths hold no spaces.
# shellcheck disable=SC2086
case $scenario in
  '' | none) ;;
  *) step "chosen scenario tests" sh scripts/test.sh python3 -B -m unittest $scenario ;;
esac
if [ "$web" = 1 ]; then
  # shellcheck disable=SC2086
  case $specs in
    '' | none) ;;
    *) step "chosen window specs" sh -c 'cd web && exec sh ../scripts/test.sh pnpm exec playwright test --project=chromium "$@"' sh $specs ;;
  esac
fi
if wait "$ratchets"; then echo "pre-pr: ok   ratchets"; else failed=1; echo "pre-pr: FAIL ratchets"; cat "$tmp/ratchets"; fi
exit "$failed"
