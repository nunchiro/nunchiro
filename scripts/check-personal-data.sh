#!/bin/sh
# Refuses personal data in what lands in the public repository: the contents of files, not only the text of a pull
# request (scripts/check-messages.sh reads that). Two rules, one line per hit, never the value itself:
#   personal-path   /Users/<name>, /Volumes/<name> or /home/<name> where <name> is not a placeholder
#   personal-email  an address whose domain is not a reserved, project or service domain
# Usage: scripts/check-personal-data.sh --all            every tracked text file of the working tree
#        scripts/check-personal-data.sh --staged         the lines the index adds (a commit hook)
#        scripts/check-personal-data.sh --diff A..B      the lines `git diff A..B` adds (net change)
#        scripts/check-personal-data.sh --range REV...   the lines each commit of a `git log REV...` adds, one commit
#                                                        at a time, so a path added and removed again inside a branch
#                                                        is still found: it was public in that commit (merges skipped)
#        scripts/check-personal-data.sh FILE...          the given text files
# Exit 0 clean; 1 with `file:line: rule` (and the commit in --range mode) on stderr; 2 on bad usage.
#
# What is not a hit (this is the whole allowlist; a new entry needs a reason a reviewer can read):
#  - a path name that is a placeholder: one character, one that starts with a dot, empty (`/Users/<name>`, `/Users/$USER`,
#    `/Users/...`), the generic names below, or an address of a network volume (digits and dots)
#  - a path embedded in a longer path (`<temp>/home/x`, `host.example/home/x`, `/System/Volumes/Data`)
#  - an address at a reserved or project domain (example.*, *.invalid, *.test, *.local), at GitHub, GitLab, Anthropic,
#    OpenAI or Cloudflare (a clone URL's `git@`, a trailer's `noreply@`), a one-letter domain (`a@b.co`), an image or
#    source file name that looks like one (`icon@2x.png`), and `development@svengreb.de` (the public contact of the
#    Nord theme author, credited in web/src/themes/dropped.ts)
#  - any address in a third-party notice file (licenses/, NOTICES, THIRD_PARTY_NOTICES.md, LICENSE): the authors of
#    other projects name themselves there on purpose. Paths are still checked in those files.
#  - a line that carries the words `personal-data-ok`, for a fixture that must hold such a value on purpose
set -u
LC_ALL=C; export LC_ALL  # bytes, not characters: a file of another encoding must not stop awk
usage() {
  echo "usage: $0 --all | --staged | --diff A..B | --range REV... | FILE..." >&2
  exit 2
}
[ $# -ge 1 ] || usage
tmp=$(mktemp -d "${TMPDIR:-/tmp}/check-personal-data.XXXXXX") || exit 2
trap 'rm -rf "$tmp"' EXIT

cat >"$tmp/scan.awk" <<'AWK'
function load(set, list,    a, n, i) {
  n = split(list, a, " ")
  for (i = 1; i <= n; i++) set[a[i]] = 1
}
function endswith(s, suf) {
  return length(s) >= length(suf) && substr(s, length(s) - length(suf) + 1) == suf
}
function hit(file, n, label, rule) {
  printf "check-personal-data: %s:%d%s: %s\n", file, n, label, rule > "/dev/stderr"
  hits++
}
# 1 when /Users/, /Volumes/ or /home/ is followed by a real-looking name somewhere in the line
function path_hit(text,    rest, off, root, start, before, name, k, c, lname) {
  rest = text; off = 0
  while (match(rest, /\/(Users|Volumes|home)\//)) {
    root = substr(rest, RSTART + 1, RLENGTH - 2)
    start = off + RSTART
    before = start > 1 ? substr(text, start - 1, 1) : ""
    rest = substr(rest, RSTART + RLENGTH)
    off = start + length(root) + 1
    if (before ~ /[A-Za-z0-9_.~>})-]/) continue
    name = ""
    for (k = 1; k <= length(rest); k++) {
      c = substr(rest, k, 1)
      if (index(stops, c)) break
      name = name c
    }
    if (name == "" || length(name) < 2 || substr(name, 1, 1) == ".") continue
    lname = tolower(name)
    if (lname ~ /^[0-9.]+$/) continue
    if (root == "Users" && (lname in okUsers)) continue
    if (root == "Volumes" && (lname in okVolumes)) continue
    if (root == "home" && (lname in okHome)) continue
    return 1
  }
  return 0
}
function email_ok(addr, dom,    n, labels, suf) {
  if (addr in okAddr) return 1
  for (suf in okDomain)
    if (dom == suf || endswith(dom, "." suf)) return 1
  n = split(dom, labels, ".")
  if (length(labels[n - 1]) == 1) return 1
  if (n == 2 && labels[1] ~ /^[0-9]x$/) return 1
  return (labels[n] in okExt)
}
# 1 when the line holds an address that is not allowed
function email_hit(text,    rest, m, at) {
  rest = text
  while (match(rest, /[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.[A-Za-z][A-Za-z]+/)) {
    m = tolower(substr(rest, RSTART, RLENGTH))
    rest = substr(rest, RSTART + RLENGTH)
    at = index(m, "@")
    if (!email_ok(m, substr(m, at + 1))) return 1
  }
  return 0
}
function scan(file, n, text, label,    f) {
  if (index(text, "personal-data-ok")) return
  if (path_hit(text)) hit(file, n, label, "personal-path")
  f = file; sub(/^\.\//, "", f)
  if (f ~ /^licenses\// || f ~ /(^|\/)(LICENSE[^\/]*|NOTICES|THIRD_PARTY_NOTICES\.md)$/) return
  if (email_hit(text)) hit(file, n, label, "personal-email")
}
BEGIN {
  stops = " \t\r/\"'`\\(){}<>,;:*?|$[]%"
  load(okUsers, "me you user username name someone tester target alice bob example shared guest uuuuuuuu 김")
  load(okVolumes, "wt data external other backup preboot macintosh name disk volume nas-10.0.0.5")
  load(okHome, "me you user username name team memory-state runner")
  load(okDomain, "example.com example.org example.net invalid test example local localhost github.com gitlab.com nunchiro.dev nunchiro.app anthropic.com openai.com claude.ai cloudflare.com evil.com")
  load(okExt, "png jpg jpeg gif svg webp ico rgba pdf js ts tsx jsx css json md rs txt html")
  load(okAddr, "development@svengreb.de")
  if (mode == "files") {
    while ((getline file < list) > 0) {
      n = 0
      while ((getline text < file) > 0) scan(file, ++n, text, "")
      close(file)
    }
  } else {
    # a unified diff (git diff -U0, or git log -p -U0 with a \001-led line before each commit): only added lines count
    while ((getline line < "-") > 0) {
      if (oldrem > 0 || newrem > 0) {
        c = substr(line, 1, 1)
        if (c == "+") { newrem--; scan(file, ln++, substr(line, 2), label); continue }
        if (c == "-") { oldrem--; continue }
        if (c == "\\") continue
        oldrem = newrem = 0
      }
      if (substr(line, 1, 1) == "\001") { label = " (commit " substr(line, 2) ")"; continue }
      if (line ~ /^\+\+\+ /) {
        file = substr(line, 5); sub(/\t.*$/, "", file)
        if (file == "/dev/null") file = "/dev/null"; else sub(/^b\//, "", file)
        continue
      }
      if (line ~ /^@@ /) {
        split(line, p, " ")
        o = p[2]; sub(/^-/, "", o); split(o, oo, ",")
        w = p[3]; sub(/^\+/, "", w); split(w, ww, ",")
        oldrem = length(oo[2]) ? oo[2] + 0 : 1
        newrem = length(ww[2]) ? ww[2] + 0 : 1
        ln = ww[1] + 0
      }
    }
  }
  exit hits > 0 ? 1 : 0
}
AWK

DIFFOPTS="--no-ext-diff --no-textconv --no-color --no-renames -U0 --src-prefix=a/ --dst-prefix=b/"
mode=files
case $1 in
  --all)
    top=$(git rev-parse --show-toplevel) || { echo "check-personal-data: not a git work tree" >&2; exit 2; }
    cd "$top" || exit 2
    git ls-files -z | xargs -0 grep -Il -e '' -- >"$tmp/list" 2>/dev/null
    ;;
  --staged)
    mode=added
    # shellcheck disable=SC2086
    git -c core.quotepath=off diff --cached $DIFFOPTS >"$tmp/diff" || exit 2
    ;;
  --diff)
    [ $# -eq 2 ] || usage
    mode=added
    # shellcheck disable=SC2086
    git -c core.quotepath=off diff $DIFFOPTS "$2" -- >"$tmp/diff" || { echo "check-personal-data: cannot diff $2" >&2; exit 2; }
    ;;
  --range)
    [ $# -ge 2 ] || usage
    shift
    mode=added
    # shellcheck disable=SC2086
    git -c core.quotepath=off log --no-merges -p $DIFFOPTS --format='%x01%h' "$@" -- >"$tmp/diff" ||
      { echo "check-personal-data: cannot read the commits of $*" >&2; exit 2; }
    ;;
  -*) usage ;;
  *)
    for f; do
      [ -f "$f" ] || { echo "check-personal-data: no such file: $f" >&2; exit 2; }
    done
    printf '%s\0' "$@" | xargs -0 grep -Il -e '' -- >"$tmp/list" 2>/dev/null
    ;;
esac

if [ "$mode" = files ]; then
  awk -v mode=files -v list="$tmp/list" -f "$tmp/scan.awk" </dev/null
else
  awk -v mode=added -f "$tmp/scan.awk" <"$tmp/diff"
fi
status=$?
[ $status -eq 0 ] ||
  echo "check-personal-data: a personal path or email address in a file; use a placeholder (/Users/<name>, user@example.com), or mark a fixture line that needs one with personal-data-ok" >&2
exit $status
