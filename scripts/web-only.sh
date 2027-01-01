#!/bin/sh
# Exit 0 when every file a pull request adds or edits since its merge base with <ref> is window code, a window test or a
# safe text that no Rust file reads, so CI may skip the Rust build and test jobs (the web job still compiles the core and runs the
# window and scenario tests); exit 1 for anything else (another path, a delete or rename, no change); any other exit is
# an error. CI skips only on 0 (tests/scenario/test_web_only.py).
# Safe: web/src/** and web/tests/** whose path no file under crates/ or app/src-tauri/ names (include_str! of
# web/src/settings.ts, providers.tsx, onboarding/state.ts, webwidgets/bridge.ts and the like are found by that search,
# comments too, which only makes the rule stricter), the safe texts of scripts/docs-only.sh, and docs/design/** under the
# same search (checked 2027-01-01: Rust code reads single files of it by their path and walks none of it). Not safe: web/index.html, package files, build and TypeScript config,
# any other path, and the folders a Rust test walks. The merge queue skips by this rule too,
# so a miss here reaches main untested.
set -u
ref=${1:?usage: web-only.sh <ref>}
base=$(git merge-base "$ref" HEAD) || exit 2
all=$(git diff --no-renames --name-only "$base" HEAD) || exit 2
other=$(git diff --no-renames --name-only --diff-filter=am "$base" HEAD) || exit 2
[ -n "$all" ] && [ -z "$other" ] || exit 1
printf '%s\n' "$all" | while IFS= read -r f; do
  case $f in
    # Rust reads these by a path it puts together (crates/nunchiro-core/tests/widgets_run.rs; team/face_presets.rs for the
    # avatars), so the search below cannot find them.
    web/src/widgets/* | web/src/webwidgets/* | web/src/approval/* | web/src/bots/avatars/*) exit 1 ;;
    web/src/* | web/tests/*) ;;
    README.md | CHANGELOG.md | GLOSSARY.md | SECURITY.md | docs/product.md | docs/brand/trademark-search-2026-11.md) ;;
    changelog.d/*.md | docs/design/*) ;;
    *) exit 1 ;;
  esac
  # A Rust file that names this path may read it at build or test time.
  if git grep -q -F -e "$f" HEAD -- crates app/src-tauri; then exit 1; fi
done
