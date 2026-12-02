"""Part p26 MD1: scripts/test.sh runs a check outside the session's process tree. No network, no cargo: a fake
command stands in."""
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
TEST_SH = os.path.join(ROOT, "scripts", "test.sh")
SESSION = dict(NUNCHIRO_SESSION="s-1", NUNCHIRO_TOKEN="t-1", NUNCHIRO_ARTIFACTS="/nowhere", NUNCHIRO_HOME="/owner-home")
# What the command reports: the session variables it still sees, and its parent's parent (1: launchd).
PROBE = 'echo "session=${NUNCHIRO_SESSION:-none} token=${NUNCHIRO_TOKEN:-none} art=${NUNCHIRO_ARTIFACTS:-none} home=${NUNCHIRO_HOME:-none} keep=${KEEP:-none}"; echo "grandparent=$(ps -o ppid= -p $PPID | tr -d " ")"'


def env(**extra):
    e = {k: v for k, v in os.environ.items() if not k.startswith(("NUNCHIRO_", "GATE_"))}
    e.update(extra)
    return e


class TestSh(unittest.TestCase):
    def test_drops_the_session_and_leaves_its_process_tree(self):
        p = subprocess.run(["sh", TEST_SH, "sh", "-c", PROBE + "; exit 3"], env=env(KEEP="yes", **SESSION),
                           capture_output=True, text=True, timeout=30)
        self.assertEqual(p.returncode, 3, p.stdout + p.stderr)
        self.assertIn("session=none token=none art=none home=none keep=yes", p.stdout)
        self.assertIn("grandparent=1\n", p.stdout)
        p = subprocess.run(["sh", TEST_SH, "sh", "-c", "echo out; echo err >&2"], env=env(), capture_output=True, text=True, timeout=30)
        self.assertEqual((p.stdout, p.stderr), ("out\n", "err\n"))

    def test_a_missing_command_is_127_and_no_command_is_usage(self):
        p = subprocess.run(["sh", TEST_SH, "no-such-command-1130"], env=env(), capture_output=True, text=True, timeout=30)
        self.assertEqual(p.returncode, 127)
        self.assertIn("no-such-command-1130", p.stderr)
        self.assertEqual(subprocess.run(["sh", TEST_SH], env=env(), capture_output=True).returncode, 2)

    def assert_gone(self, pid, why):
        # A zombie may wait a moment for launchd to reap it, hence the short poll.
        for _ in range(30):
            try:
                os.kill(pid, 0)
            except ProcessLookupError:
                return
            time.sleep(0.1)
        os.kill(pid, signal.SIGKILL)  # only our own probe
        self.fail(f"{pid} still ran {why}")

    def cancel(self, script, sig=signal.SIGTERM):
        p = subprocess.Popen(["sh", TEST_SH, "sh", "-c", script], env=env(), stdout=subprocess.PIPE, text=True)
        child = int(p.stdout.readline())
        os.kill(p.pid, sig)
        rc = p.wait(timeout=20)
        p.stdout.close()
        return rc, child

    def test_term_stops_its_own_command(self):
        rc, child = self.cancel("echo $$; exec sleep 60")
        self.assertEqual(rc, 128 + signal.SIGTERM)
        self.assert_gone(child, "after test.sh got TERM")

    def test_a_command_that_ignores_term_is_killed_before_test_sh_returns(self):
        t0 = time.monotonic()
        rc, child = self.cancel("trap '' TERM; echo $$; exec sleep 60")
        self.assertEqual(rc, 128 + signal.SIGTERM)
        self.assertGreaterEqual(time.monotonic() - t0, 4)  # it got the grace time, then KILL
        self.assert_gone(child, "after test.sh returned from TERM")

    def test_kill_of_test_sh_still_stops_the_command(self):
        rc, child = self.cancel("echo $$; exec sleep 60", signal.SIGKILL)
        self.assertEqual(rc, -signal.SIGKILL)
        self.assert_gone(child, "after test.sh was killed")

    def test_the_real_exit_counts_not_the_end_of_output(self):
        with tempfile.TemporaryDirectory() as d:
            pids = os.path.join(d, "pids")
            # A background child keeps the output open; the command closes its own and runs on.
            script = 'sleep 60 & echo "$$ $!" > "$1"; exec >&- 2>&-; sleep 2; exit 5'
            t0 = time.monotonic()
            p = subprocess.run(["sh", TEST_SH, "sh", "-c", script, "sh", pids], env=env(), capture_output=True, text=True,
                               timeout=30)
            self.assertEqual(p.returncode, 5, p.stderr)
            self.assertGreaterEqual(time.monotonic() - t0, 2)
            with open(pids) as f:
                for pid in map(int, f.read().split()):
                    self.assert_gone(pid, "after test.sh returned")

    # A process that leaves the command's group and session, as a core started detached does: it notes its PID in "$1"
    # and sleeps. The interpreter is "$2": on macOS `ps` shows the environment of such a program, not of /bin/sh.
    ESCAPEE = '"$2" -I -c "$3" "$1" & while [ ! -s "$1" ]; do sleep 0.1; done; '
    SLEEPER = 'import os, sys, time\nos.setsid()\nopen(sys.argv[1], "w").write(str(os.getpid()))\ntime.sleep(120)\n'

    def test_what_left_the_group_is_named_stopped_and_fails_the_run(self):
        with tempfile.TemporaryDirectory() as d:
            pid_file = os.path.join(d, "pid")
            p = subprocess.run(["sh", TEST_SH, "sh", "-c", self.ESCAPEE + "exit 0", "sh", pid_file, sys.executable, self.SLEEPER],
                               env=env(), capture_output=True, text=True, timeout=60)
            with open(pid_file) as f:
                pid = int(f.read())
            self.assertIn("test.sh: this run left behind (stopped now):\n  %d " % pid, p.stderr)
            self.assertEqual(p.returncode, 1, p.stderr)
            self.assert_gone(pid, "after test.sh returned")
            # The command's own failure keeps its exit code.
            p = subprocess.run(["sh", TEST_SH, "sh", "-c", self.ESCAPEE + "exit 7", "sh", pid_file + "2", sys.executable, self.SLEEPER],
                               env=env(), capture_output=True, text=True, timeout=60)
            self.assertEqual(p.returncode, 7, p.stderr)
            self.assertIn("this run left behind", p.stderr)
            # One whose test home is already removed was ending on its own (a holder after its test): stopped, not named.
            p = subprocess.run(["sh", TEST_SH, "sh", "-c", 'export NUNCHIRO_HOME="$4"; ' + self.ESCAPEE + "exit 0", "sh",
                                pid_file + "3", sys.executable, self.SLEEPER, os.path.join(d, "removed-home")],
                               env=env(), capture_output=True, text=True, timeout=60)
            self.assertEqual((p.returncode, p.stderr), (0, ""))
            with open(pid_file + "3") as f:
                self.assert_gone(int(f.read()), "after test.sh returned")

    def test_kill_of_test_sh_still_stops_what_left_the_group(self):
        with tempfile.TemporaryDirectory() as d:
            pid_file = os.path.join(d, "pid")
            p = subprocess.Popen(["sh", TEST_SH, "sh", "-c", self.ESCAPEE + "echo ready; exec sleep 60", "sh", pid_file,
                                  sys.executable, self.SLEEPER], env=env(), stdout=subprocess.PIPE, text=True)
            self.assertEqual(p.stdout.readline(), "ready\n")
            os.kill(p.pid, signal.SIGKILL)
            p.wait(timeout=20)
            p.stdout.close()
            with open(pid_file) as f:
                pid = int(f.read())
            for _ in range(100):  # the waiter gives the command its grace first
                try:
                    os.kill(pid, 0)
                except ProcessLookupError:
                    return
                time.sleep(0.1)
            os.kill(pid, signal.SIGKILL)  # only our own probe
            self.fail(f"{pid} still ran 10 s after test.sh was killed")


if __name__ == "__main__":
    unittest.main()
