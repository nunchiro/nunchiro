"""The soak (scripts/measure/soak.py): which figures a run's samples give, and when they are written."""
import os
import sys
import unittest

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


if __name__ == "__main__":
    unittest.main()
