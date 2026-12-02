"""scripts/measure/ci-log.py reads GitHub again when a read fails (a 502 or a cut stream), and still stops, with the
log unchanged, when it keeps failing."""
import importlib.util
import types
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("cilog_retry", ROOT / "scripts/measure/ci-log.py")
cilog = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cilog)


def answers(*codes):
    """subprocess.run stand-in: one result per call, in order."""
    rows = iter(types.SimpleNamespace(returncode=c, stdout="ok" if c == 0 else "", stderr="HTTP 502") for c in codes)
    return lambda *a, **k: next(rows)


class Retry(unittest.TestCase):
    def test_a_read_that_fails_twice_then_answers_is_read(self):
        with mock.patch.object(cilog.subprocess, "run", answers(1, 1, 0)), mock.patch.object(cilog.time, "sleep") as nap:
            self.assertEqual(cilog.gh("api", "x"), "ok")
        self.assertEqual(nap.call_count, 2)

    def test_a_read_that_keeps_failing_stops_the_run(self):
        with mock.patch.object(cilog.subprocess, "run", answers(*[1] * cilog.GH_TRIES)), mock.patch.object(cilog.time, "sleep"):
            with self.assertRaises(SystemExit) as stop:
                cilog.gh("api", "x")
        self.assertIn("is unchanged: HTTP 502", str(stop.exception))


if __name__ == "__main__":
    unittest.main()
