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
        self.assertEqual(sorted(out), ["build", "decided_at", "web"])
        self.assertLessEqual(before, int(out["decided_at"]))
        self.assertEqual(self.calls(), [], "no token, no question to the API: the watcher finds an absent MacBook")
        return out["build"], out["web"]

    def test_the_jobs_the_switch_names_are_offered_to_the_macbook(self):
        self.assertEqual(self.route("rust-build web"), ("true", "true"))
        self.assertEqual(self.route("rust-build"), ("true", "false"))
        self.assertEqual(self.route("web"), ("false", "true"))
        self.assertEqual(self.route("web\nrust-build"), ("true", "true"))

    def test_a_word_the_switch_does_not_name_stays_hosted(self):
        # whole words only: no part of a longer word, no glob
        for want in ("off", "", "rust-builds webs", "rust-build-mac", "*", "rust-test app", "rust-build,web"):
            self.assertEqual(self.route(want), ("false", "false"), want)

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


if __name__ == "__main__":
    unittest.main()
