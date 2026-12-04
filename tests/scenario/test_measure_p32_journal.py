"""Scorecard p32, real-journal mode (scripts/measure/p32_unattended.py --journal): synthetic journals in the shape
`nunchiro events --history` prints (crates/nunchiro-core/src/events.rs). No core, no owner file."""
import datetime
import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts/measure/p32_unattended.py"
T0 = int(datetime.datetime(2026, 11, 27, 12, 0).timestamp() * 1000)  # local noon: the record's days are local
MIN = 60_000
DAY = 24 * 60  # minutes


def at(minutes):
    return T0 + int(minutes * MIN)


def listed(minutes, session, state="working"):
    return dict(id=1, at=at(minutes), type="session_started", project="/p", session=session, state=state)


def state(minutes, session, value):
    return dict(id=1, at=at(minutes), type="state", project="/p", session=session, state=value)


def advance(minutes, act, seat="b", quiet=0):
    return dict(id=1, at=at(minutes), type="room_message", project="/p",
                data=dict(kind="team", team=dict(what="advance", seat=seat), act=act, quiet_min=quiet))


def core(minutes, kept, lost=0, exited=0):
    return dict(id=1, at=at(minutes), type="core_started", project="", data=dict(kept=kept, lost=lost, exited=exited))


def dropped(minutes, session, requeued):
    return dict(id=1, at=at(minutes), type="send_dropped", project="/p", session=session,
                data=dict(mark="enter_dropped_composer", requeued=requeued))


def owner(minutes, session):
    return dict(id=1, at=at(minutes), type="owner_prompt", project="/p", session=session)


def over_a_day(events):
    """The same events on a journal that began a day before them."""
    return [core(-DAY, 0)] + events


def good():
    """A team that moved on alone over a measured day: a nudge, a review cycle, a short permission wait, a restart with
    both seats kept and one of them taking a new turn."""
    return [core(-DAY, 0), listed(1, "lead"), listed(1, "b"), advance(25, "nudge", quiet=21), advance(26, "moved"),
            advance(30, "other", "r"), state(31, "b", "permission"), state(35, "b", "working"), state(40, "b", "waiting"),
            core(50, 2), listed(50.1, "lead", "waiting"), listed(50.1, "b", "waiting"), state(55, "b", "working")]


def record(delivered=0, resent=0, person=0, day="2026-11-27"):
    return dict(days={day: dict(delivered=delivered, resent=resent, person=person)}, restarts=[], lost=[])


class Journal(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="p32-journal-test-"))
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def files(self):
        return {str(p.relative_to(self.tmp)): p.read_bytes() for p in self.tmp.rglob("*") if p.is_file()}

    def run_script(self, *args):
        home = self.tmp / "home"
        home.mkdir(exist_ok=True)
        # a binary that leaves a mark if the journal mode ever started it, and a home it must leave empty
        fake = self.tmp / "nunchiro"
        fake.write_text(f"#!/bin/sh\ntouch '{self.tmp}/spawned'\n")
        fake.chmod(0o700)
        env = dict(os.environ, HOME=str(home), NUNCHIRO_HOME=str(home / "nh"))
        before = self.files()
        r = subprocess.run([sys.executable, "-B", str(SCRIPT), "--nunchiro", str(fake), *args], capture_output=True,
                           text=True, timeout=60, env=env, cwd=self.tmp)
        self.assertEqual(self.files(), before)
        self.assertEqual(list(home.iterdir()), [])
        return r

    def judge(self, events, rec=None, array=False, extra="", code=0):
        path = self.tmp / "journal.ndjson"
        path.write_text(json.dumps(events) if array else "".join(json.dumps(e) + "\n" for e in events) + extra)
        args = ["--journal", str(path)]
        if rec is not None:
            (self.tmp / "record.json").write_text(rec if isinstance(rec, str) else json.dumps(rec))
            args += ["--record", str(self.tmp / "record.json")]
        r = self.run_script(*args)
        self.assertEqual(r.returncode, code, r.stdout + r.stderr)
        out = {}
        for x in r.stdout.splitlines():
            if x[:3] in ("UO1", "UO2", "UO3", "UO4"):
                check, verdict, evidence = x.split(" ", 2)
                out[check] = (verdict, evidence)
        self.assertEqual(sorted(out), ["UO1", "UO2", "UO3", "UO4"], r.stdout + r.stderr)
        return out

    def verdicts(self, *args, **kw):
        return {k: v[0] for k, v in self.judge(*args, **kw).items()}

    def test_a_team_that_moved_on_alone_passes_all_four(self):
        out = self.judge(good(), record(delivered=12))
        self.assertEqual({k: v[0] for k, v in out.items()}, dict(UO1="yes", UO2="yes", UO3="yes", UO4="yes"), out)
        self.assertIn("1 quiet nudge(s)", out["UO1"][1])
        self.assertIn("1 review-cycle act(s)", out["UO1"][1])
        self.assertIn("12 delivered", out["UO2"][1])
        self.assertIn("240 s", out["UO3"][1])
        self.assertIn("kept 2", out["UO4"][1])

    def test_a_json_array_reads_as_the_same_journal(self):
        self.assertEqual(self.judge(good(), array=True), self.judge(good()))

    def test_an_empty_journal_proves_nothing(self):
        self.assertEqual(self.verdicts([]), dict(UO1="no", UO2="partial", UO3="partial", UO4="partial"))

    def test_uo1_half_of_the_progression_is_partial_and_none_is_no(self):
        for events, want in (([advance(1, "nudge", quiet=21)], "partial"), ([advance(1, "other")], "partial"),
                             ([advance(1, "resend")], "partial"), ([advance(1, "card"), advance(2, "failed")], "no")):
            out = self.judge(events)["UO1"]
            self.assertEqual(out[0], want, out)
        self.assertIn("1 card(s) to the person, 1 failed", out[1])

    def test_uo2_without_a_delivery_record_no_send_is_observed(self):
        out = self.judge(good())["UO2"]
        self.assertEqual(out[0], "partial", out)
        self.assertIn("--record", out[1])

    def test_uo2_drops_the_core_resent_alone_are_partial(self):
        for events, rec in ((good() + [dropped(56, "b", True)], record(delivered=12)),
                            (good(), record(delivered=12, resent=1)),
                            (good() + [dropped(56, "b", True)], record(delivered=12, resent=1)),
                            (good() + [dropped(56, "b", True)], None)):
            out = self.judge(events, rec)["UO2"]
            self.assertEqual(out[0], "partial", out)

    def test_uo2_a_step_for_the_person_is_no(self):
        for events, rec in ((good() + [dropped(56, "b", False)], record(delivered=12)),
                            (good() + [dropped(56, "b", False)], None),
                            (good() + [dropped(56, "b", True), dropped(57, "b", False)], None),
                            (good(), record(delivered=12, person=1)),
                            (good() + [dropped(56, "b", True)], record(delivered=12, resent=1, person=1))):
            out = self.judge(events, rec)["UO2"]
            self.assertEqual(out[0], "no", out)

    def test_uo2_and_uo3_pass_only_on_a_measured_day(self):
        events = [listed(0, "b"), state(1, "b", "permission"), state(2, "b", "working"), listed(DAY, "c")]
        out = self.judge(events, record(delivered=3))
        self.assertEqual((out["UO2"][0], out["UO3"][0]), ("yes", "yes"), out)
        events[-1]["at"] -= 1  # one millisecond short of 24 h
        out = self.judge(events, record(delivered=3))
        self.assertEqual((out["UO2"][0], out["UO3"][0]), ("partial", "partial"), out)
        for check in ("UO2", "UO3"):
            self.assertIn("a shorter sample: 1439 min", out[check][1])
        # a single event spans nothing
        out = self.judge([listed(0, "b")], record(delivered=3))
        self.assertEqual((out["UO2"][0], out["UO3"][0]), ("partial", "partial"), out)

    def test_uo2_and_uo3_failures_show_on_a_short_sample(self):
        events = [listed(0, "b"), state(1, "b", "permission"), state(12, "b", "working"), dropped(13, "b", False)]
        out = self.judge(events)
        self.assertEqual((out["UO2"][0], out["UO3"][0]), ("no", "no"), out)
        self.assertEqual(self.verdicts(events[:-1], record(delivered=3, person=1))["UO2"], "no")

    def test_uo2_counts_only_the_journals_days_of_the_record(self):
        old = record(delivered=9, person=4, day="2026-11-20")
        self.assertEqual(self.verdicts(good(), old)["UO2"], "partial")
        old["days"]["2026-11-27"] = dict(delivered=1, resent=0, person=0)
        self.assertEqual(self.verdicts(good(), old)["UO2"], "yes")

    def test_an_unreadable_record_could_not_run(self):
        for text in ("{not json", "[]", '{"days": {"2026-11-27": 3}}'):
            out = self.judge(good(), text, code=1)["UO2"]
            self.assertEqual(out[0], "no", out)
            self.assertIn("could not run", out[1])

    def test_uo3_a_wait_over_ten_minutes_is_no_and_ten_is_yes(self):
        waited = lambda m: [listed(0, "b"), state(1, "b", "permission"), state(1 + m, "b", "working")]  # noqa: E731
        self.assertEqual(self.verdicts(over_a_day(waited(10)))["UO3"], "yes")
        self.assertEqual(self.verdicts(over_a_day(waited(10.1)))["UO3"], "no")

    def test_uo3_a_wait_still_open_at_the_journals_end(self):
        held = [listed(0, "b"), state(1, "b", "permission"), listed(12, "c")]
        out = self.judge(held)["UO3"]
        self.assertEqual(out[0], "no", out)
        # open for 5 minutes when the journal ends: the bound is neither broken nor shown to hold
        out = self.judge(over_a_day(held[:2] + [listed(6, "c")]))["UO3"]
        self.assertEqual(out[0], "partial", out)
        self.assertIn("still waiting", out[1])

    def test_uo3_a_restart_does_not_cut_a_wait_in_two(self):
        events = [listed(0, "b"), state(1, "b", "permission"), core(8, 1), listed(8.1, "b", "permission"),
                  state(15, "b", "working")]
        out = self.judge(events)["UO3"]
        self.assertEqual(out[0], "no", out)
        self.assertIn("840 s", out[1])

    def test_uo4_a_lost_seat_on_the_last_restart_is_no(self):
        self.assertEqual(self.verdicts(good() + [core(60, 1, lost=1)])["UO4"], "no")
        self.assertEqual(self.verdicts(good() + [core(60, 1, exited=1)])["UO4"], "no")
        # a later cold start, with nothing running, hides no earlier restart
        self.assertEqual(self.verdicts(good() + [core(60, 0)])["UO4"], "yes")

    def test_uo4_kept_seats_without_a_turn_alone_are_partial(self):
        base = good()[:-1]
        for after in ([], [owner(54, "b"), state(55, "b", "working")],
                      [state(53, "b", "permission"), state(55, "b", "working")],
                      [listed(54, "new"), state(55, "new", "working")]):  # a seat that did not survive the restart
            out = self.judge(base + after)["UO4"]
            self.assertEqual(out[0], "partial", (after, out))

    def test_uo4_a_turn_that_ran_on_through_the_restart_is_no_new_turn(self):
        events = [listed(0, "b"), core(10, 1), listed(10.1, "b", "working")]
        self.assertEqual(self.verdicts(events)["UO4"], "partial")

    def test_an_incomplete_journal_never_says_yes(self):
        full = [dict(type="journal_full", at=at(57))]
        for out in (self.judge(good() + full, record(delivered=12)), self.judge(good(), record(delivered=12), extra="torn {\n")):
            self.assertEqual({v[0] for v in out.values()}, {"partial"}, out)
            self.assertIn("incomplete", out["UO1"][1])

    def test_an_incomplete_journal_keeps_a_no(self):
        self.assertEqual(self.verdicts([dropped(1, "b", False)], extra="torn {\n")["UO2"], "no")

    def test_a_journal_that_cannot_be_read_could_not_run(self):
        r = self.run_script("--journal", str(self.tmp / "missing.ndjson"))
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertEqual(r.stdout.count(" no could not run"), 4, r.stdout)
        path = self.tmp / "broken.json"
        path.write_text("[{")
        r = self.run_script("--journal", str(path))
        self.assertEqual((r.returncode, r.stdout.count(" no could not run")), (1, 4), r.stdout + r.stderr)

    def test_a_record_needs_a_journal(self):
        r = self.run_script("--record", "x.json")
        self.assertEqual(r.returncode, 2, r.stdout + r.stderr)
        self.assertIn("--record goes with --journal", r.stderr)


if __name__ == "__main__":
    unittest.main()
