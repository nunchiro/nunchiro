"""scripts/web-test-homes.sh on throwaway homes under this checkout's .scratch/: a core that answers is asked to stop
through its own home; where none answers the holders' sockets go, in the home and in the holders' other place for a
long home path (/tmp/nunchiro-<uid>/<12 hex of the home's sha256>-*.sock); another home's socket there stays; a line
that is not a folder under .scratch/ (another path, a `..`, a link out of it) is never touched; `watch` does the same
once its process is gone and removes the list."""
import hashlib
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import unittest

ROOT = os.path.realpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
SCRIPT = os.path.join(ROOT, "scripts", "web-test-homes.sh")
TMP = "/tmp/nunchiro-%d" % os.getuid()


def sock(path):
    """A bound unix socket at `path` (bound by its name from its folder: a long checkout path passes sun_path)."""
    s = socket.socket(socket.AF_UNIX)
    here = os.getcwd()
    os.chdir(os.path.dirname(path))
    try:
        s.bind(os.path.basename(path))
    finally:
        os.chdir(here)
    return s


def other_place(home, name):
    return os.path.join(TMP, "%s-%s.sock" % (hashlib.sha256(home.encode()).hexdigest()[:12], name))


class WebTestHomes(unittest.TestCase):
    def setUp(self):
        os.makedirs(os.path.join(ROOT, ".scratch"), exist_ok=True)
        self.dir = tempfile.mkdtemp(prefix="wth-", dir=os.path.join(ROOT, ".scratch"))
        self.addCleanup(shutil.rmtree, self.dir, True)
        self.outside = tempfile.mkdtemp(prefix="wth-outside-")
        self.addCleanup(shutil.rmtree, self.outside, True)
        self.open = []
        self.addCleanup(lambda: [s.close() for s in self.open])
        if not os.path.isdir(TMP):
            os.mkdir(TMP, 0o700)  # as the holder makes it
        self.list = os.path.join(self.dir, "list")
        self.calls = os.path.join(self.dir, "calls")
        # Stands in for the nunchiro binary: notes the home it was run on; "stops" the one named `answers`.
        self.bin = os.path.join(self.dir, "bin")
        with open(self.bin, "w") as f:
            f.write('#!/bin/sh\necho "$NUNCHIRO_HOME $*" >> "%s"\ncase $NUNCHIRO_HOME in */answers) exit 0;; esac\nexit 1\n'
                    % self.calls)
        os.chmod(self.bin, 0o700)

    def home(self, name, at=None, core=False, holder=False):
        home = os.path.join(at or self.dir, name)
        os.makedirs(os.path.join(home, "holders"))
        if core:
            self.open.append(sock(os.path.join(home, "core.sock")))
        if holder:
            self.open.append(sock(os.path.join(home, "holders", "aaaaaaaaaaaa.sock")))
        return home

    def away(self, home, name="aaaaaaaaaaaa"):
        path = other_place(home, name)
        self.open.append(sock(path))
        self.addCleanup(lambda: os.path.lexists(path) and os.remove(path))
        return path

    def run_script(self, mode, homes, *more):
        with open(self.list, "w") as f:
            f.write("".join(h + "\n" for h in homes))
        return subprocess.run(["sh", SCRIPT, mode, self.list, self.bin, *more], capture_output=True, text=True, timeout=60)

    def called(self):
        if not os.path.exists(self.calls):
            return []
        with open(self.calls) as f:
            return f.read().split("\n")[:-1]

    def test_a_core_that_answers_is_stopped_through_its_home_and_its_holders_are_left_to_it(self):
        home = self.home("answers", core=True, holder=True)
        p = self.run_script("sweep", [home])
        self.assertEqual((p.returncode, p.stdout), (0, "a core on %s\n" % home), p.stderr)
        self.assertEqual(self.called(), ["%s serve stop" % home])
        self.assertTrue(os.path.exists(os.path.join(home, "holders", "aaaaaaaaaaaa.sock")))

    def test_with_no_core_the_holders_sockets_go_in_the_home_and_in_the_other_place(self):
        dead = self.home("dead", core=True, holder=True)  # its core.sock is there, nothing "stops"
        far = self.home("far")
        away, theirs = self.away(far), self.away("/some/other/home")
        gone = os.path.join(self.dir, "removed")  # its fixture removed it; its holders' sockets lie in the other place
        late = self.away(gone)
        p = self.run_script("sweep", [dead, far, gone])
        self.assertEqual(p.stdout.split("\n")[:-1], ["session holders of %s" % h for h in (dead, far, gone)], p.stderr)
        self.assertEqual(self.called(), ["%s serve stop" % dead])
        self.assertFalse(os.path.exists(os.path.join(dead, "holders", "aaaaaaaaaaaa.sock")))
        self.assertEqual([os.path.exists(x) for x in (away, late, theirs)], [False, False, True])

    def test_a_home_that_is_clean_prints_nothing(self):
        p = self.run_script("sweep", [self.home("clean"), os.path.join(self.dir, "never-made")])
        self.assertEqual((p.returncode, p.stdout, self.called()), (0, "", []), p.stderr)

    def test_a_line_outside_scratch_is_never_touched(self):
        out = self.home("answers", at=self.outside, core=True, holder=True)
        link = os.path.join(self.dir, "link")
        os.symlink(out, link)
        inner = self.home("inner")
        os.symlink(os.path.join(out, "holders"), os.path.join(inner, "holders2"))
        os.rmdir(os.path.join(inner, "holders"))
        os.rename(os.path.join(inner, "holders2"), os.path.join(inner, "holders"))
        dots = os.path.join(self.dir, "..", "..", os.path.relpath(out, ROOT))
        for line in (out, link, link + "/", dots, inner, "", "relative/home"):
            p = self.run_script("sweep", [line])
            self.assertEqual((p.returncode, p.stdout, self.called()), (0, "", []), (line, p.stderr))
            self.assertTrue(os.path.exists(os.path.join(out, "holders", "aaaaaaaaaaaa.sock")), line)

    def test_a_list_outside_scratch_is_refused(self):
        other = os.path.join(self.outside, "list")
        with open(other, "w") as f:
            f.write(self.home("answers", core=True) + "\n")
        p = subprocess.run(["sh", SCRIPT, "sweep", other, self.bin], capture_output=True, text=True, timeout=60)
        self.assertEqual((p.returncode, p.stdout, self.called()), (2, "", []), p.stderr)

    def test_watch_sweeps_once_its_process_is_gone_and_removes_the_list(self):
        dead = self.home("dead", holder=True)
        runner = subprocess.Popen([sys.executable, "-I", "-c", "import time; time.sleep(600)"])
        self.addCleanup(runner.kill)
        with open(self.list, "w") as f:
            f.write(dead + "\n")
        watch = subprocess.Popen(["sh", SCRIPT, "watch", self.list, self.bin, str(runner.pid)], stdout=subprocess.DEVNULL)
        self.addCleanup(watch.kill)
        with self.assertRaises(subprocess.TimeoutExpired):
            watch.wait(2.5)  # the process lives: nothing is swept
        self.assertTrue(os.path.exists(os.path.join(dead, "holders", "aaaaaaaaaaaa.sock")))
        runner.kill()
        runner.wait()
        self.assertEqual(watch.wait(30), 0)
        self.assertFalse(os.path.exists(os.path.join(dead, "holders", "aaaaaaaaaaaa.sock")))
        self.assertFalse(os.path.exists(self.list))

    def test_watch_does_nothing_when_the_run_removed_its_list(self):
        dead = self.home("dead", holder=True)
        gone = subprocess.Popen(["true"])
        gone.wait()
        p = subprocess.run(["sh", SCRIPT, "watch", self.list, self.bin, str(gone.pid)], capture_output=True, text=True, timeout=60)
        self.assertEqual((p.returncode, self.called()), (0, []), p.stderr)
        self.assertTrue(os.path.exists(os.path.join(dead, "holders", "aaaaaaaaaaaa.sock")))


if __name__ == "__main__":
    unittest.main()
