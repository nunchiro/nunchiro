"""scripts/pre-pr.sh checks the licence notices only when an input of them changed. All it calls is a stub."""
import os
import shutil
import subprocess
import tempfile
import unittest

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
STUBS = {
    "scripts/check-messages.sh": "exit 0\n",
    # Old notices.
    "scripts/gen-notices.sh": 'echo "gen-notices $*" >> ran\nexit 1\n',
    "scripts/test.sh": 'echo "tests" >> ran\n',
    "crates/c/src/wire.rs": "#[derive(JsonSchema)]\n",
    "crates/c/src/other.rs": "",
    "scripts/changed-tests.py": 'print("nextest: none")\n',
    ".github/scripts/web-core.sh": "exit 0\n",
    ".github/scripts/ratchets.py": "",
    "Cargo.lock": "old\n",
    "README.md": "old\n",
    ".gitignore": "/ran\n/.bin/\n",
}


def git(d, *a):
    subprocess.run(["git", "-C", d, "-c", "user.name=t", "-c", "user.email=t@t", *a], check=True, capture_output=True)


class PrePrNotices(unittest.TestCase):
    def run_with(self, changed, *mode):
        os.makedirs(os.path.join(ROOT, ".scratch"), exist_ok=True)
        d = tempfile.mkdtemp(dir=os.path.join(ROOT, ".scratch"), prefix="prepr-")
        self.addCleanup(shutil.rmtree, d, True)
        for p, text in STUBS.items():
            os.makedirs(os.path.dirname(os.path.join(d, p)), exist_ok=True)
            with open(os.path.join(d, p), "w") as f:
                f.write(text)
        for s in ("pre-pr.sh", "check-app.sh"):
            shutil.copy(os.path.join(ROOT, "scripts", s), os.path.join(d, "scripts", s))
        os.makedirs(os.path.join(d, ".bin"))
        for tool in ("cargo", "pnpm"):
            with open(os.path.join(d, ".bin", tool), "w") as f:
                f.write("#!/bin/sh\nexit 0\n")
            os.chmod(os.path.join(d, ".bin", tool), 0o755)
        git(d, "init", "-q", "-b", "main")
        git(d, "add", "-A")
        git(d, "commit", "-qm", "base")
        git(d, "branch", "base")
        with open(os.path.join(d, changed), "w") as f:
            f.write("new\n")
        git(d, "commit", "-qam", "change")
        env = {**os.environ, "PATH": f"{d}/.bin:{os.environ['PATH']}"}
        p = subprocess.run(["sh", "scripts/pre-pr.sh", *mode, "base"], cwd=d, capture_output=True, text=True, env=env, timeout=60)
        ran = os.path.join(d, "ran")
        if not os.path.exists(ran):
            return p, ""
        with open(ran) as f:
            return p, f.read()

    def test_a_changed_lock_file_with_old_notices_fails(self):
        p, ran = self.run_with("Cargo.lock")
        self.assertEqual(ran, "gen-notices --check\n", p.stdout + p.stderr)
        self.assertIn("pre-pr: FAIL licence notices", p.stdout)
        self.assertEqual(p.returncode, 1)

    def test_before_the_queue_only_the_generated_files_a_change_can_touch_are_checked(self):
        for changed, code, want in (("README.md", 0, ""), ("crates/c/src/other.rs", 0, ""), ("crates/c/src/wire.rs", 0, "tests\n"),
                                    ("Cargo.lock", 1, "gen-notices --check\ntests\n")):
            p, ran = self.run_with(changed, "--queue")
            self.assertEqual((p.returncode, ran), (code, want), changed + p.stdout + p.stderr)

    def test_a_change_of_no_input_runs_no_notice_check(self):
        p, ran = self.run_with("README.md")
        self.assertEqual((p.returncode, ran), (0, ""), p.stdout + p.stderr)


if __name__ == "__main__":
    unittest.main()
