"""scripts/test-red-first.sh in the gate: scripts/red-first.sh accepts a real red-first fix and refuses a test that stays
green on the old code, one the old code cannot compile and one that never passes on the branch. Throwaway Cargo
repository only; needs cargo."""
import os
import subprocess
import unittest

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))


class RedFirst(unittest.TestCase):
    def test_red_first(self):
        r = subprocess.run(["sh", os.path.join(ROOT, "scripts", "test-red-first.sh")], capture_output=True,
                           text=True, timeout=300)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertNotIn("FAIL", r.stdout)


if __name__ == "__main__":
    unittest.main()
