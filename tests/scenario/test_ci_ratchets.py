"""The ratchets of scripts/ run in the pull-request gate (.github/scripts/ratchets.py from the lint job of ci.yml): no
baseline may gain a line or a higher count, and no count may rise above the larger of its baseline and the base
commit's own count. Fixtures on a throwaway git repo; no network."""
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
COPY = ["scripts/raw-literals.sh", "scripts/raw-literal-ratchet.sh", "scripts/file-size-ratchet.sh",
        "scripts/measure/scorecard.py", ".github/scripts/ratchets.py"]


class Wired(unittest.TestCase):
    def test_every_baseline_is_guarded_by_a_gate_job(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        lint = ci.split("\n  lint:", 1)[1].split("\n  rust-build:", 1)[0]
        self.assertIn("git show HEAD^:.github/scripts/ratchets.py", lint, "the lint job runs the base commit's ratchets")
        self.assertIn("fetch-depth: 0", lint, "the ratchets read the base commit")
        script = (ROOT / ".github/scripts/ratchets.py").read_text()
        for base in sorted((ROOT / "scripts").glob("*.baseline")):
            self.assertIn(f"scripts/{base.name}", script, f"{base.name} is not guarded in the gate")
        # the browser ratchets run inside the web job's core set; their baselines only shrink (above)
        core = (ROOT / "web/tests/core-set.txt").read_text()
        for spec in ("dead-click.spec.ts", "overlap-check.spec.ts"):
            self.assertRegex(core, re.compile(rf"^{re.escape(spec)}$", re.M))

    @staticmethod
    def job(name):
        """One job's text of ci.yml, up to the next job."""
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        return re.split(r"\n  [a-z-]+:\n", ci.split(f"\n  {name}:\n", 1)[1], maxsplit=1)[0]

    @staticmethod
    def steps(job):
        chunks = re.split(r"\n      - ", "\n" + job.split("\n    steps:\n", 1)[1])
        return [c for c in chunks if c.strip() and not all(l.lstrip().startswith("#") for l in c.strip().splitlines())]

    def test_auto_merge_starts_no_pull_request_run(self):
        # the `ready-ci` label decides readiness; a run at auto-merge enable retested the commit and cancelled the first
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        on = ci.split("\n  pull_request:\n", 1)[1].split("\n  merge_group:", 1)[0]
        types = re.search(r"^    types: \[(.*)\]$", on, re.M).group(1).split(", ")
        self.assertEqual(types, ["opened", "synchronize", "reopened", "labeled"])

    def test_an_unready_pull_request_runs_playwright_only_when_what_it_reads_changed(self):
        changes = self.job("changes")
        self.assertIn("playwright: ${{ steps.webtests.outputs.playwright }}", changes)
        webtests = next(s for s in self.steps(changes) if s.startswith("id: webtests"))
        self.assertIn('echo "playwright=$playwright" >> "$GITHUB_OUTPUT"', webtests)
        self.assertIn("READY: ${{ contains(github.event.pull_request.labels.*.name, 'ready-ci') }}", webtests)
        pw = re.search(r'\[ "\$READY" != true \] && git diff --quiet "origin/\$BASE\.\.\.HEAD" -- (.*?); then playwright=false',
                       webtests, re.S).group(1).replace("\\\n", " ").split()
        self.assertEqual(pw, ["web", "scripts/dead-click.baseline", "scripts/dead-click-check.sh",
                              "scripts/overlap.baseline", "scripts/overlap-check.sh"])
        # only the three lint-only baselines, by name: a new baseline still starts the job
        needed = re.search(r'git diff --quiet "origin/\$BASE\.\.\.HEAD" -- (.*?); then needed=false',
                           webtests, re.S).group(1).replace("\\\n", " ").split()
        self.assertEqual(needed, ["web", "scripts", "tests/scenario", "':(exclude)scripts/file-sizes.baseline'",
                                  "':(exclude)scripts/fn-sizes.baseline'", "':(exclude)scripts/test-deadlines.baseline'"])
        # fails open: both start true and narrow only for a pull request, each in one place
        run = [l.strip() for l in webtests.split("run: |\n", 1)[1].split("\n        env:", 1)[0].splitlines()]
        self.assertEqual(run[:3], ["needed=true", "playwright=true", 'if [ "$EVENT" = pull_request ]; then'])
        end = run.index("fi")
        for flag in ("needed=false", "playwright=false"):
            self.assertEqual(sum(l.count(flag) for l in run), 1, flag)
            self.assertTrue(any(flag in l for l in run[3:end]), flag)
        steps = self.steps(self.job("web"))
        gated = "if: needs.changes.outputs.playwright != 'false'"
        for marker in ("id: pw", "path: ~/Library/Caches/ms-playwright", "playwright install chromium",
                       ".github/scripts/web-core.sh"):
            step = next(s for s in steps if marker in s)
            self.assertIn(gated, step, marker)
        docs = next(i for i, s in enumerate(steps) if "scripts/check-cli-docs.sh" in s)
        build = next(i for i, s in enumerate(steps) if "cargo build -q -p nunchiro" in s)
        self.assertIn("if: needs.changes.outputs.playwright == 'false'", steps[build])
        self.assertEqual(build, docs - 1, "the core is built directly before check-cli-docs reads it")

    def test_a_queue_job_first_checks_that_its_entry_still_exists(self):
        firsts = {name: self.steps(self.job(name))[0] for name in ("rust-build", "rust-test", "app", "web")}
        for name, first in firsts.items():
            self.assertTrue(first.startswith("name: Stop when this queue entry is gone"), name)
            self.assertEqual(first, firsts["rust-build"], f"{name}: the four copies are identical")
        first = firsts["rust-build"]
        self.assertIn("if: github.event_name == 'merge_group'", first)
        # git bounds a silent server itself (exit 128) and its helper ends with it; an alarm around git left it running
        self.assertIn("git -c http.lowSpeedLimit=1 -c http.lowSpeedTime=30 ls-remote --exit-code "
                      '"$GITHUB_SERVER_URL/$GITHUB_REPOSITORY" "$GITHUB_REF"', first)
        self.assertNotIn("alarm", first)
        # only "no such ref" (2), seen on both tries, stops the job; any other result goes on
        self.assertIn('[ "$rc" = 2 ] || break', first)
        self.assertIn('if [ "$gone" = 2 ]; then', first)

    def test_the_queue_checks_the_message_that_lands(self):
        # without a restart at auto-merge, a title or body edited after the pull-request run lands as the squash message
        step = next(s for s in self.steps(self.job("lint")) if s.startswith("name: Landing commit message"))
        self.assertIn("if: github.event_name == 'merge_group'\n", step)
        self.assertIn('git log -1 --format=%B > "$RUNNER_TEMP/landing-message"', step)
        self.assertIn('scripts/check-messages.sh "$RUNNER_TEMP/landing-message"', step)


class Ratchets(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp(prefix="ci-ratchets-"))
        self.addCleanup(shutil.rmtree, self.dir)
        for rel in COPY:
            (self.dir / rel).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(ROOT / rel, self.dir / rel)
        self.git("init", "-q")
        self.git("config", "user.email", "t@localhost")
        self.git("config", "user.name", "t")
        # main is already over its baselines: a.css has 2 hex (baseline 1), big.rs 2,600 lines (baseline 2,500)
        self.put("web/src/a.css", "a { color: #fff; background: #000; }\n")
        self.put("src/big.rs", "x\n" * 2600)
        self.put("src/mid.rs", "x\n" * 1700)  # listed under the limit, also over its number
        self.put("scripts/raw-literals.baseline", "hex a.css 1\n")
        self.put("scripts/file-sizes.baseline", "# header\n2500 src/big.rs\n1500 src/mid.rs\n")
        self.put("scripts/dead-click.baseline", "s|div.a|A\n")
        self.commit("base")
        self.git("tag", "base")

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.dir, check=True, capture_output=True, text=True).stdout

    def put(self, rel, text):
        (self.dir / rel).parent.mkdir(parents=True, exist_ok=True)
        (self.dir / rel).write_text(text)

    def commit(self, msg):
        self.git("add", "-A")
        self.git("commit", "-q", "-m", msg)

    def check(self, ref="base"):
        """As the lint job runs it: the base commit's copy of the script."""
        script = self.dir.parent / (self.dir.name + "-ratchets.py")
        self.addCleanup(lambda: script.unlink(missing_ok=True))
        script.write_text(self.git("show", "base:.github/scripts/ratchets.py"))
        r = subprocess.run(["python3", "-B", str(script), ref], cwd=self.dir, capture_output=True, text=True)
        return r.returncode, r.stdout + r.stderr

    def test_a_change_cannot_loosen_its_own_gate(self):
        # the counter, the source-file pattern and this script all come from the base commit
        for rel, text in (("scripts/raw-literals.sh", "exit 0\n"),
                          ("scripts/measure/scorecard.py", 'import re\nSOURCE = re.compile("^$")\nNOT_SOURCE = SOURCE\n'),
                          (".github/scripts/ratchets.py", "print('ok')\n")):
            self.put(rel, text)
            self.put("web/src/a.css", "a { color: #fff; background: #000; border-color: #111; }\n")
            self.put("src/big.rs", "x\n" * 2601)
            self.commit("loosen " + rel)
            code, out = self.check()
            self.assertEqual(code, 1, rel)
            self.assertIn("a.css", out, rel)
            self.assertIn("src/big.rs", out, rel)
            self.git("reset", "-q", "--hard", "base")

    def test_changelog_md_changes_only_in_a_fold(self):
        self.put("CHANGELOG.md", "# Changelog\n\n## Next\n\n- Old.\n")
        self.put("changelog.d/old.md", "- Waiting to fold.\n")
        self.put("Cargo.toml", 'version = "0.1.1"\n')
        self.commit("changelog")
        self.git("tag", "-f", "base")
        # an edit of CHANGELOG.md alone fails, and names the folder to use instead
        self.put("CHANGELOG.md", "# Changelog\n\n## Next\n\n- Old.\n- New.\n")
        self.commit("edit")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("changelog.d/", out)
        # a fragment alone passes
        self.git("reset", "-q", "--hard", "base")
        self.put("changelog.d/new.md", "- New.\n")
        self.commit("fragment")
        self.assertEqual(self.check()[0], 0, self.check()[1])
        # a fold (CHANGELOG.md, a fragment gone, the version files) passes; with a code file too, it fails
        self.git("reset", "-q", "--hard", "base")
        self.put("CHANGELOG.md", "# Changelog\n\n## 0.1.2\n\n- Old.\n- Waiting to fold.\n")
        (self.dir / "changelog.d/old.md").unlink()
        self.put("Cargo.toml", 'version = "0.1.2"\n')
        self.commit("fold")
        self.assertEqual(self.check()[0], 0, self.check()[1])
        self.put("src/code.rs", "fn f() {}\n")
        self.commit("and code")
        self.assertEqual(self.check()[0], 1)

    def test_a_version_bump_with_no_fragment_passes(self):
        # the lines are already under "## Next" and changelog.d/ is empty: --version only renames the heading
        self.put("CHANGELOG.md", "# Changelog\n\n## Next\n\n- Old.\n\n## 0.1.1\n\n- Older.\n")
        self.put("Cargo.toml", 'version = "0.1.1"\n')
        self.commit("changelog")
        self.git("tag", "-f", "base")
        self.put("CHANGELOG.md", "# Changelog\n\n## 0.1.2\n\n- Old.\n\n## 0.1.1\n\n- Older.\n")
        self.put("Cargo.toml", 'version = "0.1.2"\n')
        self.commit("bump")
        self.assertEqual(self.check()[0], 0, self.check()[1])

    def test_changelog_d_holds_only_top_level_lowercase_fragments(self):
        # the fold reads changelog.d/*.md only: any other file there is a line that never ships
        for rel, code in (("changelog.d/note.txt", 1), ("changelog.d/UP.MD", 1), ("changelog.d/sub/s.md", 1),
                          ("changelog.d/Mixed-Case.md", 1), ("changelog.d/a-slug-2.md", 0), ("changelog.d/.gitkeep", 0)):
            with self.subTest(rel):
                self.git("reset", "-q", "--hard", "base")
                self.put(rel, "- A line.\n")
                self.commit("add " + rel)
                got, out = self.check()
                self.assertEqual(got, code, out)
                if code:
                    self.assertIn(rel, out)

    def test_a_non_ascii_fragment_name_is_refused(self):
        # git quotes such a name ("changelog.d/\303\251t\303\251.md") unless the diff is read with -z
        self.put("changelog.d/été.md", "- A line.\n")
        self.commit("non-ascii")
        code, out = self.check()
        self.assertEqual(code, 1, out)
        self.assertIn("changelog.d/été.md", out)

    def test_a_file_named_like_an_option_still_counts(self):
        self.put("web/src/-b.css", "b { color: #abc; }\n")
        self.commit("dash file")
        self.assertEqual(self.check()[0], 1)

    def test_the_first_landing_runs_the_checkout_s_copy(self):
        # main before this gate has no ratchets.py at HEAD^: the step falls back to the checkout's copy
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertIn('git cat-file -e HEAD^:.github/scripts/ratchets.py', ci)
        self.assertIn('|| cp .github/scripts/ratchets.py', ci)

    def test_no_base_commit_says_so_in_one_line(self):
        code, out = self.check("no-such-ref")
        self.assertEqual(code, 2)
        self.assertEqual(out.strip().count("\n"), 0, out)
        self.assertIn("no base commit", out)

    def test_main_over_its_baseline_does_not_block_an_unrelated_change(self):
        self.put("README.md", "hi\n")
        self.commit("docs")
        self.assertEqual(self.check()[0], 0, self.check()[1])

    def test_a_count_above_the_base_fails(self):
        self.put("web/src/a.css", "a { color: #fff; background: #000; border-color: #111; }\n")
        self.commit("one more hex")
        code, out = self.check()
        self.assertEqual(code, 1)
        self.assertIn("a.css", out)

    def test_a_new_file_with_a_literal_fails(self):
        self.put("web/src/b.css", "b { color: #abc; }\n")
        self.commit("new literal")
        self.assertEqual(self.check()[0], 1)

    def test_a_file_that_grows_fails_and_one_that_shrinks_passes(self):
        self.put("src/big.rs", "x\n" * 2601)
        self.commit("grow")
        self.assertEqual(self.check()[0], 1)
        self.put("src/big.rs", "x\n" * 2400)
        self.commit("shrink")
        self.assertEqual(self.check()[0], 0, self.check()[1])

    def test_a_new_file_over_the_limit_fails(self):
        self.put("src/new.rs", "x\n" * 2001)
        self.commit("big new file")
        self.assertEqual(self.check()[0], 1)

    def test_a_baseline_may_catch_up_with_the_base_s_own_count(self):
        # main is over its baselines (a.css 2 hex, big.rs 2,600 lines): writing those numbers down loosens nothing,
        # since the gate already allows them; one more, or a file the base never had, still fails
        self.put("scripts/raw-literals.baseline", "hex a.css 2\n")
        self.put("scripts/file-sizes.baseline", "# header\n2600 src/big.rs\n1700 src/mid.rs\n")
        self.commit("catch up")
        self.assertEqual(self.check()[0], 0, self.check()[1])
        for rel, text in (("scripts/raw-literals.baseline", "hex a.css 3\n"), ("scripts/raw-literals.baseline", "hex b.css 1\n"),
                          ("scripts/file-sizes.baseline", "2601 src/big.rs\n")):
            self.git("reset", "-q", "--hard", "base")
            self.put(rel, text)
            self.commit("too far " + rel)
            code, out = self.check()
            self.assertEqual(code, 1, text)
            self.assertIn(rel, out)
        self.git("reset", "-q", "--hard", "base")

    def test_a_baseline_may_shrink_but_never_grow(self):
        self.put("scripts/dead-click.baseline", "")
        self.put("scripts/raw-literals.baseline", "")
        self.put("web/src/a.css", "a { }\n")
        self.commit("fixed")
        self.assertEqual(self.check()[0], 0, self.check()[1])
        for rel, text in (("scripts/dead-click.baseline", "s|div.b|B\n"), ("scripts/raw-literals.baseline", "hex a.css 5\n"),
                          ("scripts/file-sizes.baseline", "2700 src/big.rs\n")):
            self.git("checkout", "-q", "base", "--", ".")
            self.put(rel, text)
            self.commit("loosen " + rel)
            code, out = self.check()
            self.assertEqual(code, 1, rel)
            self.assertIn(rel, out)
            self.git("reset", "-q", "--hard", "base")


if __name__ == "__main__":
    unittest.main()
