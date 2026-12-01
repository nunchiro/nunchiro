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

DEADLINE = re.compile(r"Instant::now\(\)\s*\+")
TEST_FILE = re.compile(r"^crates/[^/]+/(tests/.*|src/(.*/)?(tests/.*|\w*tests))\.rs$")


def counts(root):
    files = subprocess.run(["git", "-C", str(root), "ls-files", "crates"], capture_output=True, text=True,
                           check=True).stdout.splitlines() if (Path(root) / ".git").exists() else \
        [str(p.relative_to(root)) for p in Path(root, "crates").rglob("*.rs")]
    out = {}
    for p in files:
        f = Path(root, p)
        if TEST_FILE.match(p) and f.is_file():
            n = len(DEADLINE.findall(f.read_text(errors="replace")))
            if n:
                out[p] = n
    return out


if __name__ == "__main__":
    c = counts(sys.argv[1] if len(sys.argv) > 1 else ".")
    for p, n in sorted(c.items()):
        print(n, p)
    print("total", sum(c.values()))
