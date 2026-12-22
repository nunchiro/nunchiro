"""With `autotests = false` cargo silently skips an unlisted test file."""
import re
import shutil
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NAMED = re.compile(r"--test[ =]+([A-Za-z0-9_-]+)")
MODULE = re.compile(r'^#\[path = "([^"]+)"\]\nmod [a-z_0-9]+;$', re.M)
PAIR = re.compile(r'^#\[path = "([a-z_0-9]+)(?:/main)?\.rs"\]\nmod \1;\n', re.M)
ALLOW = "#![allow(clippy::duplicate_mod)]"


PAIR_OF_A = '#[path = "a.rs"]\nmod a;\n'


def stray(crate):
    """What joined.rs holds besides plain pairs of one path and the module of the same name."""
    joined = crate / "tests/joined.rs"
    return PAIR.sub("", joined.read_text().replace(ALLOW, "")).strip() if joined.exists() else ""


def targets(crate):
    manifest = tomllib.loads((crate / "Cargo.toml").read_text())
    names = {t["name"] for t in manifest.get("test", [])}
    if manifest["package"].get("autotests", True):
        names |= {f.stem for f in (crate / "tests").glob("*.rs")}
        names |= {f.parent.name for f in (crate / "tests").glob("*/main.rs")}
    return names


def unrun(crate):
    manifest = tomllib.loads((crate / "Cargo.toml").read_text())
    if manifest.get("package", {}).get("autotests", True):
        return []
    reached = {t["path"] for t in manifest.get("test", [])}
    for path in sorted(reached):
        reached |= {f"tests/{m}" for m in MODULE.findall((crate / path).read_text())}
    found = [*(crate / "tests").glob("*.rs"), *(crate / "tests").glob("*/main.rs")]
    return sorted({f.relative_to(crate).as_posix() for f in found} - reached)


class EveryTestFileRuns(unittest.TestCase):
    def test_every_test_file_is_built(self):
        for manifest in sorted(ROOT.glob("crates/*/Cargo.toml")):
            with self.subTest(crate=manifest.parent.name):
                self.assertEqual(unrun(manifest.parent), [], "add it to tests/joined.rs, or give it a [[test]] entry")
                self.assertEqual(stray(manifest.parent), "", "joined.rs takes only #[path] + mod pairs of one name")

    def test_every_test_name_in_ci_is_a_target(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        named = {n for line in ci.splitlines() if "cargo " in line for n in NAMED.findall(line)}
        self.assertTrue(named, "no --test name found in ci.yml: the pattern no longer matches")
        real = set().union(*(targets(m.parent) for m in ROOT.glob("crates/*/Cargo.toml")))
        self.assertEqual(sorted(named - real), [], "ci.yml builds a test target that does not exist")


class GuardCatches(unittest.TestCase):
    def crate(self, files):
        root = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, root)
        base = {"Cargo.toml": '[package]\nautotests = false\n[[test]]\nname = "joined"\npath = "tests/joined.rs"\n',
                "tests/joined.rs": PAIR_OF_A, "tests/a.rs": ""}
        for name, text in {**base, **files}.items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(text)
        return root

    def test_a_good_crate_passes(self):
        crate = self.crate({})
        self.assertEqual((unrun(crate), stray(crate)), ([], ""))

    def test_a_folder_test_without_an_entry_is_unrun(self):
        self.assertEqual(unrun(self.crate({"tests/probe/main.rs": ""})), ["tests/probe/main.rs"])

    def test_a_declaration_that_is_not_a_plain_pair_is_stray(self):
        for text in ('#[path = "a.rs"]\nmod b;\n', "#[cfg(any())]\n" + PAIR_OF_A,
                     '#[path = "a.rs"]\n#[cfg(any())]\nmod a;\n'):
            with self.subTest(text=text):
                self.assertNotEqual(stray(self.crate({"tests/joined.rs": text})), "")


if __name__ == "__main__":
    unittest.main()
