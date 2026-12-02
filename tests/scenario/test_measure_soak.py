"""The soak (scripts/measure/soak.py): which figures a run's samples give, and when they are written."""
import contextlib
import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "scripts", "measure"))
import soak  # noqa: E402

BEATS = soak.DAY_BEATS


def run(sessions, ticks, self_test=False, hours=4, every=100):
    head = dict(start="2026-11-30 08:00", sessions=sessions, hours=hours, every=every, self_test=self_test)
    return [head] + [dict(dict(t=t, app=app, agents=1, core=True, lost=[], stuck=[]), **extra) for t, app, extra in ticks]


def rounds(n, app=lambda t: 100, fail_at=None, fail=None):
    """Minute 2, then n heartbeat rounds 100 s apart; round fail_at carries the failure."""
    ts = [120 + k * 100 for k in range(n + 1)]
    return [(t, app(t), fail if k == fail_at else {}) for k, t in enumerate(ts)]


def clean_run(sessions, app=lambda t: 100 if t == 120 else 120):
    return run(sessions, rounds(BEATS, app))


class Figures(unittest.TestCase):
    def test_a_clean_run_of_5_sessions_gives_the_memory_ratio_only(self):
        f = soak.figures(clean_run(5))
        self.assertEqual(f["written"], dict(mem_growth_24h_ratio=1.2))  # flat after hour 1: the work ratio is worse
        self.assertEqual(f["growth_time"], 1.0)
        self.assertIn("soak_clean_hours needs exactly 20 sessions, ran 5", f["not_written"])

    def test_a_time_driven_leak_shows_as_a_day_of_it(self):
        # 10 % per 4 h after the base: the end is 1.1 x, a day at that slope is 1.6 x; the worse is written
        f = soak.figures(clean_run(5, app=lambda t: 1000 + (t - 120) * 100 / 14400))
        self.assertEqual(f["growth_work"], 1.1)
        self.assertEqual(f["growth_time"], 1.6)
        self.assertEqual(f["written"], dict(mem_growth_24h_ratio=1.6))

    def test_a_clean_run_of_20_sessions_gives_the_clean_hours_only(self):
        f = soak.figures(clean_run(20))
        self.assertEqual(f["written"], dict(soak_clean_hours=24))
        self.assertIn("mem_growth_24h_ratio needs exactly 5 sessions, ran 20", f["not_written"])

    def test_another_count_gives_neither(self):
        f = soak.figures(clean_run(6))
        self.assertEqual(f["written"], {})
        self.assertIn("soak_clean_hours needs exactly 20 sessions, ran 6", f["not_written"])

    def test_fewer_heartbeats_planned_gives_neither(self):
        f = soak.figures(run(20, rounds(BEATS), hours=3))
        self.assertEqual(f["written"], {})
        self.assertIn("planned 108 heartbeats per seat, a day's work is 144", f["not_written"])

    def test_a_24h_run_at_10_min_is_the_same_work(self):
        f = soak.figures(run(20, [(120 + k * 600, 100, {}) for k in range(BEATS + 1)], hours=24, every=600))
        self.assertEqual(f["written"], dict(soak_clean_hours=24))

    def test_the_first_failure_ends_the_clean_hours_by_work_done(self):
        # round 72 is stuck: 71 rounds done by every seat, 24 x 71 / 144 work-equivalent hours
        f = soak.figures(run(20, rounds(73, fail_at=72, fail=dict(stuck=["c3"]))))
        self.assertEqual(f["written"], dict(soak_clean_hours=11.8))
        self.assertEqual(f["failure"], "stuck terminal c3 at 2.0 h")
        f = soak.figures(run(20, rounds(0, fail_at=0, fail=dict(core=False))))
        self.assertEqual(f["written"], dict(soak_clean_hours=0))
        f = soak.figures(run(5, rounds(73, fail_at=72, fail=dict(stuck=["c3"]))))
        self.assertIn("mem_growth_24h_ratio: the run failed at 2.0 h", f["not_written"])

    def test_a_stopped_run_writes_nothing(self):
        f = soak.figures(run(20, rounds(30)))
        self.assertEqual(f["written"], {})
        self.assertEqual(f["clean_hours"], 5.0)
        self.assertIn("soak_clean_hours: stopped after 30 of 144 heartbeats with no failure", f["not_written"])

    def test_a_self_test_writes_nothing(self):
        day = clean_run(20)
        f = soak.figures([dict(day[0], self_test=True)] + day[1:])
        self.assertEqual(f["written"], {})
        self.assertEqual(f["growth"], 1.2)


class Report(unittest.TestCase):
    """--report reads the stored guard lines again: another program's writes are dropped and named, a config change writes nothing."""

    def report(self, guard):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        raw, out = Path(d.name) / "soak.jsonl", Path(d.name) / "manual.json"
        lines = [dict(l, agent="fixture") if "start" in l else l for l in clean_run(5)] + [dict(end="2026-11-30 12:00", heartbeats=720)]
        lines += [] if guard is None else [dict(end="2026-11-30 12:01", guard_problems=guard)]
        raw.write_text("".join(json.dumps(l) + "\n" for l in lines))
        with contextlib.redirect_stdout(io.StringIO()) as printed:
            soak.report(raw, str(out), home=d.name)  # the temp home has no file of these names: a removed file names nothing of ours
        return (json.loads(out.read_text())["figures"] if out.exists() else None), printed.getvalue()

    def test_a_clean_guard_writes_the_figure(self):
        figures, _ = self.report([])
        self.assertEqual(figures["mem_growth_24h_ratio"]["value"], 1.2)
        self.assertIn("config guard: clean; raw", figures["mem_growth_24h_ratio"]["evidence"])

    def test_lines_of_another_programs_writes_are_dropped_and_named(self):
        figures, printed = self.report([".codex/skills/.system/imagegen/SKILL.md changed", ".codex/skills/.system/.codex-system-skills.marker changed"])
        self.assertEqual(figures["mem_growth_24h_ratio"]["value"], 1.2)
        self.assertIn("guard re-read from the raw file: 2 stored lines", figures["mem_growth_24h_ratio"]["evidence"])
        self.assertIn(".codex/skills/.system/imagegen/SKILL.md changed", figures["mem_growth_24h_ratio"]["evidence"])
        self.assertIn("guard re-read: dropped 2 lines", printed)

    def test_a_config_change_writes_nothing(self):
        figures, printed = self.report([".codex/skills/.system/imagegen/SKILL.md changed", ".claude/skills/mine/SKILL.md changed"])
        self.assertIsNone(figures)
        self.assertIn("not written: config guard: .claude/skills/mine/SKILL.md changed", printed)

    def test_a_run_with_no_guard_line_says_so(self):
        figures, _ = self.report(None)
        self.assertIn("config guard: not recorded; raw", figures["mem_growth_24h_ratio"]["evidence"])


class SampleSurvivesAProcessThatEnds(unittest.TestCase):
    def test_a_footprint_read_that_fails_once_is_read_again(self):
        import release as rel
        import soak
        s = soak.Soak.__new__(soak.Soak)
        s.core = type("P", (), {"pid": 1, "poll": lambda self: None})()
        s.seats = {}
        s.lost = lambda: []
        s.parts = lambda: ([2], [3])
        calls = []

        def footprint(pids):
            calls.append(list(pids))
            if len(calls) == 1:
                raise ValueError("unknown footprint output line")
            return {1: 100, 2: 20, 3: 7}

        old, old_load, old_sleep = rel.footprint, rel.load, soak.time.sleep
        rel.footprint, rel.load, soak.time.sleep = footprint, (lambda: 1.0), (lambda _s: None)
        try:
            row = s.sample(12.3, [])
        finally:
            rel.footprint, rel.load, soak.time.sleep = old, old_load, old_sleep
        self.assertEqual(len(calls), 2)
        self.assertEqual((row["app"], row["agents"], row["holders"]), (120, 7, 1))


if __name__ == "__main__":
    unittest.main()
