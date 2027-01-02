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
        self.stdout = r.stdout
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
        self.assertEqual(sorted(out), ["decided_at", "rust", "web"])
        self.assertLessEqual(before, int(out["decided_at"]))
        self.assertEqual(self.calls(), [], "no token, no question to the API: the watcher finds an absent MacBook")
        self.said = self.stdout
        return out["rust"], out["web"]

    def test_the_jobs_the_switch_names_are_offered_to_the_macbook(self):
        self.assertEqual(self.route("rust web"), ("true", "true"))
        self.assertEqual(self.route("rust"), ("true", "false"))
        self.assertEqual(self.route("web"), ("false", "true"))
        self.assertEqual(self.route("web\nrust"), ("true", "true"))
        self.assertNotIn("::error::", self.said)

    def test_a_word_the_switch_does_not_name_stays_hosted(self):
        # whole words only: no part of a longer word, no glob
        for want in ("off", "", "rusts webs", "rust-mac", "*", "rust-tests app", "rust,web"):
            self.assertEqual(self.route(want), ("false", "false"), want)

    def test_an_old_word_offers_nothing_of_rust_and_says_so(self):
        # Half of the Rust slot on the MacBook and half on GitHub cannot work: a test binary holds its build machine's
        # paths (queue run 46748721084: the MacBook built, and 894 of 1,828 tests of a hosted partition failed). The
        # old words asked for exactly that, so either one is an error, also beside the new word.
        for want in ("rust-build", "rust-test", "rust-build rust-test", "rust rust-build", "rust-test rust"):
            self.assertEqual(self.route(want), ("false", "false"), want)
            self.assertIn("::error::QUEUE_MAC_JOBS holds the old word rust-", self.said)
            self.assertIn("Nothing of Rust is offered.", self.said)
        # web is its own word
        self.assertEqual(self.route("rust-build web"), ("false", "true"))

    def test_the_route_job_reads_no_secret(self):
        ci = (ROOT / ".github/workflows/ci.yml").read_text()
        self.assertNotIn("secrets.", ci)
        route = ci.split("\n  route:\n", 1)[1].split("\n\n", 1)[0]
        self.assertIn("\n        run: .github/scripts/mac-route.sh\n        env:\n          WANT: ${{ vars.QUEUE_MAC_JOBS }}", route)
        self.assertNotIn("TOKEN", route)


def job(status, conclusion=None, done="success", name="rust-mac"):
    steps = [{"name": "Set up job", "status": "completed", "conclusion": "success"}]
    if done:
        steps.append({"name": "mac-done", "status": "completed", "conclusion": done})
    return {"jobs": [{"name": "lint", "status": "completed", "conclusion": "success", "steps": steps},
                     {"name": name, "status": status, "conclusion": conclusion, "steps": steps}]}


GREEN = job("completed", "success")
# The steps of ci.yml whose failure is a failed test. test_ci_ratchets.py holds the watcher to these names.
NEXTEST = "cargo nextest run (both partitions, on the MacBook)"
WEB_TESTS = ["Run .github/scripts/web-core.sh", "Run scripts/check-cli-docs.sh", "Run scripts/scenario-tests.sh"]


def failed(*steps, name="rust-mac", conclusion="failure", end="success", other="success"):
    """A job that ended after these steps failed, as the jobs API lists it (queue runs 52421533764 and 53278519678)."""
    rows = [("Set up job", other), *((s, "failure") for s in steps), ("mac-done", "skipped"), ("Complete job", end)]
    return {"jobs": [{"name": name, "status": "completed", "conclusion": conclusion,
                      "steps": [{"name": n, "status": "completed", "conclusion": c} for n, c in rows if c]}]}


class Watch(Scripts):
    def watch(self, *replies, age=0, name="rust-mac", pickup="180", cap="1500", **env):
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
        self.assertEqual(self.watch(job("completed", "success", name="web-mac"), name="rust-mac"), "fallback")

    def test_a_failed_test_step_is_red(self):
        for name, steps in (("rust-mac", [NEXTEST]), *(("web-mac", [s]) for s in WEB_TESTS), ("web-mac", WEB_TESTS)):
            self.assertEqual(self.watch(failed(*steps, name=name), name=name), "red", steps)
            self.assertEqual(len(self.calls()), 1, "decided at the first read")
            self.assertIn(f"::error::{name} failed in: {', '.join(steps)}\n", self.stdout)
        self.assertEqual(self.watch(job("queued"), job("in_progress"), failed(NEXTEST)), "red")

    def test_a_failed_test_of_the_other_macbook_job_ends_this_wait_too(self):
        # `gate` fails anyway and waits for both watchers: no wait, and no hosted slot, for a run that is red
        web = failed(WEB_TESTS[0], name="web-mac")["jobs"]
        for status in ("queued", "in_progress"):
            self.assertEqual(self.watch({"jobs": job(status)["jobs"] + web}), "red", status)
        # its other ends say nothing about this job
        other = failed("Set up runner", name="web-mac")["jobs"]
        self.assertEqual(self.watch({"jobs": job("in_progress")["jobs"] + other}, GREEN), "ok")
        # a job that is not the MacBook's never counts
        self.assertEqual(self.watch({"jobs": job("in_progress")["jobs"] + failed(NEXTEST, name="web")["jobs"]}, GREEN), "ok")

    def test_an_end_that_is_not_surely_a_failed_test_falls_back(self):
        for step in ("Set up runner", "Still wanted (picked up within 150 s of the routing decision)", "Stop when this queue entry is gone",
                     "Run cargo nextest archive --workspace", "Run cargo test --workspace --doc", NEXTEST + " 2", "run scripts/check-cli-docs.sh"):
            self.assertEqual(self.watch(failed(step)), "fallback", step)
            self.assertEqual(self.watch(failed(step, NEXTEST)), "fallback", f"{step}: the Mac failed before the tests")
        self.assertEqual(self.watch(failed()), "fallback", "no failed step")
        for conclusion in ("cancelled", "timed_out", "success", None):
            self.assertEqual(self.watch(failed(NEXTEST, conclusion=conclusion)), "fallback", conclusion)
        # the runner went away: the job has no end of its own
        for end in (None, "failure", "cancelled"):
            self.assertEqual(self.watch(failed(NEXTEST, end=end)), "fallback", end)
        no_steps = failed(NEXTEST)
        for steps in (None, [], "x"):
            no_steps["jobs"][0]["steps"] = steps
            self.assertEqual(self.watch(no_steps), "fallback", steps)

    def test_a_job_not_picked_up_in_time_falls_back(self):
        for status in ("queued", "waiting", "pending", "requested"):
            self.assertEqual(self.watch(job(status), age=181), "fallback", status)
            self.assertEqual(len(self.calls()), 1, "decided at the first read")
        # in time: it waits on, and a job that then runs and ends green is ok
        self.assertEqual(self.watch(job("queued"), job("queued"), job("in_progress"), GREEN, age=170), "ok")

    def test_a_job_still_running_past_the_cap_falls_back(self):
        self.assertEqual(self.watch(job("in_progress"), age=1501), "fallback")
        self.assertEqual(self.watch(job("in_progress"), age=1801, name="web-mac", cap="1800"), "fallback")
        self.assertEqual(self.watch(job("in_progress"), GREEN, age=1700, name="rust-mac", cap="1800"), "ok")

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


RUST = "nunchiro-queue-mac-rust"


def mac_job(runner, status="completed", kind="rust"):
    """A MacBook job as the jobs API lists it: `runner` took it ("": nobody has)."""
    return {"name": f"{kind}-mac", "status": status, "conclusion": "success" if status == "completed" else None,
            "labels": ["self-hosted", "macOS", "ARM64", "nunchiro-queue-mac", f"nunchiro-queue-mac-{kind}"], "runner_name": runner}


HOSTED = {"name": "rust-build", "status": "in_progress", "conclusion": None, "labels": ["macos-latest"], "runner_name": "GitHub Actions 7"}


def runs(*open_ids):
    return {"workflow_runs": [{"id": 7, "status": "in_progress"}, {"id": 3, "status": "completed"}]
            + [{"id": i, "status": "in_progress"} for i in open_ids]}


class Idle(Scripts):
    """mac-idle.sh: the Rust slot is offered to the MacBook only when the job lists of this repository's open
    merge-queue runs show its one Rust runner free. Otherwise the whole slot runs on GitHub at once."""

    def free(self, *replies, label=RUST, **extra_env):
        out = self.run_script("mac-idle.sh", label, replies=replies, GH_TOKEN=TOKEN, RUN_ID="7", **extra_env)
        self.assertEqual(list(out), ["free"])
        return out["free"] == "true"

    def test_no_rust_job_running_or_waiting_there_is_free(self):
        self.assertTrue(self.free(runs(), {"jobs": [HOSTED]}))
        self.assertEqual(self.calls(), ["api repos/o/r/actions/runs?event=merge_group&per_page=30",
                                        "api repos/o/r/actions/runs/7/jobs?per_page=100"])
        # earlier Rust jobs that are done, here or in another open run, hold nothing
        self.assertTrue(self.free(runs(8), {"jobs": [HOSTED]}, {"jobs": [mac_job("mb-1"), mac_job("", "completed")]}))
        self.assertEqual(self.calls()[1:], ["api repos/o/r/actions/runs/7/jobs?per_page=100",
                                            "api repos/o/r/actions/runs/8/jobs?per_page=100"])

    def test_one_macbook_rust_job_at_a_time(self):
        # the queue builds up to 3 entries at once (max_entries_to_build 3): the entry whose Rust job the MacBook is
        # running or about to take keeps it, the others run on GitHub at once
        for status in ("in_progress", "queued", "waiting", "pending"):
            first = {"jobs": [HOSTED, mac_job("mb-1" if status == "in_progress" else "", status)]}
            self.assertFalse(self.free(runs(8), {"jobs": [HOSTED]}, first), status)
            self.assertFalse(self.free(runs(8, 9), {"jobs": [HOSTED]}, {"jobs": [HOSTED]}, first), status)
        # entries that decide in the same seconds both see it free; the 180 s rule then sends the second to GitHub
        # (Watch.test_a_job_not_picked_up_in_time_falls_back)

    def test_only_a_runner_that_carries_the_label_counts(self):
        # a web job running on another runner process does not hold the Rust runner
        self.assertTrue(self.free(runs(), {"jobs": [mac_job("mb-web", "in_progress", "web")]}))
        self.assertTrue(self.free(runs(8), {"jobs": [mac_job("mb-1")]}, {"jobs": [mac_job("mb-web", "in_progress", "web")]}))
        # a waiting web job waits for a web runner
        self.assertTrue(self.free(runs(), {"jobs": [mac_job("", "queued", "web")]}))
        # the process that took a Rust job carries the label: while it runs a web job, it is not free
        self.assertFalse(self.free(runs(8), {"jobs": [mac_job("mb-1")]}, {"jobs": [mac_job("mb-1", "in_progress", "web")]}))
        # a hosted runner never counts, whatever it runs
        self.assertTrue(self.free(runs(), {"jobs": [HOSTED, mac_job("GitHub Actions 7")]}))
        # the label asked for is the one read
        self.assertFalse(self.free(runs(), {"jobs": [mac_job("mb-web", "in_progress", "web")]}, label="nunchiro-queue-mac-web"))

    def test_a_failed_read_is_not_free(self):
        for replies in (["ERR"], ["not json"], [runs(), "ERR"], [runs(), "not json"], [runs(), {"message": "Not Found"}],
                        [runs(8), {"jobs": [HOSTED]}, "ERR"], [{"workflow_runs": [{"id": "8; touch x", "status": "queued"}]},
                                                                {"jobs": [HOSTED]}]):
            self.assertFalse(self.free(*replies), replies)
        self.assertFalse(self.free(runs(), {"jobs": [HOSTED]}, label=""))
        self.assertFalse((self.dir / "x").exists() or (ROOT / "x").exists())

    def test_multi_slot_runners_scale_with_queue_mac_rust_slots(self):
        one = {"jobs": [HOSTED, mac_job("mb-1", "in_progress")]}
        two = {"jobs": [HOSTED, mac_job("mb-1", "in_progress"), mac_job("mini-1", "queued")]}
        self.assertTrue(self.free(runs(8), {"jobs": [HOSTED]}, one, QUEUE_MAC_RUST_SLOTS="2"))
        self.assertFalse(self.free(runs(8), {"jobs": [HOSTED]}, two, QUEUE_MAC_RUST_SLOTS="2"))
        # invalid slot values fail closed
        for bad in ("0", "-1", "two", "2; touch x"):
            self.assertFalse(self.free(runs(), {"jobs": [HOSTED]}, QUEUE_MAC_RUST_SLOTS=bad), bad)
        self.assertFalse((self.dir / "x").exists() or (ROOT / "x").exists())

    def test_it_reads_at_most_ten_runs(self):
        # the run's token has 1,000 requests an hour for the whole repository; runs left open by an absent MacBook pile up
        self.free(runs(*range(100, 130)), {"jobs": [HOSTED]})
        self.assertEqual(len(self.calls()), 11)
        self.assertEqual(self.calls()[1], "api repos/o/r/actions/runs/7/jobs?per_page=100", "this run first")


if __name__ == "__main__":
    unittest.main()
