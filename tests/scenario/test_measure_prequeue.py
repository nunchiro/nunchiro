"""The pre-queue merge check of scripts/measure-dev-speed.py: `git merge-tree --write-tree` on a throwaway repository.
Fixtures only: no gh, no network, no owner file."""
import importlib.util
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("devspeed_prequeue", ROOT / "scripts/measure-dev-speed.py")
speed = importlib.util.module_from_spec(spec)
spec.loader.exec_module(speed)
NOW = "2026-11-28T12:00:00Z"


class Repo(unittest.TestCase):
    """main moved on after the branches left it:
    stale    changes the line main changed since (conflicts with the base)
    clean    adds its own file
    left     rewrites shared.txt one way  \\ each merges with the base,
    right    rewrites shared.txt another  /  not with the other
    orphan   shares no history with main"""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="prequeue-test-"))
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.repo = self.tmp / "repo"
        self.repo.mkdir()
        self.git("init", "-q", "-b", "main")
        self.commit("main.txt", "one\n", "init")
        self.write("shared.txt", "base\n")
        self.git("add", "-A")
        self.git("commit", "-q", "-m", "shared")
        self.branch("stale", "main.txt", "theirs\n")
        self.git("checkout", "-q", "main")
        self.commit("main.txt", "two\n", "main moved")
        self.branch("clean", "own.txt", "own\n")
        self.branch("left", "shared.txt", "left\n")
        self.branch("right", "shared.txt", "right\n")
        self.git("checkout", "-q", "--orphan", "orphan")
        self.commit("orphan.txt", "alone\n", "orphan")
        self.git("checkout", "-q", "main")

    def git(self, *args, cwd=None):
        return subprocess.run(["git", "-C", str(cwd or self.repo), "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                               "-c", "gc.auto=0", *args], capture_output=True, text=True, check=True).stdout.strip()

    def write(self, name, text):
        (self.repo / name).write_text(text)

    def commit(self, name, text, message):
        self.write(name, text)
        self.git("add", "-A")
        self.git("commit", "-q", "-m", message)

    def branch(self, name, file, text):
        self.git("checkout", "-q", "-b", name, "main")
        self.commit(file, text, name)
        self.git("checkout", "-q", "main")

    def sha(self, ref):
        return self.git("rev-parse", ref)

    def state(self):
        """Everything a read-only check must leave as it was: refs, HEAD, the index, the work tree and the objects."""
        objects = sorted(str(p.relative_to(self.repo)) for p in (self.repo / ".git/objects").rglob("*"))
        return (self.git("for-each-ref"), self.git("symbolic-ref", "HEAD"), (self.repo / ".git/index").read_bytes(),
                self.git("status", "--porcelain"), objects)

    def pr(self, number, branch, state="OPEN", oid=None):
        return dict(number=number, state=state, headRefName=branch, headRefOid=oid or self.sha(branch),
                    createdAt="2026-11-27T00:00:00Z", mergedAt=None, title=branch, commits=[], statusCheckRollup=[],
                    autoMergeEnabledAt=[], mergeQueue=[], mergeCommits=[], files=[])


class Prequeue(Repo):
    def test_supplied_refs_are_checked_against_the_base_and_in_pairs(self):
        q = speed.prequeue(None, base="main", refs=["stale", "clean", "left", "right"], repo=self.repo)
        self.assertIsNone(q["unavailable"], q)
        self.assertEqual(q["base_sha"], self.sha("main"))
        self.assertEqual((q["heads"], q["checked"], q["conflicts"], q["conflicting"]), (4, 4, 1, ["stale"]))
        # stale already conflicts with the base, so it is in no pair: clean, left and right make three
        self.assertEqual((q["pairs"], q["pair_conflicts"], q["conflicting_pairs"]), (3, 1, [["left", "right"]]))
        self.assertEqual(q["skipped"], [])

    def test_the_repository_is_not_written(self):
        (self.repo / "dirty.txt").write_text("work in progress\n")
        before = self.state()
        speed.prequeue(None, base="main", refs=["stale", "clean", "left", "right"], repo=self.repo)
        self.assertEqual(self.state(), before)

    def test_only_open_pull_requests_by_their_head_commit(self):
        prs = [self.pr(3, "stale"), self.pr(2, "clean"), self.pr(1, "right", state="MERGED"), self.pr(4, "left", state="CLOSED")]
        q = speed.prequeue(prs, base="main", repo=self.repo)
        self.assertEqual((q["source"], q["heads"], q["checked"], q["conflicts"], q["conflicting"]),
                         ("open pull requests", 2, 2, 1, ["#3"]))
        self.assertIn(speed.COLLISION_LIMITS[-1], q["limits"])  # the search leaves long-untouched ones out

    def test_a_head_the_clone_lacks_is_skipped_not_a_conflict(self):
        # the branch name exists here, but at an older commit than the pull request's head: never judged in its place
        prs = [self.pr(5, "clean", oid="1" * 40), dict(self.pr(6, "clean"), headRefOid=None), self.pr(7, "clean")]
        q = speed.prequeue(prs, base="main", repo=self.repo)
        self.assertEqual((q["heads"], q["checked"], q["conflicts"]), (3, 1, 0), q)
        self.assertEqual(q["skipped"], [dict(ref="#5", reason="head commit not in this clone"),
                                        dict(ref="#6", reason="no head commit in the pull-request data")])

    def test_a_missing_ref_and_unrelated_history_are_skipped(self):
        q = speed.prequeue(None, base="main", refs=["no-such-branch", "orphan", "--help"], repo=self.repo)
        self.assertEqual((q["checked"], q["conflicts"], q["pair_conflicts"]), (0, None, None), q)
        self.assertEqual([x["ref"] for x in q["skipped"]], ["no-such-branch", "orphan", "--help"])
        self.assertEqual(q["skipped"][0]["reason"], "ref not found in this clone")
        self.assertIn("git merge-tree failed", q["skipped"][1]["reason"])

    def test_no_open_pull_request_is_a_measured_zero(self):
        q = speed.prequeue([self.pr(1, "stale", state="MERGED")], base="main", repo=self.repo)
        self.assertEqual((q["unavailable"], q["heads"], q["checked"], q["conflicts"], q["pairs"]), (None, 0, 0, 0, 0), q)

    def test_unavailable_is_said_not_raised(self):
        empty = self.tmp / "not-a-repo"
        empty.mkdir()
        for q, why in ((speed.prequeue(None, base="main", refs=["clean"], repo=empty), "not a git repository"),
                       (speed.prequeue(None, base="nope", refs=["clean"], repo=self.repo), "base nope not found"),
                       (speed.prequeue(None, base="main", repo=self.repo), "pull requests not read"),
                       (speed.prequeue([dict(number=1)], base="main", repo=self.repo), "state missing")):
            self.assertIn(why, q["unavailable"] or "", q)
            self.assertIsNone(q["conflicts"], q)

    def shim(self, arms):
        """Puts a `git` first on PATH that does what the shell case 'arms' say for the calls they match."""
        shim = self.tmp / "bin"
        shim.mkdir(exist_ok=True)
        real = shutil.which("git", path=os.environ["PATH"].replace(f"{shim}{os.pathsep}", ""))
        (shim / "git").write_text(f'#!/bin/sh\ncase " $* " in {arms} esac\nexec {real} "$@"\n')
        (shim / "git").chmod(0o700)
        patch = mock.patch.dict(os.environ, PATH=f"{shim}{os.pathsep}{os.environ['PATH']}")
        patch.start()
        self.addCleanup(patch.stop)

    def stalled(self, arms, refs):
        """The check with a `git` that hangs on the calls 'arms' send to sleep, each call bounded at 2 s."""
        self.shim(arms)
        with mock.patch.object(speed, "PREQUEUE_TIMEOUT_S", 2, create=True):
            return speed.prequeue(None, base="main", refs=refs, repo=self.repo)

    def test_a_stalled_git_on_the_base_is_unavailable(self):
        for call in ("rev-parse --git-path", "rev-parse --verify", "merge-tree"):
            q = self.stalled(f'*" {call} "*) exec sleep 20;;', ["clean"])
            self.assertIn("timed out after 2 s", q["unavailable"] or "", (call, q))
            self.assertIsNone(q["conflicts"])

    def test_a_stalled_head_is_skipped_and_the_rest_checked(self):
        q = self.stalled(f'*" --write-tree {self.sha("main")} {self.sha("stale")} "*) exec sleep 20;;', ["stale", "clean"])
        self.assertEqual(q["skipped"], [dict(ref="stale", reason="git timed out after 2 s")], q)
        self.assertEqual((q["unavailable"], q["checked"], q["conflicts"]), (None, 1, 0))

    def test_a_stalled_pair_is_skipped(self):
        base = self.sha("main")
        for arms in ('*" commit-tree "*) exec sleep 20;;',
                     f'*" --write-tree {base} "*) ;; *" merge-tree "*) exec sleep 20;;'):
            q = self.stalled(arms, ["clean", "left"])
            self.assertEqual(q["skipped"], [dict(ref="clean + left", reason="pair not merged (git timed out after 2 s)")], q)
            self.assertEqual((q["checked"], q["conflicts"], q["pairs"], q["pair_conflicts"]), (2, 0, 0, 0))

    def test_a_git_without_write_tree_is_unavailable(self):
        self.shim('*" merge-tree "*) echo "fatal: unknown rev --write-tree" >&2; exit 128;;')
        q = speed.prequeue(None, base="main", refs=["clean"], repo=self.repo)
        self.assertIn("git 2.38 or later", q["unavailable"] or "", q)
        self.assertIsNone(q["conflicts"])


class Report(Repo):
    def measure(self, prs, **kw):
        keep = speed.git
        self.addCleanup(setattr, speed, "git", keep)
        speed.git = lambda *a: "abc1234\n"
        log = self.tmp / "ci-main.log"
        log.write_text("")
        return speed.measure(7, record_path=self.tmp / "record.jsonl", log_path=log, now=speed.iso(NOW), core=[],
                             prs=prs, runs=[], prequeue_repo=self.repo, prequeue_base="main", **kw)

    def test_shown_beside_the_queue_conflicts_which_stay_as_they_were(self):
        prs = [dict(self.pr(1, "stale"), mergeQueue=[dict(type="added", at="2026-11-27T01:00:00Z", reason=None),
                                                     dict(type="removed", at="2026-11-27T02:00:00Z", reason="merged")])]
        d = self.measure(prs)
        self.assertEqual((d["collisions"]["tries"], d["collisions"]["conflicts"]), (1, 0))
        self.assertEqual(d["collisions"], speed.collisions(prs, speed.iso(NOW) - 7 * speed.DAY))
        self.assertEqual((d["prequeue"]["conflicts"], d["prequeue"]["conflicting"]), (1, ["#1"]))
        json.dumps(d)
        lines = speed.report(d).splitlines()
        at = next(i for i, x in enumerate(lines) if x.startswith("Pre-queue merge check"))
        self.assertIn("1 of 1 open pull requests conflict with the base (#1)", lines[at])
        self.assertTrue(any(x.startswith("Collisions: 0 conflicts in 1 merge-queue tries") for x in lines[:at]))

    def test_supplied_refs_replace_the_pull_requests(self):
        d = self.measure([self.pr(1, "stale")], prequeue_refs=["left", "right", "gone"])
        self.assertEqual((d["prequeue"]["source"], d["prequeue"]["conflicts"], d["prequeue"]["pair_conflicts"]),
                         ("supplied refs", 0, 1))
        text = speed.report(d)
        self.assertIn("left + right", text)
        self.assertIn("skipped: gone (ref not found in this clone)", text)

    def test_an_unavailable_check_still_reports(self):
        d = self.measure([dict(self.pr(1, "stale"), state="MERGED")], )
        d["prequeue"] = speed.prequeue(None, base="main", repo=self.repo)
        self.assertIn("Pre-queue merge check (git merge-tree): unavailable: pull requests not read", speed.report(d))

    def test_the_flags_are_taken_beside_the_selftest(self):
        r = subprocess.run([sys.executable, "-B", str(ROOT / "scripts/measure-dev-speed.py"), "--prequeue-base", "main",
                            "--prequeue-refs", "a", "b", "--selftest"], capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 0, r.stderr)


if __name__ == "__main__":
    unittest.main()
