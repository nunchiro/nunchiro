"""With `autotests = false` cargo silently skips an unlisted test file."""
import tomllib
import unittest
import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NAMED = re.compile(r"--test[ =]+([A-Za-z0-9_-]+)")
MODULE = re.compile(r'^#\[path = "([^"]+)"\]\nmod [a-z_0-9]+;$', re.M)


def targets(crate):
    manifest = tomllib.loads((crate / "Cargo.toml").read_text())
    names = {t["name"] for t in manifest.get("test", [])}
    if manifest["package"].get("autotests", True):
        names |= {f.stem for f in (crate / "tests").glob("*.rs")}
    return names


def unrun(crate):
    manifest = tomllib.loads((crate / "Cargo.toml").read_text())
    if manifest["package"].get("autotests", True):
        return []
    reached = {t["path"] for t in manifest.get("test", [])}
    for path in sorted(reached):
        reached |= {f"tests/{m}" for m in MODULE.findall((crate / path).read_text())}
    return sorted({f"tests/{f.name}" for f in (crate / "tests").glob("*.rs")} - reached)


class EveryTestFileRuns(unittest.TestCase):
    def test_every_test_file_is_built(self):
        for manifest in sorted(ROOT.glob("crates/*/Cargo.toml")):
            with self.subTest(crate=manifest.parent.name):
                self.assertEqual(unrun(manifest.parent), [], "add it to tests/joined.rs, or give it a [[test]] entry")

    def test_every_test_name_in_ci_is_a_target(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        named = {n for line in ci.splitlines() if "cargo " in line for n in NAMED.findall(line)}
        self.assertTrue(named, "no --test name found in ci.yml: the pattern no longer matches")
        real = set().union(*(targets(m.parent) for m in ROOT.glob("crates/*/Cargo.toml")))
        self.assertEqual(sorted(named - real), [], "ci.yml builds a test target that does not exist")


if __name__ == "__main__":
    unittest.main()
