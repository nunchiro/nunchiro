#!/bin/bash
# Opens a revert pull request for one main tip whose CI run failed (.github/workflows/auto-revert.yml).
# Usage: auto-revert.sh SHA RUN_URL    (GH_TOKEN, GH_REPO; DRY_RUN=1 prints the decision and changes nothing)
# It reverts that one commit and nothing more, and skips when:
#   - the commit is no longer on main, or a later main tip (or a rerun of this one) is green: main is fixed already;
#   - the commit's parent was red too: the red came earlier and that tip gets its own revert;
#   - the commit is itself a revert: reverting it would land the broken change again;
#   - its revert branch already exists.
# The pull request's checks: a pull request opened with the workflow's token starts no workflow, so this dispatches
# ci.yml on the branch for `gate`, and reports `ci-guard` itself when the revert changes no gate file (the same paths
# ci-guard.yml checks). A revert that changes the gate gets no ci-guard result: it waits for review like any other.
set -euo pipefail
sha=${1:?usage: auto-revert.sh SHA RUN_URL}
run_url=${2:?usage: auto-revert.sh SHA RUN_URL}
say() { echo "auto-revert: $*"; }

git fetch -q origin main
git merge-base --is-ancestor "$sha" origin/main || { say "$sha is not on main; nothing to do"; exit 0; }
for green in $(gh run list --workflow ci.yml --branch main --event push --status success --limit 50 --json headSha --jq '.[].headSha'); do
  if git merge-base --is-ancestor "$sha" "$green" 2>/dev/null; then say "main tip $green is green; nothing to do"; exit 0; fi
done
parent=$(git rev-parse "$sha^1")
parent_ci=$(gh run list --workflow ci.yml --commit "$parent" --event push --limit 1 --json conclusion --jq '.[0].conclusion // ""')
if [ "$parent_ci" = failure ]; then say "parent $parent was red too; the red came earlier"; exit 0; fi
subject=$(git log -1 --format=%s "$sha")
case $subject in 'Revert "'*) say "$sha is a revert; not reverting it"; exit 0 ;; esac

read -r number head < <(gh api "repos/{owner}/{repo}/commits/$sha/pulls" --jq '[.[] | select(.base.ref == "main")][0] | "\(.number) \(.head.ref)"' 2>/dev/null || echo "null null")
if [ "$number" = null ]; then branch="revert-${sha:0:9}"; else branch="revert-$number-$head"; fi
if git ls-remote --exit-code --heads origin "refs/heads/$branch" >/dev/null; then say "$branch exists already"; exit 0; fi

git switch -q -c "$branch" origin/main
mainline=  # a squash merge has one parent; a merge commit is reverted against its first (main's side)
if [ "$(git rev-list --parents -n 1 "$sha" | wc -w)" -gt 2 ]; then mainline="-m 1"; fi
git -c user.name='github-actions[bot]' -c user.email='41898282+github-actions[bot]@users.noreply.github.com' \
  revert --no-edit $mainline "$sha" || { say "$sha does not revert cleanly on main; a person must fix main"; exit 1; }
title=$(git log -1 --format=%s)
gate=$(git diff --name-only origin/main HEAD | grep -E '^(\.github/|\.gitleaks\.toml$|scripts/(raw-literal-ratchet|file-size-ratchet|raw-literals|docs-only|web-only|check-app|check-personal-data|check-messages)\.sh$|scripts/(fn-sizes|arch-edges|arch-ratchet|test-deadlines|ram-tmp)\.py$|scripts/nextest\.toml$|scripts/measure/scorecard\.py$)' || true)
if [ "${DRY_RUN:-}" = 1 ]; then say "would open $branch: $title (gate files: ${gate:-none})"; exit 0; fi

git push -q origin "$branch"
body="This reverts commit $sha.

Main CI failed on it ($run_url) and no later main tip is green, so this pull request takes it out again. Land it to
make main green, or close it once a fix lands first. Opened by .github/workflows/auto-revert.yml."
url=$(gh pr create --base main --head "$branch" --title "$title" --body "$body") || {
  say "could not open the pull request; the repository must allow GitHub Actions to create pull requests (Settings, Actions, General)"
  exit 1
}
say "opened $url"
gh workflow run ci.yml --ref "$branch"
if [ -z "$gate" ]; then
  gh api "repos/{owner}/{repo}/check-runs" -f name=ci-guard -f head_sha="$(git rev-parse HEAD)" -f status=completed \
    -f conclusion=success -f 'output[title]=no gate files changed' -f 'output[summary]=A revert opened by auto-revert that changes no gate file.' >/dev/null
else
  say "the revert changes gate files, so it waits for the ci-reviewed label: $gate"
fi
