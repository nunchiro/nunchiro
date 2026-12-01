"""scripts/changelog-fold.py on a throwaway git repo: the fragments in changelog.d/ land under "## Next" (or a new
"## X.Y.Z" with --version) in the order they were first committed, then by name; they are deleted; a second run changes
nothing; a bad fragment is refused with nothing changed; no fragments is fine. No network."""
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HEAD = "# Changelog\n\nWhat changed.\n\n"
OLD = "## 0.1.1\n\n- Old line one.\n- Old line two.\n\n## 0.1.0\n\n- First.\n"


class Fold(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp(prefix="changelog-fold-"))
        self.addCleanup(shutil.rmtree, self.dir)
        (self.dir / "scripts").mkdir()
        shutil.copy(ROOT / "scripts/changelog-fold.py", self.dir / "scripts")
        self.git("init", "-q")
        self.git("config", "user.email", "t@localhost")
        self.git("config", "user.name", "t")
        self.put("changelog.d/README.md", "How to write a fragment.\n")
        self.put("CHANGELOG.md", HEAD + "## Next\n\n- Already here,\n  wrapped.\n\n" + OLD)
        self.commit("base", 1000)

    def git(self, *args, env=None):
        return subprocess.run(["git", *args], cwd=self.dir, check=True, capture_output=True, text=True,
                              env={**os.environ, **(env or {})}).stdout

    def put(self, rel, text):
        (self.dir / rel).parent.mkdir(parents=True, exist_ok=True)
        (self.dir / rel).write_text(text)

    def commit(self, msg, when):  # `when`: seconds after 2026-01-01 UTC
        self.git("add", "-A")
        date = f"@{1767225600 + when} +0000"
        self.git("commit", "-q", "-m", msg, env={"GIT_COMMITTER_DATE": date, "GIT_AUTHOR_DATE": date})

    def run_fold(self, *args):
        r = subprocess.run(["python3", "-B", "scripts/changelog-fold.py", *args], cwd=self.dir, capture_output=True, text=True)
        return r.returncode, r.stdout + r.stderr

    def changelog(self):
        return (self.dir / "CHANGELOG.md").read_text()

    def two_fragments(self):
        # zeta committed first, so it folds before alpha; beta has the same date as alpha and folds after it by name
        self.put("changelog.d/zeta.md", "- Zeta changed,\n  over two lines.\n")
        self.commit("zeta", 2000)
        self.put("changelog.d/beta.md", "- Beta changed.\n")
        self.put("changelog.d/alpha.md", "- Alpha changed.\n- And a second alpha line.\n")
        self.commit("alpha and beta", 3000)

    def test_fragments_fold_under_next_in_commit_order_and_are_deleted(self):
        self.two_fragments()
        code, out = self.run_fold()
        self.assertEqual(code, 0, out)
        self.assertEqual(self.changelog(), HEAD + "## Next\n\n- Already here,\n  wrapped.\n- Zeta changed,\n  over two lines.\n"
                         "- Alpha changed.\n- And a second alpha line.\n- Beta changed.\n\n" + OLD)
        self.assertEqual(sorted(p.name for p in (self.dir / "changelog.d").iterdir()), ["README.md"])
        self.assertIn("alpha.md", out)
        folded = self.changelog()
        code, out = self.run_fold()
        self.assertEqual((code, self.changelog()), (0, folded), out)
        self.assertIn("nothing to fold", out)

    def test_an_uncommitted_fragment_comes_last(self):
        self.two_fragments()
        self.put("changelog.d/aaa.md", "- Not committed yet.\n")
        self.assertEqual(self.run_fold()[0], 0)
        self.assertIn("- Beta changed.\n- Not committed yet.\n\n## 0.1.1", self.changelog())

    def test_version_takes_next_s_place_and_its_lines(self):
        self.two_fragments()
        code, out = self.run_fold("--version", "0.1.2")
        self.assertEqual(code, 0, out)
        self.assertEqual(self.changelog(), HEAD + "## 0.1.2\n\n- Already here,\n  wrapped.\n- Zeta changed,\n  over two lines.\n"
                         "- Alpha changed.\n- And a second alpha line.\n- Beta changed.\n\n" + OLD)
        folded = self.changelog()
        self.assertEqual(self.run_fold("--version", "0.1.2")[0], 0)
        self.assertEqual(self.changelog(), folded, "a second run changes nothing")

    def test_version_without_next_goes_above_the_newest_version(self):
        self.put("CHANGELOG.md", HEAD + OLD)
        self.put("changelog.d/one.md", "- One.\n")
        self.commit("one", 2000)
        self.assertEqual(self.run_fold("--version", "0.1.2")[0], 0)
        self.assertEqual(self.changelog(), HEAD + "## 0.1.2\n\n- One.\n\n" + OLD)

    def test_next_is_made_when_missing(self):
        self.put("CHANGELOG.md", HEAD + OLD)
        self.put("changelog.d/one.md", "- One.\n")
        self.commit("one", 2000)
        self.assertEqual(self.run_fold()[0], 0)
        self.assertEqual(self.changelog(), HEAD + "## Next\n\n- One.\n\n" + OLD)

    def test_a_bad_fragment_is_refused_and_nothing_changes(self):
        self.put("changelog.d/good.md", "- Good.\n")
        for name, text in (("heading.md", "## Added\n- A line.\n"), ("prose.md", "Some prose.\n"), ("empty.md", "\n")):
            with self.subTest(name):
                self.put(f"changelog.d/{name}", text)
                before = self.changelog()
                code, out = self.run_fold()
                self.assertEqual(code, 1, out)
                self.assertIn(name, out)
                self.assertEqual(self.changelog(), before)
                self.assertTrue((self.dir / "changelog.d/good.md").exists(), "the good fragment stays")
                (self.dir / f"changelog.d/{name}").unlink()

    def test_no_fragments_is_fine(self):
        code, out = self.run_fold()
        self.assertEqual(code, 0, out)
        self.assertIn("nothing to fold", out)
        shutil.rmtree(self.dir / "changelog.d")
        self.assertEqual(self.run_fold()[0], 0)
        self.assertEqual(self.changelog(), HEAD + "## Next\n\n- Already here,\n  wrapped.\n\n" + OLD)

    def test_a_released_version_is_refused(self):
        self.put("changelog.d/one.md", "- One.\n")
        self.commit("one", 2000)
        before = self.changelog()
        code, out = self.run_fold("--version", "0.1.1")
        self.assertEqual(code, 2, out)
        self.assertIn("0.1.1", out)
        self.assertEqual(self.changelog(), before)
        self.assertTrue((self.dir / "changelog.d/one.md").exists(), "the fragment stays")

    def test_a_bad_version_is_usage(self):
        self.assertEqual(self.run_fold("--version", "next")[0], 2)


if __name__ == "__main__":
    unittest.main()
