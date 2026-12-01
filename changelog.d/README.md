# Changelog fragments

- A pull request with a change users can see adds one new file here, `<short-slug>.md` (lowercase a-z, 0-9, hyphens; no subfolder), and never edits CHANGELOG.md; CI refuses that edit and any other file name here.
- The file holds one or more `- ` bullets in user words, exactly as they should read in CHANGELOG.md: no heading, no ticket numbers.
- At the version bump, `python3 -B scripts/changelog-fold.py --version X.Y.Z` moves every fragment into CHANGELOG.md, after the lines already under `## Next`, and deletes the files.
- Until that fold, unreleased lines live here as well as under `## Next` in CHANGELOG.md; nothing reads this folder but the fold.
