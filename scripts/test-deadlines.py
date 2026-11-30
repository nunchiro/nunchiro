#!/usr/bin/env python3
"""Hand-written deadlines in Rust tests: `Instant::now() + ...`, the start of a poll-until-timeout loop each test
used to write for itself. New waits use the shared helper (crates/nunchiro-core/tests/fixtures/home.rs `wait_until`
and `wait_for`), which says what it waited for and the last state it saw when it times out. The total may only fall:
scripts/test-deadlines.baseline holds it, and the CI lint job checks it (.github/scripts/ratchets.py).

  python3 -B scripts/test-deadlines.py [ROOT]    prints "count path" per test file, then "total N"
Test files: .rs under a crate's tests/ folder, or a src/ file named tests.rs or *_tests.rs or under a tests/ folder.
"""
import re, subprocess, sys
from pathlib import Path

HELPER = "crates/nunchiro-core/tests/fixtures/home.rs"  # the shared helper's own loop is not a hand-written one
COMMENT = re.compile(r"//.*")  # shortcut: a `//` inside a string literal is cut too, so that line may count low
DIRECT = re.compile(r"Instant::now\(\)\s*(\+|\.checked_add\()|\.elapsed\(\)\s*>=?")
BINDING = re.compile(r"let\s+(?:mut\s+)?(\w+)\s*(?::\s*Instant\s*)?=\s*Instant::now\(\)\s*;")


def deadlines(text):
    """`Instant::now() + d`, `.checked_add(`, `x.elapsed() >= d`, and `+`/`checked_add` on a `let x = Instant::now();`."""
    text = COMMENT.sub("", text)
    n = len(DIRECT.findall(text))
    for name in set(BINDING.findall(text)):
        n += len(re.findall(rf"\b{name}\s*(?:\+|\.checked_add\()", text))
    return n
TEST_FILE = re.compile(r"^crates/[^/]+/(tests/.*|src/(.*/)?(tests/.*|\w*tests))\.rs$")


def counts(root):
    files = subprocess.run(["git", "-C", str(root), "ls-files", "crates"], capture_output=True, text=True,
                           check=True).stdout.splitlines() if (Path(root) / ".git").exists() else \
        [str(p.relative_to(root)) for p in Path(root, "crates").rglob("*.rs")]
    out = {}
    for p in files:
        f = Path(root, p)
        if TEST_FILE.match(p) and p != HELPER and f.is_file():
            n = deadlines(f.read_text(errors="replace"))
            if n:
                out[p] = n
    return out


if __name__ == "__main__":
    c = counts(sys.argv[1] if len(sys.argv) > 1 else ".")
    for p, n in sorted(c.items()):
        print(n, p)
    print("total", sum(c.values()))
