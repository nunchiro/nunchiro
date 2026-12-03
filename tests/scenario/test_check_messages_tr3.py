"""TR3 red-first proof guard in scripts/check-red-first.py, scripts/check-messages.sh, and scripts/red-first.sh."""
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
CHECK_MESSAGES = os.path.join(ROOT, "scripts", "check-messages.sh")
CHECK_RED_FIRST = os.path.join(ROOT, "scripts", "check-red-first.py")
RED_FIRST_SH = os.path.join(ROOT, "scripts", "red-first.sh")

sys.path.insert(0, os.path.join(ROOT, "scripts", "measure"))
import scorecard  # noqa: E402


class CheckMessagesTr3(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="check-messages-tr3-")
        self.addCleanup(lambda: shutil.rmtree(self.dir, ignore_errors=True))

    def write_body(self, name, text):
        path = os.path.join(self.dir, name)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
        return path

    def run_check_red_first(self, title, body, ref=""):
        cmd = [sys.executable, "-B", CHECK_RED_FIRST, "--title", title]
        if ref:
            cmd += ["--ref", ref]
        return subprocess.run(cmd, input=body, capture_output=True, text=True)

    def run_pr_mode(self, title, body, ref="main-branch"):
        title_file = self.write_body("pr-title.txt", title + "\n")
        body_file = self.write_body("pr-body.txt", body + "\n")
        ref_file = self.write_body("pr-ref.txt", ref + "\n")
        gh = os.path.join(self.dir, "gh")
        with open(gh, "w", encoding="utf-8") as f:
            f.write(
                "#!/bin/sh\n"
                'case "$*" in\n'
                f'  *head.ref*) cat "{ref_file}" ;;\n'
                '  *commits*) echo "commit 123456789: plain commit message" ;;\n'
                f'  *) cat "{title_file}"; cat "{body_file}" ;;\n'
                "esac\n"
            )
        os.chmod(gh, os.stat(gh).st_mode | stat.S_IXUSR)
        env = dict(os.environ, PATH=self.dir + os.pathsep + os.environ["PATH"])
        return subprocess.run(["sh", CHECK_MESSAGES, "--pr", "42"], capture_output=True, text=True, env=env)

    def run_title_mode(self, title, body, ref=""):
        path = self.write_body("body.md", body)
        cmd = ["sh", CHECK_MESSAGES, "--title", title]
        if ref:
            cmd += ["--ref", ref]
        cmd.append(path)
        return subprocess.run(cmd, capture_output=True, text=True)

    def test_fix_flake_race_titles_without_red_first_fail(self):
        for title in (
            "fix: handle empty config",
            "Fixes crash on startup",
            "Resolve flaky terminal spec",
            "Stop flake in wait helper",
            "Eliminate race on socket close",
            "Avoid races in session cleanup",
        ):
            with self.subTest(title=title):
                body = "Summary of the change.\n\nAll tests pass."
                r_py = self.run_check_red_first(title, body, ref="chore/patch")
                self.assertEqual(r_py.returncode, 1, r_py.stderr)
                self.assertTrue(r_py.stderr.strip(), "expected actionable error on stderr")

                r_pr = self.run_pr_mode(title, body, ref="chore/patch")
                self.assertEqual(r_pr.returncode, 1, r_pr.stderr)

                r_title = self.run_title_mode(title, body)
                self.assertEqual(r_title.returncode, 1, r_title.stderr)

    def test_fix_title_with_old_red_prefix_fails(self):
        title = "fix: guard empty response"
        old_body = "Summary.\n\nRed: proven at 1234567, 1 test file(s) fail on the old code and pass on the branch\n"
        r_py = self.run_check_red_first(title, old_body, ref="fix/empty-response")
        self.assertEqual(r_py.returncode, 1, r_py.stderr)

        r_pr = self.run_pr_mode(title, old_body, ref="fix/empty-response")
        self.assertEqual(r_pr.returncode, 1, r_pr.stderr)

        r_title = self.run_title_mode(title, old_body)
        self.assertEqual(r_title.returncode, 1, r_title.stderr)

    def test_fix_branch_without_fix_title_still_requires_red_first(self):
        r_pr = self.run_pr_mode("core: guard empty queue", "Details only.", ref="fix/empty-queue")
        self.assertEqual(r_pr.returncode, 1, r_pr.stderr)

        r_title = self.run_title_mode("core: guard empty queue", "Details only.", ref="fix/empty-queue")
        self.assertEqual(r_title.returncode, 1, r_title.stderr)

    def test_red_first_heading_without_test_name_or_real_failure_fails(self):
        bad_bodies = (
            "## Red first\n\nIt failed before the change.\n",
            "Red first: 0 tests failed in tests/scenario/test_example.py\n",
            "Red first: tests/scenario/test_example.py passed; failed: 0\n",
            "Red first: test_example did not fail on main\n",
            "Red first: test_example would fail without the fix\n",
            "Red first: none\n\n## Tests\ntest_example failed earlier.\n",
            "## Red first\n\ntest_example ran.\n\n## Notes\nIt failed once.\n",
        )
        for body in bad_bodies:
            with self.subTest(body=body):
                # Triggers via RED_FIRST heading even when title/ref look like a feature PR.
                r_py = self.run_check_red_first("Add sidebar badge", body, ref="feat/badge")
                self.assertEqual(r_py.returncode, 1, r_py.stderr)

                r_pr = self.run_pr_mode("Add sidebar badge", body, ref="feat/badge")
                self.assertEqual(r_pr.returncode, 1, r_pr.stderr)

                r_title = self.run_title_mode("Add sidebar badge", body)
                self.assertEqual(r_title.returncode, 1, r_title.stderr)

    def test_valid_red_first_proof_passes(self):
        good_bodies = (
            "## Summary\nGuard empty input.\n\n## Red first\nRan `tests/scenario/test_example.py`: test_empty failed with AssertionError.\n",
            "Red first: `tests/add.rs` (`two_and_two_make_four`) failed at abc1234\n",
            "Red first, before the change:\n```\ntest core::test_guard ... FAILED\n```\n",
            "## Red first\n`sidebar.spec.ts` panicked before the guard.\n",
        )
        for body in good_bodies:
            with self.subTest(body=body):
                self.assertTrue(scorecard.red_first(body))

                r_py = self.run_check_red_first("fix: guard empty input", body, ref="fix/guard")
                self.assertEqual((r_py.returncode, r_py.stderr), (0, ""))

                r_pr = self.run_pr_mode("fix: guard empty input", body, ref="fix/guard")
                self.assertEqual((r_pr.returncode, r_pr.stderr), (0, ""))

                r_title = self.run_title_mode("fix: guard empty input", body, ref="fix/guard")
                self.assertEqual((r_title.returncode, r_title.stderr), (0, ""))

    def test_feature_pr_without_fix_word_or_red_first_passes(self):
        title = "Add keyboard shortcut palette"
        body = "Adds a command palette for quick navigation.\n\nVerified manually."
        r_py = self.run_check_red_first(title, body, ref="feat/palette")
        self.assertEqual((r_py.returncode, r_py.stderr), (0, ""))

        r_pr = self.run_pr_mode(title, body, ref="feat/palette")
        self.assertEqual((r_pr.returncode, r_pr.stderr), (0, ""))

        r_title = self.run_title_mode(title, body, ref="feat/palette")
        self.assertEqual((r_title.returncode, r_title.stderr), (0, ""))

    def test_file_mode_remains_backwards_compatible(self):
        path = self.write_body("draft.txt", "fix: plain message without red-first\n")
        r = subprocess.run(["sh", CHECK_MESSAGES, path], capture_output=True, text=True)
        self.assertEqual((r.returncode, r.stderr), (0, ""))

    def test_title_mode_still_checks_private_words(self):
        body = "## Red first\nRan tests/scenario/test_x.py: test_x failed.\n"
        r = self.run_title_mode("fix: bad word (" + "ticket " + "99)", body)
        self.assertEqual(r.returncode, 1, r.stderr)

    def test_red_first_script_output_passes_scorecard_and_guard(self):
        # Exercise the real scripts/red-first.sh on a throwaway git repo with a stub cargo (no Rust build).
        repo = os.path.join(self.dir, "repo")
        bindir = os.path.join(self.dir, "bin")
        os.makedirs(os.path.join(repo, "src"))
        os.makedirs(os.path.join(repo, "tests"))
        os.makedirs(bindir)

        fake_cargo = os.path.join(bindir, "cargo")
        with open(fake_cargo, "w", encoding="utf-8") as f:
            f.write(
                "#!/bin/sh\n"
                "if grep -q 'a + b + 1' src/lib.rs; then\n"
                "  echo 'test two_and_two_make_four ... FAILED'\n"
                "  exit 101\n"
                "fi\n"
                "echo 'test two_and_two_make_four ... ok'\n"
                "exit 0\n"
            )
        os.chmod(fake_cargo, os.stat(fake_cargo).st_mode | stat.S_IXUSR)

        def git(*args):
            subprocess.run(
                [
                    "git", "-C", repo,
                    "-c", "user.name=t",
                    "-c", "user.email=t@example.invalid",
                    "-c", "commit.gpgsign=false",
                    "-c", "core.hooksPath=/dev/null",
                    *args,
                ],
                check=True,
                capture_output=True,
                text=True,
            )

        git("init", "-q", "-b", "main")
        with open(os.path.join(repo, "Cargo.toml"), "w", encoding="utf-8") as f:
            f.write('[package]\nname = "fx"\nversion = "0.1.0"\nedition = "2021"\n')
        with open(os.path.join(repo, "src", "lib.rs"), "w", encoding="utf-8") as f:
            f.write("pub fn add(a: i32, b: i32) -> i32 { a + b + 1 }\n")
        git("add", "-A")
        git("commit", "-qm", "main")

        git("checkout", "-q", "-b", "fix/add")
        with open(os.path.join(repo, "src", "lib.rs"), "w", encoding="utf-8") as f:
            f.write("pub fn add(a: i32, b: i32) -> i32 { a + b }\n")
        with open(os.path.join(repo, "tests", "add.rs"), "w", encoding="utf-8") as f:
            f.write("#[test]\nfn two_and_two_make_four() { assert_eq!(fx::add(2, 2), 4); }\n")
        git("add", "-A")
        git("commit", "-qm", "fix add")

        env = dict(os.environ, PATH=bindir + os.pathsep + os.environ["PATH"])
        r = subprocess.run(["sh", RED_FIRST_SH, "main"], cwd=repo, capture_output=True, text=True, env=env)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

        proof_lines = [line for line in r.stdout.splitlines() if line.startswith("Red first:")]
        self.assertEqual(len(proof_lines), 1, r.stdout)
        proof_line = proof_lines[0]

        self.assertTrue(scorecard.RED_FIRST.search(proof_line), proof_line)
        self.assertTrue(scorecard.red_first(proof_line), proof_line)
        self.assertTrue(scorecard.red_first(r.stdout), r.stdout)

        r_guard = self.run_title_mode("fix: add off by one", proof_line + "\n", ref="fix/add")
        self.assertEqual((r_guard.returncode, r_guard.stderr), (0, ""))

        # A not-proven run must NOT satisfy scorecard.red_first().
        with open(fake_cargo, "w", encoding="utf-8") as f:
            f.write("#!/bin/sh\necho 'test two_and_two_make_four ... ok'\nexit 0\n")
        r_bad = subprocess.run(["sh", RED_FIRST_SH, "main"], cwd=repo, capture_output=True, text=True, env=env)
        self.assertEqual(r_bad.returncode, 1, r_bad.stdout + r_bad.stderr)
        self.assertFalse(scorecard.red_first(r_bad.stdout), r_bad.stdout)


if __name__ == "__main__":
    unittest.main()
