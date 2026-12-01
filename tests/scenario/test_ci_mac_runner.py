"""The two scripts behind the QUEUE_MAC_JOBS switch of ci.yml: .github/scripts/mac-route.sh says which merge-queue jobs
the switch offers to the self-hosted MacBook, .github/scripts/mac-watch.sh says whether the MacBook's job finished green
(`ok`) or the GitHub-hosted job must run (`fallback`): an absent MacBook is found by the watcher's clock, not asked
for. A fake `gh` comes first on PATH: no network, and no waiting (the watcher's interval is 0 here)."""
import json
import os
import shutil
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOKEN = "tok-do-not-print"
ERROR_BODY = "api-error-body-do-not-print"
# Reply n is the file $FAKE_GH/n; after the last one, the last repeats. A reply that starts with ERR is an API error:
# gh prints the error's body and exits 1.
FAKE_GH = f"""#!/bin/sh
n=$(( $(cat "$FAKE_GH/n" 2>/dev/null || echo 0) + 1 ))
echo "$n" > "$FAKE_GH/n"
echo "$*" >> "$FAKE_GH/calls"
while [ "$n" -gt 1 ] && [ ! -e "$FAKE_GH/$n" ]; do n=$((n - 1)); done
if head -c 3 "$FAKE_GH/$n" | grep -q ERR; then echo {ERROR_BODY}; echo {ERROR_BODY} >&2; exit 1; fi
cat "$FAKE_GH/$n"
"""


class Scripts(unittest.TestCase):
    def setUp(self):
        self.dir = Path(tempfile.mkdtemp(prefix="ci-mac-"))
        self.addCleanup(shutil.rmtree, self.dir)
        (self.dir / "bin").mkdir()
        (self.dir / "bin/gh").write_text(FAKE_GH)
        (self.dir / "bin/gh").chmod(0o755)
        self.out = self.dir / "output"

    def run_script(self, name, *args, replies=(), **env):
        """One run with fresh replies and a fresh call log."""
        fake = self.dir / "gh"
        shutil.rmtree(fake, ignore_errors=True)
        fake.mkdir()
        for i, reply in enumerate(replies, 1):
            (fake / str(i)).write_text(reply if isinstance(reply, str) else json.dumps(reply))
        self.out.write_text("")
        r = subprocess.run([str(ROOT / ".github/scripts" / name), *args], capture_output=True, text=True, timeout=60,
                           env={"PATH": f"{self.dir / 'bin'}{os.pathsep}{os.environ['PATH']}", "FAKE_GH": str(fake),
                                "GITHUB_OUTPUT": str(self.out), "REPO": "o/r", **env})
        self.assertEqual(r.returncode, 0, r.stderr)
        for secret in (TOKEN, ERROR_BODY):
            self.assertNotIn(secret, r.stdout + r.stderr)
        return dict(l.split("=", 1) for l in self.out.read_text().splitlines())

    def calls(self):
        f = self.dir / "gh/calls"
        return f.read_text().splitlines() if f.exists() else []


class Route(Scripts):
    def route(self, want):
        before = int(time.time())
        out = self.run_script("mac-route.sh", WANT=want)
        self.assertEqual(sorted(out), ["build", "decided_at", "test", "web"])
        self.assertLessEqual(before, int(out["decided_at"]))
        self.assertEqual(self.calls(), [], "no token, no question to the API: the watcher finds an absent MacBook")
        return out["build"], out["web"], out["test"]

    def test_the_jobs_the_switch_names_are_offered_to_the_macbook(self):
        self.assertEqual(self.route("web"), ("false", "true", "false"))
        # the build and the tests only together (`watch-idle` then asks whether a runner is idle for the tests)
        self.assertEqual(self.route("rust-build rust-test"), ("true", "false", "true"))
        self.assertEqual(self.route("rust-test\nweb\nrust-build"), ("true", "true", "true"))

    def test_the_build_and_the_tests_go_to_the_macbook_only_together(self):
        # A test binary holds its build machine's paths (queue run 46748721084: the MacBook built, and every test of
        # agent_grants.rs failed on the hosted runners with NotFound). So a MacBook build that only hosted jobs could
        # test is not offered, nor MacBook tests that would have no archive of their own machine to run.
        self.assertEqual(self.route("rust-build"), ("false", "false", "false"))
        self.assertEqual(self.route("rust-test"), ("false", "false", "false"))
        self.assertEqual(self.route("rust-build web"), ("false", "true", "false"))
        self.assertEqual(self.route("web rust-test"), ("false", "true", "false"))
        self.assertEqual(self.route("rust-build rust-tests"), ("false", "false", "false"))

    def test_a_word_the_switch_does_not_name_stays_hosted(self):
        # whole words only: no part of a longer word, no glob
        for want in ("off", "", "rust-builds webs", "rust-build-mac", "*", "rust-tests app", "rust-build,web", "rust-test-mac",
                     "rust-test=2"):
            self.assertEqual(self.route(want), ("false", "false", "false"), want)

    def test_the_route_job_reads_no_secret(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertNotIn("secrets.", ci)
        route = ci.split("\n  route:\n", 1)[1].split("\n\n", 1)[0]
        self.assertIn("\n        run: .github/scripts/mac-route.sh\n        env:\n          WANT: ${{ vars.QUEUE_MAC_JOBS }}", route)
        self.assertNotIn("TOKEN", route)


def job(status, conclusion=None, done="success", name="rust-build-mac"):
    steps = [{"name": "Set up job", "status": "completed", "conclusion": "success"}]
    if done:
        steps.append({"name": "mac-done", "status": "completed", "conclusion": done})
    return {"jobs": [{"name": "lint", "status": "completed", "conclusion": "success", "steps": steps},
                     {"name": name, "status": status, "conclusion": conclusion, "steps": steps}]}


GREEN = job("completed", "success")


class Watch(Scripts):
    def watch(self, *replies, age=0, name="rust-build-mac", pickup="180", cap="1500", **env):
        env.setdefault("DECIDED_AT", str(int(time.time()) - age))
        out = self.run_script("mac-watch.sh", name, pickup, cap, replies=replies, GH_TOKEN=TOKEN, RUN_ID="7", ATTEMPT="2",
                              MAC_WATCH_INTERVAL="0", **env)
        self.assertEqual(self.out.read_text().count("result="), 1, "one result line, always")
        return out["result"]

    def test_a_green_job_whose_last_step_passed_is_ok(self):
        self.assertEqual(self.watch(GREEN), "ok")
        self.assertEqual(self.calls(), ["api repos/o/r/actions/runs/7/attempts/2/jobs?per_page=100"])
        # waiting, then running past the pick-up time, then green
        self.assertEqual(self.watch(job("queued"), job("in_progress"), GREEN), "ok")
        self.assertEqual(self.watch(job("in_progress"), GREEN, age=600), "ok")

    def test_a_job_that_ended_any_other_way_falls_back(self):
        for conclusion in ("failure", "cancelled", "timed_out", "skipped", None):
            self.assertEqual(self.watch(job("completed", conclusion, done=None)), "fallback", conclusion)
        # green by the API's word, but its last step did not pass (continue-on-error may colour a failed job green)
        for done in (None, "skipped", "failure"):
            self.assertEqual(self.watch(job("completed", "success", done=done)), "fallback", done)
        # another job's green is not this job's
        self.assertEqual(self.watch(job("completed", "success", name="web-mac"), name="rust-build-mac"), "fallback")

    def test_a_job_not_picked_up_in_time_falls_back(self):
        for status in ("queued", "waiting", "pending", "requested"):
            self.assertEqual(self.watch(job(status), age=181), "fallback", status)
            self.assertEqual(len(self.calls()), 1, "decided at the first read")
        # in time: it waits on, and a job that then runs and ends green is ok
        self.assertEqual(self.watch(job("queued"), job("queued"), job("in_progress"), GREEN, age=170), "ok")

    def test_a_job_still_running_past_the_cap_falls_back(self):
        self.assertEqual(self.watch(job("in_progress"), age=1501), "fallback")
        self.assertEqual(self.watch(job("in_progress"), age=1801, name="web-mac", cap="1800"), "fallback")
        self.assertEqual(self.watch(job("in_progress"), GREEN, age=1700, name="rust-build-mac", cap="1800"), "ok")

    def test_five_failed_reads_in_a_row_fall_back(self):
        self.assertEqual(self.watch("ERR"), "fallback")
        self.assertEqual(len(self.calls()), 5)
        for reply in ("not json", {"jobs": []}, job("in_progress", name="web-mac")):  # unreadable, or the job not listed
            self.assertEqual(self.watch(reply), "fallback")
        # in a row: a good read between them starts the count again
        self.assertEqual(self.watch("ERR", "ERR", "ERR", "ERR", job("in_progress"), "ERR", "ERR", "ERR", "ERR", GREEN), "ok")
        self.assertEqual(len(self.calls()), 10)

    def test_it_reads_once_a_minute(self):
        # the default token's 1,000 requests an hour are the whole repository's
        self.assertIn('\n    sleep "${MAC_WATCH_INTERVAL:-60}"\n', (ROOT / ".github/scripts/mac-watch.sh").read_text())

    def test_no_decision_time_falls_back(self):
        # the deadlines count from it, and it goes into shell arithmetic: digits only
        for decided in ("", "soon", "1; touch x", "a[$(touch x)]"):
            self.assertEqual(self.watch(GREEN, DECIDED_AT=decided), "fallback", decided)
            self.assertEqual(self.calls(), [])

    def test_the_hosted_build_ending_first_ends_the_wait_for_the_macbook_s(self):
        def both(mac, hosted, conclusion=None):
            reply = job(mac, "success" if mac == "completed" else None)
            reply["jobs"].append({"name": "rust-build", "status": hosted, "conclusion": conclusion, "steps": []})
            return reply
        # the hosted tests wait for this watcher: never longer than for their own build
        for conclusion in ("success", "failure", "cancelled"):
            for mac in ("in_progress", "queued"):
                self.assertEqual(self.watch(both(mac, "completed", conclusion), GREEN, RIVAL="rust-build"), "fallback", mac)
                self.assertEqual(len(self.calls()), 1, "at the first read that shows it")
        # still building on both: it waits on; the MacBook's green counts even when the hosted build is done as well
        self.assertEqual(self.watch(both("in_progress", "in_progress"), both("in_progress", "queued"), GREEN, RIVAL="rust-build"), "ok")
        self.assertEqual(self.watch(both("completed", "completed", "success"), RIVAL="rust-build"), "ok")
        # only the job named as the rival, and only when one is named (the web and test watchers name none)
        self.assertEqual(self.watch(both("in_progress", "completed", "success"), GREEN), "ok")
        self.assertEqual(self.watch(both("in_progress", "completed", "success"), GREEN, RIVAL="web"), "ok")

    def partition(self, n, *replies, age=0):
        """The watcher of test partition n: its result under the output name p<n>, and nothing under another name."""
        out = self.run_script("mac-watch.sh", f"rust-test-{n}-mac", "180", "900", f"p{n}", replies=replies, GH_TOKEN=TOKEN,
                              RUN_ID="7", ATTEMPT="1", MAC_WATCH_INTERVAL="0", DECIDED_AT=str(int(time.time()) - age))
        self.assertEqual(list(out), [f"p{n}"])
        return out[f"p{n}"]

    def test_a_test_partition_has_its_own_job_name_and_output_name(self):
        # a matrix job's legs share the job's outputs: each leg writes only its own name
        self.assertEqual(self.partition(1, job("completed", "success", name="rust-test-1-mac")), "ok")
        self.assertEqual(self.partition(2, job("in_progress", name="rust-test-2-mac"),
                                        job("completed", "success", name="rust-test-2-mac")), "ok")
        # the other partition's green is not this one's
        self.assertEqual(self.partition(2, job("completed", "success", name="rust-test-1-mac")), "fallback")
        # the 180 s rule: a partition still waiting for a MacBook runner then goes to macos-latest; one running stays
        self.assertEqual(self.partition(1, job("queued", name="rust-test-1-mac"), age=181), "fallback")
        self.assertEqual(self.partition(1, job("in_progress", name="rust-test-1-mac"),
                                        job("completed", "success", name="rust-test-1-mac"), age=181), "ok")
        # a real test failure, a lost runner or the cap (15 minutes): the same partition then runs on macos-latest in full
        for conclusion in ("failure", "cancelled", "timed_out"):
            self.assertEqual(self.partition(1, job("completed", conclusion, done=None, name="rust-test-1-mac")), "fallback")
        self.assertEqual(self.partition(1, job("in_progress", name="rust-test-1-mac"), age=901), "fallback")


NOW = int(time.time())
MAC_LABELS = ["self-hosted", "macOS", "ARM64", "nunchiro-queue-mac"]


def stamp(ago):
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(NOW - ago))


def mac_job(runner, status="completed", started=600, kind="build", created=None):
    """A MacBook job as the jobs API lists it: `runner` took it `started` seconds ago ("" and None: nobody has)."""
    return {"name": f"x-{kind}-mac", "status": status, "conclusion": "success" if status == "completed" else None,
            "labels": MAC_LABELS + [f"nunchiro-queue-mac-{kind}"], "runner_name": runner,
            "created_at": stamp(created if created is not None else (started or 0) + 5),
            "started_at": stamp(started) if started is not None else None}


HOSTED = {"name": "rust-build", "status": "completed", "conclusion": "success", "labels": ["macos-latest"],
          "runner_name": "GitHub Actions 7", "created_at": stamp(900), "started_at": stamp(890)}


def runs(*open_ids):
    return {"workflow_runs": [{"id": 7, "status": "in_progress"}, {"id": 3, "status": "completed"}]
            + [{"id": i, "status": "in_progress"} for i in open_ids]}


class Idle(Scripts):
    """mac-idle.sh: how many test partitions go to the MacBook. A runner counts as idle when the job lists of this
    repository's open merge-queue runs show that it took a MacBook job in the last 30 minutes, is running none now, and
    no MacBook job offered in the last 180 s is still waiting for a runner."""

    def idle(self, *replies):
        out = self.run_script("mac-idle.sh", replies=replies, GH_TOKEN=TOKEN, RUN_ID="7")
        self.assertEqual(sorted(out), ["any", "decided_at", "hosted", "mac"])
        self.assertLessEqual(NOW, int(out["decided_at"]))
        # the two lists are always the two partitions, each once
        self.assertEqual(sorted(json.loads(out["mac"]) + json.loads(out["hosted"])), [1, 2])
        self.assertEqual(out["any"], "true" if json.loads(out["mac"]) else "false")
        return out["mac"], out["hosted"]

    NONE, ONE, BOTH = ("[]", "[1,2]"), ("[1]", "[2]"), ("[1,2]", "[]")

    def test_no_idle_runner_keeps_both_partitions_on_github(self):
        # the MacBook has shown itself in no open run (away, or the switch names only rust-test): nothing waits for it
        self.assertEqual(self.idle(runs(), {"jobs": [HOSTED]}), self.NONE)
        # a hosted runner's name is not a MacBook runner
        self.assertEqual(self.idle(runs(), {"jobs": [HOSTED, {**HOSTED, "status": "in_progress"}]}), self.NONE)
        # its one runner is running a job, of this run or of another open run
        self.assertEqual(self.idle(runs(), {"jobs": [mac_job("mb-1", "in_progress", 300, "web")]}), self.NONE)
        self.assertEqual(self.idle(runs(8), {"jobs": [mac_job("mb-1")]}, {"jobs": [mac_job("mb-1", "in_progress", 20)]}), self.NONE)
        # it took its last job more than 30 minutes ago: it may be away by now
        self.assertEqual(self.idle(runs(), {"jobs": [mac_job("mb-1", started=1900)]}), self.NONE)
        # a job nobody took proves no runner
        self.assertEqual(self.idle(runs(), {"jobs": [mac_job("", "queued", None, created=900), mac_job(None, started=None)]}),
                         self.NONE)

    def test_one_idle_runner_takes_the_first_partition(self):
        # this run's build ran on the MacBook and is done: its runner is free
        self.assertEqual(self.idle(runs(), {"jobs": [HOSTED, mac_job("mb-1")]}), self.ONE)
        self.assertEqual(self.calls(), ["api repos/o/r/actions/runs?event=merge_group&per_page=30",
                                        "api repos/o/r/actions/runs/7/jobs?per_page=100"])
        # two runner processes, one busy in another run
        self.assertEqual(self.idle(runs(8), {"jobs": [mac_job("mb-1"), mac_job("mb-2", kind="web")]},
                                   {"jobs": [mac_job("mb-2", "in_progress", 60, "test")]}), self.ONE)
        self.assertEqual(self.calls()[1:], ["api repos/o/r/actions/runs/7/jobs?per_page=100",
                                            "api repos/o/r/actions/runs/8/jobs?per_page=100"])
        # a job offered long ago that nobody took (its watcher gave it up at 180 s) holds no runner
        self.assertEqual(self.idle(runs(), {"jobs": [mac_job("mb-1"), mac_job("", "queued", None, "web", created=400)]}), self.ONE)

    def test_two_idle_runners_take_both_partitions(self):
        self.assertEqual(self.idle(runs(), {"jobs": [mac_job("mb-1"), mac_job("mb-2", kind="web")]}), self.BOTH)
        self.assertEqual(self.idle(runs(8), {"jobs": [mac_job("mb-1")]}, {"jobs": [mac_job("mb-2", started=1700)]}), self.BOTH)
        # three: still the two partitions
        self.assertEqual(self.idle(runs(), {"jobs": [mac_job("mb-1"), mac_job("mb-2"), mac_job("mb-3")]}), self.BOTH)

    def test_a_job_just_offered_to_the_macbook_takes_an_idle_runner_first(self):
        fresh = mac_job("", "queued", None, "build", created=60)
        self.assertEqual(self.idle(runs(8), {"jobs": [mac_job("mb-1")]}, {"jobs": [fresh]}), self.NONE)
        self.assertEqual(self.idle(runs(8), {"jobs": [mac_job("mb-1"), mac_job("mb-2")]}, {"jobs": [fresh]}), self.ONE)
        # a waiting job whose age cannot be read counts as just offered
        self.assertEqual(self.idle(runs(8), {"jobs": [mac_job("mb-1")]}, {"jobs": [{**fresh, "created_at": None}]}), self.NONE)

    def test_a_failed_read_keeps_both_partitions_on_github(self):
        for replies in (["ERR"], ["not json"], [runs(), "ERR"], [runs(), "not json"], [runs(), {"message": "Not Found"}],
                        [runs(8), {"jobs": [mac_job("mb-1")]}, "ERR"], [{"workflow_runs": [{"id": "8; touch x", "status": "queued"}]},
                                                                         {"jobs": [mac_job("mb-1")]}]):
            self.assertEqual(self.idle(*replies), self.NONE, replies)
        self.assertFalse((self.dir / "x").exists() or (ROOT / "x").exists())

    def test_it_reads_at_most_ten_runs(self):
        # the run's token has 1,000 requests an hour for the whole repository; runs left open by an absent MacBook pile up
        self.idle(runs(*range(100, 130)), {"jobs": [mac_job("mb-1")]})
        self.assertEqual(len(self.calls()), 11)
        self.assertEqual(self.calls()[1], "api repos/o/r/actions/runs/7/jobs?per_page=100", "this run first")


if __name__ == "__main__":
    unittest.main()
