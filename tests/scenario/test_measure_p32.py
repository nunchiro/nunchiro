"""Scorecard p32 (scripts/measure/p32_unattended.py): its journal reading and parsing, with no core."""
import os
import subprocess
import sys
import unittest

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "scripts", "measure", "p32_unattended.py")


class P32(unittest.TestCase):
    def test_the_self_test_passes_without_a_core(self):
        r = subprocess.run([sys.executable, "-B", SCRIPT, "--self-test"], capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("self-test ok", r.stdout)


if __name__ == "__main__":
    unittest.main()
