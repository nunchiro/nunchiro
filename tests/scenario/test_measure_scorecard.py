"""Ticket 1098 scorecard: anchors, the main CI log parser, peer task scores and the number + rubric mix."""
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "scripts", "measure"))
import scorecard as s  # noqa: E402

A = "a" * 40
B = "b" * 40


class Points(unittest.TestCase):
    def test_lower_is_better_is_clamped(self):
        self.assertEqual([s.points(v, 0.5, 3.0) for v in (0.2, 0.5, 1.75, 3.0, 9)], [100, 100, 50, 0, 0])

    def test_higher_is_better(self):
        self.assertEqual([s.points(v, 100, 70) for v in (100, 85, 60)], [100, 50, 0])

    def test_a_missing_figure_scores_zero(self):
        self.assertEqual(s.points(None, 1, 2), 0)

    def test_every_number_part_figure_has_an_anchor(self):
        for names in s.NUMBER_PARTS.values():
            for n in names:
                self.assertIn(n, s.ANCHORS)


class MainLog(unittest.TestCase):
    LOG = "\n".join([
        f"23:55:00 testing {A}",
        f"00:05:00 GREEN {A}",
        f"00:06:00 owner install {A}: owner-install: skipped, 3 session(s) running",
        f"01:00:00 testing {B}",
        f"01:12:30 RED {B}: some_test ",
        "01:13:00 culprit " + B,
        f"02:00:00 owner build of {B} FAILED",
        f"03:00:00 owner install {A}: owner-install: installed {A} (backup /x), core connected",
    ])

    def test_runs_cross_midnight_and_count_green(self):
        r = s.parse_main_log(self.LOG)
        self.assertEqual((r["runs"], r["green"], r["green_pct"]), (2, 1, 50.0))
        self.assertEqual((r["min_min"], r["max_min"]), (10.0, 12.5))

    def test_owner_installs_are_read_per_green_run(self):
        # One green run, A, which waited and landed later (B was red): 1 of 1.
        i = s.parse_main_log(self.LOG, installs=1)["installs"]
        self.assertEqual((i["n"], i["installed"], i["skipped"], i["failed"], i["landed_pct"]), (1, 1, 0, 0, 100.0))
        self.assertIsNone(s.parse_main_log(self.LOG)["installs"]["landed_pct"])  # fewer than 20 green runs: not measured
        # Three green runs, one install made by hand and one wait: 1 of 3 landed, not 1 of the 1 line that says so.
        c = "c" * 40
        log = "\n".join(f"0{n}:00:00 testing {x}\n0{n}:10:00 GREEN {x}" for n, x in enumerate((A, B, c))) + \
            f"\n04:00:00 owner wait {B}: owner-install: waiting\n05:00:00 owner install {c}: owner-install: installed {c}\n"
        i = s.parse_main_log(log, installs=3)["installs"]
        self.assertEqual((i["n"], i["installed"], i["skipped"], i["failed"], i["landed_pct"]), (3, 1, 2, 0, 33.3))


class FixPrs(unittest.TestCase):
    """TR3 reads the last 10 merged fix pull requests and counts their red-first proof."""
    PROOF = "## Checks\n\nRed first: `tests/scenario/test_x.py` test_x failed at abc1234.\n\n## Notes\nnone"

    def prs(self):
        rows = [dict(number=n, title=f"Fix thing {n}", mergedAt=f"2026-11-{n:02d}T10:00:00Z",
                     body=self.PROOF if n % 4 else "Fixes it. Checked: 12 passed, 0 failed.") for n in range(1, 13)]
        rows += [dict(number=40, title="Add a panel", mergedAt="2026-11-30T10:00:00Z", body="A prefix and fixtures."),
                 dict(number=41, title="Flaky spec waits", mergedAt=None, body=self.PROOF),  # not merged
                 dict(number=42, title="Link chips", mergedAt="2026-11-29T10:00:00Z",
                      body="- Red first: `pr_link` reproduced the missing chip.\n- Green: 3 passed")]  # names a test, no failure
        return rows

    def test_picks_the_10_newest_fixes_and_counts_red_first(self):
        rows = s.fix_prs(self.prs())
        self.assertEqual([r["number"] for r in rows], [42, 12, 11, 10, 9, 8, 7, 6, 5, 4])
        self.assertEqual([r["number"] for r in rows if not r["red_first"]], [42, 12, 8, 4])
        self.assertEqual(sum(r["red_first"] for r in rows), 6)  # below the 8 of 10 pass line

    def test_proof_needs_a_named_test_that_failed_in_the_red_first_part(self):
        self.assertTrue(s.red_first("Red first, with the fix off:\n```\ntest a::b ... FAILED\n```"))
        self.assertFalse(s.red_first("test_x failed once.\n\nRed first: none."))  # the failure is outside the part
        self.assertFalse(s.red_first("Red first: it failed.\n\n## Test\ntest_x"))  # no test named in the part
        for body in ("Red first: test_x is not failing on main",
                     "Red first: none, docs only. `check-app` did not fail.",
                     "Red first: n/a (no test can fail here); ran test_all ok",
                     "Red first: test_foo would fail without the fix (not run).",
                     "Red first: tests/scenario/x.py passed; failed: 0",
                     "Red first: 0 tests failed in tests/a.py",
                     "This PR has no red-first test.\n\nVerified: `ci-log` never fails now."):
            with self.subTest(body):
                self.assertFalse(s.red_first(body))


class Peer(unittest.TestCase):
    """Rubric v2: a cell counts only when driven in the running app; the score is the lower of steps and seconds."""
    RUN = "2026-11-27"

    @staticmethod
    def cell(result, steps, seconds, driven):
        return {"result": result, "steps": steps, "seconds": seconds, "driven": driven}

    def test_the_lower_of_the_step_score_and_the_time_score(self):
        c = self.cell
        tasks = {"T1": {"Nunchiro": c("yes", 2, 30, self.RUN), "x": c("yes", 4, 10, "2026-11-02"), "y": c("partial", 4, 20, "2026-11-02"),
                        "z": c("no", None, None, "2026-11-02")}}
        got = s.peer_scores(tasks, ["Nunchiro", "x", "y", "z"], self.RUN)
        # ours: fewest steps (100) but three times the fastest time (33); x: 50 on steps; y: 50 on both, halved
        self.assertEqual(got, {"Nunchiro": {"T1": 33}, "x": {"T1": 50}, "y": {"T1": 25}, "z": {"T1": 0}})

    def test_our_cell_not_driven_in_this_run_scores_zero_and_is_not_skipped(self):
        c = self.cell
        for ours in (c("yes", 1, 5, None), c("yes", 1, 5, "2026-11-20"), {"result": "yes", "steps": 1}):
            tasks = {"T1": {"Nunchiro": ours, "x": c("yes", 4, 10, "d"), "y": c("yes", 4, 10, "d")}}
            got = s.peer_scores(tasks, ["Nunchiro", "x", "y"], self.RUN)
            self.assertEqual(got["Nunchiro"]["T1"], 0, ours)
            self.assertEqual(s.mean_known(got["Nunchiro"].values()), 0)
        self.assertEqual(s.peer_scores(tasks, ["Nunchiro", "x", "y"], None)["Nunchiro"]["T1"], 0)  # no run named

    def test_a_task_needs_two_driven_peers(self):
        c = self.cell
        tasks = {"T1": {"Nunchiro": c("yes", 2, 5, self.RUN), "x": c("yes", 4, 10, "d"), "y": {"result": "yes", "steps": 3}}}
        got = s.peer_scores(tasks, ["Nunchiro", "x", "y"], self.RUN)
        self.assertEqual((got["Nunchiro"]["T1"], got["y"]["T1"]), (0, None))  # no best to compare with; y was never driven

    def test_a_driven_cell_without_seconds_scores_zero(self):
        c = self.cell
        tasks = {"T1": {"Nunchiro": c("yes", 2, None, self.RUN), "x": c("yes", 4, 10, "d"), "y": c("yes", 4, 10, "d")}}
        self.assertEqual(s.peer_scores(tasks, ["Nunchiro", "x", "y"], self.RUN)["Nunchiro"]["T1"], 0)


class RubricV2(unittest.TestCase):
    """Ticket 1171: the stricter anchors and the rules "not measured is 0" and "green in this run"."""

    def test_the_approved_anchors(self):
        pt = lambda name, value: s.points(value, *s.ANCHORS[name])  # noqa: E731
        self.assertEqual([pt("term_paint_p95_ms", v) for v in (16, 33, 50)], [100, 50, 0])
        self.assertEqual([pt("launch_restored_s", v) for v in (0.3, 0.9, 1.5)], [100, 50, 0])
        self.assertEqual([pt("idle_mib_5", v) for v in (150, 375, 600)], [100, 50, 0])
        self.assertEqual([pt("idle_cpu_pct_5", v) for v in (0.3, 1.65, 3)], [100, 50, 0])
        self.assertEqual([pt("seats_lost_per_restart", v) for v in (0, 0.5, 17)], [100, 50, 0])
        self.assertEqual([pt("missed_prompts_per_1000", v) for v in (0, 2, 5)], [100, 60, 0])
        self.assertEqual([pt("soak_clean_hours", v) for v in (24, 12, 0)], [100, 50, 0])

    def test_no_anchor_is_easier_than_v1(self):
        v1 = {"launch_cold_s": (1.0, 5.0), "core_start_s": (0.1, 2.0), "mib_per_session": (1, 20), "gate_green_pct": (100, 70)}
        for name, (best, worst) in v1.items():
            for value in (best, (best + worst) / 2, worst):
                self.assertLessEqual(s.points(value, *s.ANCHORS[name]), s.points(value, best, worst), name)
        # the renamed figures against the v1 anchors of what they replace
        for new, old, values in (("launch_restored_s", (0.5, 3.0), (0.3, 0.4, 1.0, 2.0)), ("idle_mib_5", (150, 1100), (150, 200, 500, 900))):
            for value in values:
                self.assertLessEqual(s.points(value, *s.ANCHORS[new]), s.points(value, *old), new)

    def test_a_figure_that_was_not_measured_scores_zero_in_its_part(self):
        score, rows = s.score_numbers({"launch_cold_s": 1.0, "core_start_s": 0.1})["p15"]
        self.assertEqual(score, 50)  # two of four figures measured at their best: never the mean of the known ones
        self.assertEqual([p for _, _, p in rows], [0, 100, 100, 0])

    def test_rows_depth_and_log_breadth(self):
        rows = {"A": {"Nunchiro": "yes", "Orca": "yes"}, "B": {"Nunchiro": "partial"}, "C": {"Orca": "no", "T3": "yes"}}
        # ours 1.5; Orca yes + yes (nobody searched B) + no = 2; T3 counts yes on all three = 3
        self.assertEqual(s.rows_score(rows, ["Orca", "T3"]), (50, 50, None))
        score, depth, breadth = s.rows_score(rows, ["Orca", "T3"], [{"id": "agents", "Nunchiro": 2, "best": 45}])
        self.assertEqual((depth, breadth, score), (50, 29, 40))
        self.assertEqual(s.rows_score(rows, ["Orca", "T3"], [{"id": "agents", "best": 45}])[2], 0)  # ours not proven: 0
        self.assertEqual(s.rows_score(rows, ["Orca", "T3"], [{"id": "agents", "Nunchiro": 90, "best": 45}])[2], 100)

    def test_p06_counts_only_the_standard_set(self):
        rows = {"A": {"Nunchiro": "yes", "Orca": "yes"}}
        std = lambda ours: [{"id": "agents", "Nunchiro": ours, "set": ["claude", "codex"], "best": 2}]  # noqa: E731
        self.assertEqual(s.rows_score(rows, ["Orca"], std(["claude", "codex"]))[2], 100)
        self.assertEqual(s.rows_score(rows, ["Orca"], std(["codex"]))[2], round(100 * math.log2(2) / math.log2(3)))  # 63
        self.assertEqual(s.rows_score(rows, ["Orca"], std(["codex", "opencode"]))[2], 63)  # a third kind changes nothing
        self.assertEqual(s.rows_score(rows, ["Orca"], std([]))[2], 0)
        self.assertEqual(s.rows_score(rows, ["Orca"], std(None))[2], 0)
        with self.assertRaises(ValueError):
            s.rows_score(rows, ["Orca"], std(2))  # a bare number names no kind
        p06 = next(c for p in json.loads((s.ROOT / "docs/measure/parts.json").read_text())["parts"] if p["id"] == "p06" for c in p["counts"])
        self.assertEqual((p06["best"], p06["set"]), (2, ["claude", "codex"]))

    def test_green_needs_exit_zero_and_a_test_that_ran(self):
        self.assertEqual(s.ran_green(0, "running 1 test\ntest result: ok. 1 passed; 0 failed; 0 ignored"), (True, 1))
        self.assertEqual(s.ran_green(0, "running 0 tests\ntest result: ok. 0 passed; 0 failed; 57 filtered out"), (False, 0))
        self.assertEqual(s.ran_green(101, "test result: FAILED. 3 passed; 1 failed"), (False, 0))
        self.assertEqual(s.ran_green(0, "Running 4 tests using 2 workers\n  4 passed (12.3s)"), (True, 4))
        self.assertEqual(s.ran_green(0, "  3 passed (9s)\n  1 flaky"), (False, 3))
        self.assertEqual(s.ran_green(0, "Ran 12 tests in 0.2s\n\nOK"), (True, 12))
        self.assertEqual(s.ran_green(1, "Ran 12 tests in 0.2s\n\nFAILED (failures=1)"), (False, 12))

    def test_a_command_that_names_a_missing_spec_is_not_green(self):
        # Playwright runs the specs it finds and ends 0: without this, half a check passes for the whole.
        pw = ["pnpm", "-C", "web", "exec", "playwright", "test"]
        self.assertEqual(s.missing_specs(pw + ["no-such-page.spec.ts", "inputs-one-style.spec.ts"]), ["no-such-page.spec.ts"])
        self.assertEqual(s.missing_specs(pw + ["inputs-one-style.spec.ts"]), [])
        self.assertEqual(s.missing_specs(["cargo", "test", "-p", "nunchiro", "x"]), [])
        row = s.run_test(pw + ["no-such-page.spec.ts", "inputs-one-style.spec.ts"], {})  # refused before anything runs
        self.assertEqual((row["green"], row["tests"], row["exit"]), (False, 0, None))
        self.assertIn("no-such-page.spec.ts", row["tail"])

    def test_a_test_check_counts_only_when_its_tests_ran_green_at_this_commit(self):
        cmd = ["cargo", "test", "-p", "nunchiro", "x"]
        doc = {"commit": "abc1234", "results": [{"cmd": cmd, "green": True}, {"cmd": ["other"], "green": False}]}
        green = s.green_commands(doc, "abc1234de")
        self.assertEqual(green, {"cargo test -p nunchiro x"})
        self.assertEqual(s.green_commands(doc, "fff0000"), set())  # the tests of another commit are not this run
        self.assertEqual(s.green_commands(None, "abc1234"), set())
        check = {"id": "ST1", "verdict": "pass", "evidence": "holder.rs", "tests": [cmd]}
        self.assertEqual(s.effective(check, green)["verdict"], "pass")
        for not_counted in (dict(check, tests=[cmd, ["other"]]), dict(check, tests=[]), {k: v for k, v in check.items() if k != "tests"}):
            got = s.effective(not_counted, green)
            self.assertEqual(got["verdict"], "fail", not_counted)
            self.assertIn("NOT COUNTED", got["evidence"])
        self.assertEqual(s.effective(check, set())["verdict"], "fail")  # no tests file: "a test exists" is not a pass
        other = {"id": "LI1", "verdict": "pass", "evidence": "LICENSE"}
        self.assertIs(s.effective(other, set()), other)  # a check that rests on no test is read as before

    def test_manual_figures_need_evidence_a_known_name_and_a_recent_file(self):
        doc = {"date": "2026-11-27", "figures": {"idle_mib_5": {"value": 300.5, "evidence": "weigh, 5 sessions"},
                                                 "idle_cpu_pct_5": {"value": 1.0, "evidence": " "},
                                                 "term_paint_p95_ms": {"value": "fast", "evidence": "x"},
                                                 "launch_cold_s": {"value": 0.1, "evidence": "by hand"}}}
        self.assertEqual(s.manual_figures(doc, "2026-11-28 10:00"), {"idle_mib_5": 300.5})
        self.assertEqual(s.manual_figures(doc, "2026-12-09 10:00"), {})  # older than the 7 days before the run
        self.assertEqual(s.manual_figures(None, "2026-11-28"), {})

    def test_kills_are_per_day_and_an_old_seven_day_count_is_divided(self):
        kills = lambda date, n: {"date": date, "figures": {"jetsam_kills_7d": {"value": n, "evidence": "reports"}}}  # noqa: E731
        self.assertEqual(s.manual_figures(kills("2026-11-29", 7), "2026-11-30"), {"jetsam_kills_7d": 1.0})
        self.assertEqual(s.manual_figures(kills("2026-11-30", 1), "2026-11-30"), {"jetsam_kills_7d": 1})

    def test_the_delivery_record_reader(self):
        import record
        record.self_test()

    def test_holders_by_session_id_or_by_the_core_binary(self):
        a, b = "11111111-a6f0-4d70-ae77-123456789abc", "22222222-a6f0-4d70-ae77-123456789abc"
        args = {1: "/x/Nunchiro RC.app/Contents/MacOS/nunchiro serve", 2: f"/x/Nunchiro RC.app/Contents/MacOS/nunchiro hold {a}",
                3: f"/Users/o/Applications/Nunchiro.app/Contents/MacOS/nunchiro hold {b}", 4: "/bin/cat hold on"}
        self.assertEqual(s.holder_pids(args, ids={a}), [2])
        self.assertEqual(s.holder_pids(args, exe="/Users/o/Applications/Nunchiro.app/Contents/MacOS/nunchiro"), [3])

    def test_weigh_splits_cpu_by_group_and_keeps_the_figure_the_same_sum(self):
        used = {1: [10.0, 10.5], 2: [3.0, 3.1], 3: [1.0, 1.01], 4: [2.0, 2.0], 5: [7.0, 9.0]}  # pid: CPU s before, after
        calls = {}

        def cputime(pids):
            n = calls.setdefault(tuple(pids), 0)
            calls[tuple(pids)] += 1
            return sum(used[p][n] for p in pids)
        clock = iter([0.0, 10.0])
        groups = dict(core=[1], window=[2], helpers=[3], holders=[4], agents=[5])
        cpu, by = s.weigh_cpu(groups, 10, cputime, sleep=lambda _: None, clock=lambda: next(clock))
        self.assertEqual(by, dict(core=5.0, window=1.0, helpers=0.1, holders=0.0, agents=20.0))
        self.assertEqual(cpu, 6.1)  # core + window + helpers + holders, as before; the agents are not in it
        calls.clear()
        _, by = s.weigh_cpu(dict(groups, helpers=[]), 10, cputime, sleep=lambda _: None, clock=iter([0.0, 10.0]).__next__)
        self.assertEqual(by["helpers"], 0.0)
        self.assertNotIn((), calls)  # an empty group is 0, never a ps call over no pids

    def test_mib_per_session_is_never_negative(self):
        # the 11-26 run: a baseline sampled before the window settled read higher than 20 sessions later
        self.assertEqual(s.mib_per_session(280.0, 340.0, 4.0, 20, 20), 3.2)
        self.assertIsNone(s.mib_per_session(355.0, 340.0, 4.0, 20, 20))  # a negative cost is a bad baseline, refused
        self.assertIsNone(s.mib_per_session(280.0, 340.0, 4.0, 20, 19))  # a holder not found is refused, as before

    RES = {"date": "2026-11-27 10:00", "installs": {"ok": 5, "of": 5}, "launches": {"drawn": 10, "of": 10},
           "sessions_alive_pct": {"median": 100}, "figures": {"launch_restored_s": {"median": 0.6}, "mib_per_session": {"median": 3.0}}}

    def test_an_easier_condition_is_a_floor_not_the_figure(self):
        full = [{"sessions": 20, "chat_events": 5000}]
        self.assertEqual(s.flat(dict(self.RES, rubric=2, restored=full))["launch_restored_s"], 0.6)
        for restored in ([], [{"sessions": 20, "chat_events": 0}], full + [{"sessions": 0, "chat_events": 0, "error": "x"}]):
            self.assertIsNone(s.flat(dict(self.RES, rubric=2, restored=restored))["launch_restored_s"], restored)
        self.assertEqual(s.flat(dict(self.RES, rubric=2))["mib_per_session"], 3.0)
        self.assertIsNone(s.flat(self.RES)["mib_per_session"])  # a v1 results file: holders were not counted
        res = dict(self.RES, figures=dict(self.RES["figures"], idle_mib_5_shell={"median": 290.0}))
        self.assertEqual(s.figure_line("idle_mib_5", None, 0, res),
                         "idle_mib_5: not measured (0 pts); floor under an easier condition than the rubric names: 290.0")
        self.assertEqual(s.figure_line("soak_clean_hours", None, 0, res), "soak_clean_hours: not measured (0 pts)")
        self.assertEqual(s.figure_line("idle_mib_5", 300, 67, res), "idle_mib_5 = 300 (67 pts)")

    def test_manual_and_devspeed_figures_reach_the_anchors(self):
        manual = {"date": "2026-11-27", "figures": {"idle_mib_5": {"value": 375, "evidence": "weigh"}}}
        f = s.flat(dict(self.RES, rubric=2), {"devspeed": {"rework": {"first_pass_pct": 75.0}}}, manual)
        self.assertEqual((f["idle_mib_5"], f["first_pass_review_pct"]), (375, 75.0))
        self.assertEqual(s.points(f["first_pass_review_pct"], *s.ANCHORS["first_pass_review_pct"]), 50)


class Card(unittest.TestCase):
    """The committed parts.json and tasks.json fit rubric v2, and the page renders from them."""

    def setUp(self):
        import json
        self.parts = json.loads((s.OUT_DIR / "parts.json").read_text())
        self.tasks = json.loads((s.OUT_DIR / "tasks.json").read_text())

    def test_37_parts_and_every_number_part_is_listed(self):
        ids = [p["id"] for p in self.parts["parts"]]
        self.assertEqual(ids, sorted(f"p{i:02d}" for i in range(1, 38)))
        self.assertEqual(self.parts["version"], s.RUBRIC)
        self.assertLessEqual(set(s.NUMBER_PARTS), set(ids))

    def test_every_test_check_names_its_commands(self):
        checks = {c["id"]: c for p in self.parts["parts"] for c in p.get("checks", [])}
        for cid in sorted(s.TEST_CHECKS):
            self.assertTrue(checks[cid].get("tests"), cid)

    def test_every_spec_a_check_names_is_in_this_repository(self):
        for p in self.parts["parts"]:
            for c in p.get("checks", []):
                for cmd in c.get("tests", []):
                    self.assertEqual(s.missing_specs(cmd), [], c["id"])

    def test_the_page_renders_and_unmeasured_parts_are_zero(self):
        res = {"date": "2026-11-27 10:00", "commit": "abc1234", "host": "h", "macos": "m", "load": [1, 2], "repeats": 1,
               "installs": {"ok": 1, "of": 1}, "launches": {"drawn": 2, "of": 2}, "sessions_alive_pct": {"median": 100},
               "figures": {}, "owner_check": {}}
        page = s.render(res, self.parts, self.tasks, "results-x.json")
        self.assertIn("All 37 parts", page)
        for name in ("Usability", "First use", "Multi-agent accuracy", "Real-use speed and weight"):
            self.assertIn(f"<tr><td>{name}</td><td class=s>0</td>", page)
        self.assertIn("NOT COUNTED", page)  # no tests file: the checks that rest on tests are not counted


class Within(unittest.TestCase):
    def test_second_median_inside_or_outside_the_first_range(self):
        f = lambda med, lo, hi: {"median": med, "min": lo, "max": hi}  # noqa: E731
        first = {"figures": {"a": f(2, 1, 3), "b": f(2, 1, 3), "c": f(None, None, None)}}
        second = {"figures": {"a": f(3, 0, 9), "b": f(3.5, 3, 4), "c": f(1, 1, 1)}}
        self.assertEqual(s.within(first, second), {"a": (3, 1, 3, True), "b": (3.5, 1, 3, False)})


class Merge(unittest.TestCase):
    def test_values_join_and_counts_add(self):
        def run(vals, ok, same):
            return {"date": "d", "repeats": len(vals), "load": [1, 2], "figures": {"x": s.stats(vals)},
                    "installs": {"ok": ok, "of": 2}, "launches": {"drawn": 4, "of": 4}, "sessions_alive_pct": s.stats([100]),
                    "owner_check": {"same": same, "owner_files_open_by_our_processes": [], "owner_core_before": ["1"]}}
        m = s.merge([run([1, 3], 2, True), run([5, 7], 1, False)])
        self.assertEqual((m["figures"]["x"]["median"], m["figures"]["x"]["min"], m["figures"]["x"]["max"]), (4, 1, 7))
        self.assertEqual((m["repeats"], m["installs"]["ok"], m["owner_check"]["same"]), (4, 3, False))


class OwnFolder(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="ns-own-test-")
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def test_a_new_folder_is_made_with_the_marker_and_emptied_on_reuse(self):
        p = s.own_folder(os.path.join(self.tmp, "t"))
        self.assertTrue((p / s.MARK).is_file())
        (p / "old").write_text("x")
        p = s.own_folder(p)
        self.assertEqual(sorted(x.name for x in p.iterdir()), [s.MARK])

    def test_a_folder_without_the_marker_is_refused_and_kept(self):
        d = os.path.join(self.tmp, "theirs")
        os.mkdir(d)
        open(os.path.join(d, "keep"), "w").close()
        with self.assertRaises(SystemExit):
            s.own_folder(d)
        self.assertTrue(os.path.exists(os.path.join(d, "keep")))

    def test_roots_homes_checkouts_and_links_are_refused(self):
        os.makedirs(os.path.join(self.tmp, "repo", ".git"))
        os.symlink(self.tmp, os.path.join(self.tmp, "link"))
        for p in ("/", os.path.expanduser("~"), os.path.dirname(os.path.expanduser("~")), str(s.ROOT), str(s.ROOT / "target"),
                  str(s.OWNER_HOME / "x"), os.path.join(self.tmp, "repo"), os.path.join(self.tmp, "link")):
            with self.assertRaises(SystemExit, msg=p):
                s.own_folder(p)


class Deploys(unittest.TestCase):
    LOG = "\n".join([f"22:00:00 testing {A}", f"22:10:00 GREEN {A}", f"23:50:00 testing {B}", f"00:05:00 RED {B}: t",
                      f"00:09:00 culprit {B}", f"00:20:00 RED {B}: t", f"01:00:00 testing {A}", f"01:35:00 GREEN {A}",
                      f"02:00:00 red at {A} with no named failure (rc 1): infra or unnamed"])

    def test_one_episode_across_midnight_and_failure_rate(self):
        import datetime
        d = s.parse_deploys(self.LOG, datetime.date(2026, 11, 20))
        self.assertEqual([(e["red_at"], e["green_at"], e["minutes"]) for e in d["episodes"]],
                         [("2026-11-21 00:05", "2026-11-21 01:35", 90)])
        self.assertEqual((d["tested"], d["failures"], d["change_failure_pct"], d["still_red"]), (3, 1, 33.3, False))

    def test_reverts_landed(self):
        # first-parent subjects of main: a revert lane of the local gate, and a pull request reverted with GitHub's button
        main = ["Merge lane lead-a (lead/a 8f4cac357467)", "Merge lane fable-revert-lead-b (fable/revert-lead-b 1a2b3c4d5e6f)",
                'Revert "ui: a change (#11)" (#12)', "ui: a change (#11)", 'Revert "Revert "ui: a change (#11)" (#12)" (#13)']
        self.assertEqual(s.reverts_landed(main), ["fable-revert-lead-b", 'Revert "ui: a change (#11)" (#12)'])

    def test_a_lead_revert_lane_and_a_plain_git_revert_are_reverts_landed(self):
        # Ticket 1157: lead-revert<ticket>, and a lane whose own commits all start "Revert " (not a revert of a revert)
        main = [f"Merge lane {x} (lead/{x} 8f4cac357467)" for x in ("lead-revert1145", "lead-undo", "lead-again", "lead-c")]
        subjects = {"lead-undo": ['Revert "Merge lane lead-c (lead/c 8f4cac357467)"'],
                    "lead-again": ['Revert "Revert lane lead-c: red main"'], "lead-c": ["c: a change"]}
        self.assertEqual(s.reverts_landed(main, subjects), ["lead-revert1145", "lead-undo"])
        self.assertEqual(s.revert_of("lead-undo", subjects["lead-undo"]), "lead-c")
        self.assertEqual(s.revert_of("lead-x", ["Revert ticket 1145 (composer takes focus)"]), "")


class Dev(unittest.TestCase):
    def test_largest_skips_tests_fixtures_and_catalogues(self):
        files = [("crates/a/src/sessions.rs", 14000), ("crates/a/src/sessions/tests.rs", 20000), ("crates/a/tests/x.rs", 9000),
                 ("web/src/i18n/areas/settings.ts", 3000), ("web/src/App.tsx", 2500), ("README.md", 9000)]
        self.assertEqual(s.largest(files), ([("crates/a/src/sessions.rs", 14000), ("web/src/App.tsx", 2500)], 2))

    def test_shared_files_need_two_lanes(self):
        self.assertEqual(s.shared_files({"a": ["x", "y"], "b": ["y"], "c": ["z"]}), {"y": ["a", "b"]})

    def test_a_landed_or_carried_branch_is_not_an_open_lane(self):
        today, at = "2026-11-28", "2026-11-28T08:00:00+10:00"
        branches = [("built-today", "s1", today, at),
                    ("merged-today", "s2", today, at),  # a squash merge leaves its commits outside main
                    ("merged-after-github-updated-it", "s3", today, at),
                    ("used-again-after-its-merge", "s4", today, "2026-11-28T12:00:00+10:00"),
                    ("closed-today", "s9", today, at),
                    ("open-pr-from-yesterday", "s5", "2026-11-27", "2026-11-27T20:00:00+10:00"),
                    ("idle-since-yesterday", "s6", "2026-11-27", "2026-11-27T20:00:00+10:00"),
                    ("lower", "s7", today, at), ("upper", "s8", today, at),  # upper is built on lower
                    ("a-reviewers-copy-of-upper", "s8", today, at)]
        pr = lambda state, name, head, merged=None: dict(state=state, headRefName=name, headRefOid=head, mergedAt=merged)  # noqa: E731
        prs = [pr("MERGED", "merged-today", "s2", "2026-11-27T23:00:00Z"),
               pr("MERGED", "merged-after-github-updated-it", "another", "2026-11-27T23:00:00Z"),  # 09:00 local, after the commit
               pr("MERGED", "used-again-after-its-merge", "older", "2026-11-28T00:00:00Z"),  # 10:00 local, before the commit
               pr("CLOSED", "closed-today", "s9"),
               pr("OPEN", "open-pr-from-yesterday", "s5"), pr("OPEN", "upper", "s8")]
        contains = lambda a, b: a == b or (a, b) == ("s7", "s8")  # noqa: E731
        self.assertEqual(s.live_lanes(branches, prs, today, contains),
                         ["built-today", "open-pr-from-yesterday", "upper", "used-again-after-its-merge"])
        # No pull request list (gh could not say): the old reading, less what another branch carries. Never fewer than with it.
        self.assertEqual(s.live_lanes(branches, [], today, contains),
                         ["a-reviewers-copy-of-upper", "built-today", "closed-today", "merged-after-github-updated-it", "merged-today",
                          "used-again-after-its-merge"])

    def test_the_dev_run_times_the_pr_gates_rust_tests(self):
        """The test stage is the PR gate's own nextest run; the retired local gate's scripts are named nowhere."""
        self.assertEqual(s.TEST_STAGE, ["cargo", "nextest", "run", "--workspace", "--config-file", "scripts/nextest.toml"])
        root = s.ROOT
        files = [p for p in (root / "scripts/measure").rglob("*") if p.is_file()] + [root / x for x in (
            "scripts/nextest.toml", "scripts/raw-literal-ratchet.sh", ".github/scripts/web-core.sh", ".gitattributes",
            "crates/nunchiro-core/src/http/browser_tests.rs")]
        for old in ("cargo-test-gate.sh", "BUILD_LOOP", "web-smoke.sh", "bin/land", "pre_gate"):
            self.assertEqual([str(p.relative_to(root)) for p in files if p.is_file() and old in p.read_text(errors="replace")], [], old)


class Combine(unittest.TestCase):
    def test_each_figure_and_each_check_is_one_item(self):
        rows = [("f1", 1, 100), ("f2", 2, 40)]
        checks = [{"verdict": "pass"}, {"verdict": "fail"}]
        self.assertEqual(s.combine(rows, checks), 60)


class FreshWorktree(unittest.TestCase):
    """Ticket 1130 C9 (MD2): the timed run happens in a fresh worktree of HEAD, with its own target, and is cleaned up."""

    def test_runs_in_a_fresh_worktree_and_removes_it(self):
        d = tempfile.mkdtemp()
        try:
            repo = os.path.join(d, "repo")
            os.mkdir(repo)
            git = lambda *a: subprocess.run(["git", *a], cwd=repo, check=True, capture_output=True, text=True).stdout  # noqa: E731
            git("init", "-q")
            open(os.path.join(repo, "marker"), "w").close()
            git("add", "marker")
            git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "m")
            target = os.path.join(d, "target")
            cmd = ["sh", "-c", 'test -f marker && [ "$CARGO_TARGET_DIR" = "$1" ]', "sh", target]
            r = s.fresh_worktree_test(dict(os.environ), s.Path(target), root=repo, cmd=cmd)
            self.assertEqual((r["exit"], r["steps"], r["copy"]), (0, 1, False), r)
            self.assertGreaterEqual(r["seconds"], 0)
            self.assertEqual(len(git("worktree", "list").splitlines()), 1)
            r = s.fresh_worktree_test(dict(os.environ), s.Path(target), root=repo, cmd=["sh", "-c", "exit 4"])
            self.assertEqual(r["exit"], 4)
            r = s.fresh_worktree_test(dict(os.environ), s.Path(target), root=d, cmd=["true"])  # d is no repo
            self.assertNotEqual(r["exit"], 0, r)
            self.assertIn("git", r["tail"].lower(), r)
        finally:
            shutil.rmtree(d, ignore_errors=True)


class ChatOpenVerdict(unittest.TestCase):
    """p33's chatopen writes the figure only when every asked open has its chat-drawn mark."""

    def test_all_opens_marked_is_written(self):
        r, why = s.chat_open_verdict([[0.0, 120.0], [1000.0, 1080.0], [2000.0, 2100.0]], 3)
        self.assertEqual((r["median_ms"], r["n"], why), (100.0, 3, None))

    def test_a_miss_refuses(self):
        r, why = s.chat_open_verdict([[0.0, 120.0], [1000.0, None]], 2)
        self.assertEqual(r["misses"], 1)
        self.assertIn("1 opens with no chat-drawn mark", why)

    def test_fewer_opens_than_asked_refuses(self):
        _, why = s.chat_open_verdict([[0.0, 120.0]], 10)
        self.assertEqual(why, "1 marked opens of the 10 asked")


class Stream8Verdict(unittest.TestCase):
    """p33's stream8 writes the median of the repeats' worst frames, only from a whole, judged stream-8 row."""

    ROW = dict(terminals=8, painted=[8, 8, 8], worst_frame_ms=[400.0, 250.0, 1900.0], frames_valid=True,
               skipped_repeats=0)

    def test_a_whole_row_is_written(self):
        self.assertEqual(s.stream8_verdict(self.ROW), (400.0, None))

    def test_not_run_refuses(self):
        self.assertEqual(s.stream8_verdict(dict(not_run="not run: load")), (None, "not run: load"))

    def test_a_terminal_not_painted_refuses(self):
        _, why = s.stream8_verdict(dict(self.ROW, painted=[8, 7, 8]))
        self.assertIn("end markers painted [8, 7, 8]", why)

    def test_throttled_frames_or_a_skipped_repeat_refuse(self):
        self.assertIn("frames throttled", s.stream8_verdict(dict(self.ROW, frames_valid=False))[1])
        self.assertIn("1 repeats not run", s.stream8_verdict(dict(self.ROW, skipped_repeats=1))[1])


class PaintVerdict(unittest.TestCase):
    """p15's key to paint writes the paint-busy3-webkit row's p95, only when all 5 repeats ran with valid frames."""

    ROW = dict(n=250, misses=0, p95_ms=31.5, p95_per_repeat=[30.1, 31.0, 32.2, 31.4, 29.9], frames_valid=True)

    def test_a_whole_row_is_written(self):
        self.assertEqual(s.paint_verdict(self.ROW), (31.5, None))

    def test_fewer_repeats_or_throttled_frames_refuse(self):
        self.assertIn("2 repeats not run", s.paint_verdict(dict(self.ROW, p95_per_repeat=[30.0] * 3))[1])
        self.assertIn("frames throttled", s.paint_verdict(dict(self.ROW, frames_valid=False))[1])
        self.assertEqual(s.paint_verdict(dict(not_run="not run: load")), (None, "not run: load"))


class Kills(unittest.TestCase):
    """p14's memory-pressure kills: JetsamEvent reports that fall in a sample in which the core held a seat."""

    def test_only_reports_inside_a_held_sample_count(self):
        samples = [dict(t=t, seats=n) for t, n in ((0, 1), (60, 0), (120, 2))]
        reports = {"a.ips": 30.0, "b.ips": 90.0, "c.ips": 150.0, "d.ips": 500.0}
        value, hits, days = s.kills_per_day(samples, 60, reports)
        self.assertEqual(hits, ["a.ips", "c.ips"])
        self.assertEqual(days, round(180 / 86400, 2))
        self.assertEqual(s.kills_per_day([dict(t=0, seats=1)] * 1 + [dict(t=86340, seats=0)], 60, {"a": 10.0})[:2],
                         (1.0, ["a"]))

    def test_a_held_sample_counts_up_to_the_next_sample(self):
        # ps and lsof stalled: the next sample came 150 s later, not 60; the last held sample counts up to `every`
        samples = [dict(t=0, seats=1), dict(t=150, seats=0), dict(t=300, seats=1)]
        reports = {"gap.ips": 100.0, "free.ips": 200.0, "last.ips": 350.0, "after.ips": 361.0}
        self.assertEqual(s.kills_per_day(samples, 60, reports)[1], ["gap.ips", "last.ips"])

    def test_a_longer_run_takes_the_worst_day(self):
        day = 86400
        samples = [dict(t=t, seats=1) for t in range(0, 3 * day, 60)]
        self.assertEqual(s.kills_per_day(samples, 60, {"a": 1000.0})[0], 1)  # one kill in 3 days is still 1, not 0.33
        two = {"a": 1000.0, "b": 1000.0 + day - 1, "c": 2.5 * day}
        self.assertEqual(s.kills_per_day(samples, 60, two)[:2], (2, ["a", "b", "c"]))
        self.assertEqual(s.kills_per_day(samples, 60, {})[0], 0)

    def test_no_samples_gives_no_figure(self):
        self.assertEqual(s.kills_per_day([], 60, {"a": 1.0}), (None, [], 0))

    def test_report_times_come_from_the_first_line(self):
        d = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, d)
        with open(os.path.join(d, "JetsamEvent-2026-11-30-201404.ips"), "w") as f:
            f.write('{"bug_type":"298","timestamp":"2026-11-30 20:14:04.00 +1000"}\n{\n')
        with open(os.path.join(d, "JetsamEvent-bad.ips"), "w") as f:
            f.write("not json\n")
        from pathlib import Path
        self.assertEqual(s.jetsam_times(Path(d)), {"JetsamEvent-2026-11-30-201404.ips": 1796033644.0})


if __name__ == "__main__":
    unittest.main()
