#!/bin/sh
# CI web stage: the Playwright core set (web/tests/core-set.txt) on Chromium, one --grep over its titles. Run from the
# repository root. WEB_CORE_LIST names another list in the same format (the lint job's .github/scripts/page-free.txt).
# shortcut: no quarantine list, a quarantined web test runs here; add one if a flaky test blocks the queue.
set -eu
list=${WEB_CORE_LIST:-web/tests/core-set.txt}
esc() { printf '%s' "$1" | sed 's/[][(){}+*?^$|.\\]/\\&/g'; }
grep_re=""
while IFS= read -r line || [ -n "$line" ]; do
  case "$line" in ''|'#'*) continue ;; esac
  f=${line%% | *}; re=""; [ "$f" = "$line" ] || re=${line#* | }
  [ -f "web/tests/$f" ] || { echo "web-core: $list names '$f', which is not a file in web/tests" >&2; exit 2; }
  if [ -z "$re" ]; then alt="(^| )$(esc "$f")( |\$)"; else alt="(^| )$(esc "$f") .*($re)"; fi
  grep_re="${grep_re:+$grep_re|}$alt"
done < "$list"
[ -n "$grep_re" ] || { echo "web-core: $list lists nothing" >&2; exit 2; }
cd web
exec pnpm exec playwright test --project=chromium --workers="${WEB_CORE_WORKERS:-2}" --retries=1 --grep "$grep_re" "$@"
