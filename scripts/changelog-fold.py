#!/usr/bin/env python3
"""Fold the changelog fragments (changelog.d/*.md, one per pull request) into CHANGELOG.md.

  python3 -B scripts/changelog-fold.py                    append them under "## Next" (made above the newest version
                                                          section when it is missing)
  python3 -B scripts/changelog-fold.py --version X.Y.Z    at the version bump: "## Next" becomes "## X.Y.Z" (made above
                                                          the newest version section when there is no "## Next"), with
                                                          the fragments appended; no "## Next" is left behind

Fragments go in the order they were first committed, then by name; an uncommitted one comes last. A folded fragment is
deleted. A fragment with a heading, a line that is neither a "- " bullet nor an indented continuation, or no bullet at
all is refused, and then nothing is changed. A second run finds nothing to fold and changes nothing.
A --version whose section is already in CHANGELOG.md (a released version) is refused when there is something to fold.
Exit 0 done or nothing to do, 1 a fragment refused, 2 usage or a released version.
"""
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CHANGELOG, FRAGMENTS, NEXT = ROOT / "CHANGELOG.md", ROOT / "changelog.d", "## Next"


def fragments():
    def first_commit(p):  # seconds since the epoch; an uncommitted fragment sorts last
        out = subprocess.run(["git", "log", "--diff-filter=A", "--format=%ct", "--", str(p.relative_to(ROOT))],
                             cwd=ROOT, capture_output=True, text=True).stdout.split()
        return int(out[-1]) if out else float("inf")
    found = [p for p in FRAGMENTS.glob("*.md") if p.name != "README.md"] if FRAGMENTS.is_dir() else []
    return sorted(found, key=lambda p: (first_commit(p), p.name))


def bullets(path):
    """The fragment's lines, or an error naming what is wrong."""
    rows = [l.rstrip() for l in path.read_text().splitlines() if l.strip()]
    for l in rows:
        if l.startswith("#"):
            return f"{path.name}: has a heading ({l}); a fragment holds only \"- \" bullets"
        if not (l.startswith("- ") or l.startswith(" ")):
            return f"{path.name}: \"{l}\" is not a \"- \" bullet or an indented continuation"
    if not any(l.startswith("- ") for l in rows):
        return f"{path.name}: has no \"- \" bullet"
    return rows


def fold(text, rows, version=None):
    """CHANGELOG text with `rows` appended under "## Next", or under "## <version>" (which takes "## Next"'s place
    and lines)."""
    lines = text.splitlines()
    heads = [i for i, l in enumerate(lines) if l.startswith("## ")]
    sections = [(lines[i], lines[i + 1:j]) for i, j in zip(heads, heads[1:] + [len(lines)])]
    preamble = lines[:heads[0]] if heads else lines

    def trim(body):
        body = list(body)
        while body and not body[0].strip():
            body.pop(0)
        while body and not body[-1].strip():
            body.pop()
        return body
    target = f"## {version}" if version else NEXT
    names = [h for h, _ in sections]
    if version and NEXT in names:
        at = names.index(NEXT)
        rows = trim(sections[at][1]) + rows
        if target in names:
            del sections[at]
        else:
            sections[at] = (target, [])
        names = [h for h, _ in sections]
    if target not in names:
        sections.insert(0, (target, []))
        names.insert(0, target)
    at = names.index(target)
    sections[at] = (target, [""] + trim(trim(sections[at][1]) + rows) + [""])
    out = trim(preamble) + [""]
    for h, body in sections:
        out += [h] + body
    return "\n".join(trim(out)) + "\n"


def main(argv):
    version = None
    if argv[:1] == ["--version"] and len(argv) == 2 and re.fullmatch(r"\d+\.\d+\.\d+", argv[1]):
        version = argv[1]
    elif argv:
        print(__doc__.split("\n\n")[1], file=sys.stderr)
        return 2
    found = fragments()
    parsed = [(p, bullets(p)) for p in found]
    bad = [r for _, r in parsed if isinstance(r, str)]
    for b in bad:
        print(f"changelog-fold: refused {b}", file=sys.stderr)
    if bad:
        return 1
    text = CHANGELOG.read_text()
    if not found and not (version and NEXT in text.splitlines()):
        print("changelog-fold: nothing to fold")
        return 0
    if version and any(l == f"## {version}" or l.startswith(f"## {version} ") for l in text.splitlines()):
        print(f"changelog-fold: refused --version {version}: CHANGELOG.md already has a released \"## {version}\" "
              "section; give the new version's number", file=sys.stderr)
        return 2
    CHANGELOG.write_text(fold(text, [l for _, rows in parsed for l in rows], version))
    for p in found:
        p.unlink()
    target = f"## {version}" if version else NEXT
    print(f"changelog-fold: {len(found)} fragment(s) under \"{target}\" in CHANGELOG.md"
          + ("".join(f"\n  folded and deleted changelog.d/{p.name}" for p in found)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
