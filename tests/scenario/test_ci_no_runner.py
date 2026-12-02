""".github/scripts/no-runner.sh, the judge of ci.yml's `runner-1` and `runner-2`: a macOS job runs once more only when
GitHub cancelled it before it ran a step, with its annotation "not acquired by Runner", and only when no job of the run
failed for real. A fake `gh` answers from fixture files: no network."""
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# The annotation GitHub wrote on a macOS job of a merge-queue run that waited 45 minutes and got no runner (job
# 142561345089, run 46624122153), word for word, and the notice it wrote beside it.
NOT_ACQUIRED = "The job was not acquired by Runner of type hosted even after multiple attempts"
NOTICE = "Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times."
# `gh api <path>`: the jobs list, or one job's annotations (check-runs/<id>/annotations); a missing file is an error.
FAKE_GH = """#!/bin/sh
echo "$*" >> "$FAKE_GH/calls"
case $2 in
  */annotations) f="$FAKE_GH/ann-$(echo "$2" | sed 's|.*/check-runs/||; s|/annotations||')" ;;
  *) f="$FAKE_GH/jobs" ;;
esac
[ -f "$f" ] || { echo "HTTP 404" >&2; exit 1; }
cat "$f"
"""


def job(name, conclusion, steps=0, status="completed"):
    return {"name": name, "status": status, "conclusion": conclusion, "steps": [{"name": f"s{i}"} for i in range(steps)]}


class NoRunner(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp(prefix="ci-no-runner-"))
        self.addCleanup(shutil.rmtree, self.dir)
        (self.dir / "bin").mkdir()
        (self.dir / "bin/gh").write_text(FAKE_GH)
        (self.dir / "bin/gh").chmod(0o755)

    def judge(self, jobs, suffix="", annotations=None, jobs_reply=None):
        """jobs: job dicts (ids are given here); annotations: id -> messages (default: NOT_ACQUIRED and the notice on
        every job that ran no step). Returns the outputs."""
        fake = self.dir / "gh"
        shutil.rmtree(fake, ignore_errors=True)
        fake.mkdir()
        for i, j in enumerate(jobs, 100):
            j["id"] = i
            msgs = (annotations or {}).get(i, [NOT_ACQUIRED, NOTICE] if not j["steps"] else [])
            if msgs is not None:  # None: the read fails
                (fake / f"ann-{i}").write_text(json.dumps([{"annotation_level": "failure", "message": m} for m in msgs]))
        if jobs_reply != "missing":
            (fake / "jobs").write_text(jobs_reply or json.dumps({"total_count": len(jobs), "jobs": jobs}))
        out = self.dir / "output"
        out.write_text("")
        r = subprocess.run([str(ROOT / ".github/scripts/no-runner.sh"), suffix], capture_output=True, text=True, timeout=30,
                           env={"PATH": f"{self.dir / 'bin'}{os.pathsep}{os.environ['PATH']}", "FAKE_GH": str(fake),
                                "GITHUB_OUTPUT": str(out), "REPO": "o/r", "RUN_ID": "7", "ATTEMPT": "1"})
        self.assertEqual(r.returncode, 0, r.stderr)
        return dict(l.split("=", 1) for l in out.read_text().splitlines())

    NONE = {"build": "false", "app": "false", "web": "false", "test": "false", "parts": "[]", "any": "false"}

    def green(self, suffix=""):
        return [job(f"lint", "success", 9), job("changes", "success", 7), job(f"rust-build{suffix}", "success", 18),
                job(f"rust-test{suffix} (1)", "success", 10), job(f"rust-test{suffix} (2)", "success", 10),
                job(f"app{suffix}", "success", 14), job(f"web{suffix}", "success", 20)]

    def test_a_job_that_got_no_runner_runs_again(self):
        jobs = [j for j in self.green() if j["name"] != "web"] + [job("web", "cancelled")]
        self.assertEqual(self.judge(jobs), {**self.NONE, "web": "true", "any": "true"})
        jobs = [j for j in self.green() if j["name"] != "rust-test (2)"] + [job("rust-test (2)", "cancelled")]
        self.assertEqual(self.judge(jobs), {**self.NONE, "test": "true", "parts": "[2]", "any": "true"})

    def test_a_build_that_got_no_runner_brings_both_test_partitions(self):
        jobs = [job("lint", "success", 9), job("rust-build", "cancelled"), job("app", "cancelled"),
                job("rust-test", "skipped"), job("web", "success", 20)]
        self.assertEqual(self.judge(jobs), {**self.NONE, "build": "true", "app": "true", "test": "true",
                                            "parts": "[1, 2]", "any": "true"})

    def test_the_second_judge_reads_only_the_copies(self):
        # the first try's jobs that got no runner are fine; only a copy that got none again runs a third time
        jobs = self.green() + [job("web", "cancelled"), job("app", "cancelled"), job("web-2", "cancelled"),
                               job("app-2", "success", 14)]
        jobs = [j for j in jobs if not (j["name"] in ("web", "app") and j["conclusion"] == "success")]
        self.assertEqual(self.judge(jobs, "-2"), {**self.NONE, "web": "true", "any": "true"})
        self.assertEqual(self.judge([job("web", "cancelled"), job("web-2", "success", 20)], "-2"), self.NONE)

    def test_after_a_copied_build_got_no_runner_only_the_partitions_that_have_not_passed_run(self):
        # The Intel build (`rust-build-2`) also runs for a test partition alone: the arm64 build had passed, and an
        # Intel test needs an Intel build. When that copy gets no runner, the arm64 copy of the tests (`rust-test-3`)
        # runs only the partition that has not passed; run again, a passed partition could only lose its result.
        jobs = [j for j in self.green() if j["name"] != "rust-test (2)"] + [
            job("rust-test (2)", "cancelled"), job("rust-build-2", "cancelled"), job("rust-test-2", "skipped")]
        self.assertEqual(self.judge(jobs, "-2"), {**self.NONE, "build": "true", "test": "true", "parts": "[2]", "any": "true"})
        # the first build got no runner either: no partition has passed, both run
        jobs = [job("lint", "success", 9), job("changes", "success", 7), job("rust-build", "cancelled"),
                job("rust-test", "skipped"), job("web", "success", 20), job("rust-build-2", "cancelled"),
                job("rust-test-2", "skipped")]
        self.assertEqual(self.judge(jobs, "-2"), {**self.NONE, "build": "true", "test": "true", "parts": "[1, 2]",
                                                  "any": "true"})
        # the Intel build passed and one Intel partition got no runner: that partition, and no build is named
        jobs = [job("lint", "success", 9), job("changes", "success", 7), job("rust-build", "cancelled"),
                job("rust-test", "skipped"), job("web", "success", 20), job("rust-build-2", "success", 18),
                job("rust-test-2 (1)", "success", 10), job("rust-test-2 (2)", "cancelled")]
        self.assertEqual(self.judge(jobs, "-2"), {**self.NONE, "test": "true", "parts": "[2]", "any": "true"})

    def test_a_job_that_ran_a_step_is_never_run_again(self):
        # cancelled after its first step (a stale queue entry, a cancelled run): a result, not a missing runner
        for steps in (1, 3):
            self.assertEqual(self.judge(self.green()[:-1] + [job("web", "cancelled", steps)],
                                        annotations={106: [NOT_ACQUIRED]}), self.NONE, steps)
        self.assertEqual(self.judge(self.green()[:-1] + [job("web", "failure", 12)]), self.NONE)

    def test_only_the_not_acquired_annotation_counts(self):
        for msgs in ([], [NOTICE], ["The operation was canceled."], [NOT_ACQUIRED + " (and more)"]):
            self.assertEqual(self.judge(self.green()[:-1] + [job("web", "cancelled")], annotations={106: msgs}),
                             self.NONE, msgs)

    def test_one_real_failure_anywhere_and_nothing_runs_again(self):
        for real in (job("lint", "failure", 5), job("rust-test (1)", "failure", 10), job("changes", "cancelled", 2)):
            jobs = [j for j in self.green() if j["name"] not in (real["name"], "web")] + [real, job("web", "cancelled")]
            self.assertEqual(self.judge(jobs), self.NONE, real["name"])
        # a Linux job that got no runner has no copy: nothing runs again, and `gate` stays red for it
        self.assertEqual(self.judge([job("lint", "cancelled"), job("web", "cancelled")]), self.NONE)
        # the MacBook jobs, `route` and the watchers are not judged (gate passes them with any result)
        jobs = self.green()[:-1] + [job("web", "cancelled"), job("web-mac", "failure", 4), job("watch-web", "failure", 2),
                                    job("route", "cancelled", 1)]
        self.assertEqual(self.judge(jobs), {**self.NONE, "web": "true", "any": "true"})

    def test_a_real_run_where_one_partition_failed_and_one_got_no_runner(self):
        # run 46454093560 as the jobs API lists it (gate had not run yet when a judge would read): `needs` gave rust-test
        # `abandoned` for the matrix, hiding partition 1's failure; only this per-job read sees it, so nothing runs again
        jobs = [job("changes", "success", 9), job("lint", "success", 19), job("rust-build", "success", 17),
                job("web", "success", 20), job("app", "cancelled"), job("rust-test (1)", "failure", 10),
                job("rust-test (2)", "cancelled")]
        self.assertEqual(self.judge(jobs), self.NONE)

    def test_a_judged_job_not_completed_retries_nothing(self):
        # fail closed: a judged job the jobs API does not yet list as completed may still fail, so nothing runs again
        # (`needs` reads `abandoned` for a matrix whose other partition failed: gate cannot see it, only this read can)
        partition = [j for j in self.green() if j["name"] != "rust-test (1)" and j["name"] != "rust-test (2)"]
        jobs = partition + [job("rust-test (1)", None, 4, status="in_progress"), job("rust-test (2)", "cancelled")]
        self.assertEqual(self.judge(jobs), self.NONE)
        for name in ("lint", "changes", "rust-build", "app"):
            for status in ("in_progress", "queued", "waiting"):
                jobs = [j for j in self.green() if j["name"] not in (name, "web")] + [
                    job(name, None, 0, status=status), job("web", "cancelled")]
                self.assertEqual(self.judge(jobs), self.NONE, f"{name} {status}")
        # the second judge: a copy not completed is judged too
        jobs = [job("web", "cancelled"), job("app", "cancelled"), job("web-2", "cancelled"),
                job("app-2", None, 3, status="in_progress")]
        self.assertEqual(self.judge(jobs, "-2"), self.NONE)
        # jobs that are not judged may wait: gate, the next copies, the MacBook jobs and the watchers
        jobs = self.green()[:-1] + [job("web", "cancelled"), job("gate", None, 0, status="queued"),
                                    job("web-2", None, 0, status="waiting"), job("web-mac", None, 0, status="queued"),
                                    job("watch-web", None, 1, status="in_progress")]
        self.assertEqual(self.judge(jobs), {**self.NONE, "web": "true", "any": "true"})
        jobs = [job("web", "cancelled"), job("web-2", "cancelled"), job("gate", None, 0, status="queued"),
                job("web-3", None, 0, status="waiting")]
        self.assertEqual(self.judge(jobs, "-2"), {**self.NONE, "web": "true", "any": "true"})

    def test_a_failed_read_runs_nothing_again(self):
        self.assertEqual(self.judge([], jobs_reply="missing"), self.NONE)
        self.assertEqual(self.judge([], jobs_reply="not json"), self.NONE)
        # the annotation cannot be read: not proven, so not run again
        jobs = self.green()[:-1] + [job("web", "cancelled")]
        self.assertEqual(self.judge(jobs, annotations={106: None}), self.NONE)

    def test_the_reads_name_this_run_attempt(self):
        self.judge(self.green()[:-1] + [job("web", "cancelled")])
        calls = (self.dir / "gh/calls").read_text().splitlines()
        self.assertEqual(calls, ["api repos/o/r/actions/runs/7/attempts/1/jobs?per_page=100",
                                 "api repos/o/r/check-runs/106/annotations"])


if __name__ == "__main__":
    unittest.main()
