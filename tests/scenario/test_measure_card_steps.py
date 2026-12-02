"""scripts/measure/card_steps.py: every scorecard step a run has not done yet, read from the files only."""
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
SCRIPT = ROOT / "scripts" / "measure" / "card_steps.py"
sys.path.insert(0, str(ROOT / "scripts" / "measure"))
import scorecard as s  # noqa: E402

DAY = "2026-12-01"
COMMIT = "abc1234def"
CMD = ["cargo", "test", "-p", "x"]


def put(d, name, doc):
    p = Path(d) / name
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(doc if isinstance(doc, str) else json.dumps(doc))


def complete(d):
    """A folder in which every step of DAY is done."""
    put(d, f"results-{DAY}.json", {"date": DAY, "commit": COMMIT, "figures": {}})
    put(d, f"dev-{DAY}.json", {})
    put(d, f"ops-{DAY}.json", {})
    put(d, f"manual-{DAY}.json", {"date": DAY, "figures": {k: {"value": 1, "evidence": "a run"} for k in s.MANUAL}})
    put(d, f"tests-{DAY}.json", {"commit": COMMIT[:9], "results": [{"cmd": CMD, "green": True}]})
    put(d, "parts.json", {"parts": [
        {"id": "p02", "checks": [{"id": "RR3", "verdict": "pass", "tests": [CMD], "evidence": "e"},
                                 {"id": "RR1", "verdict": "pass", "evidence": "e"}]},
        {"id": "p06", "counts": [{"id": "kinds", "set": ["claude", "codex"], "Nunchiro": ["claude"], "best": 2}]}]})
    put(d, "tasks.json", {"run": DAY, "tasks": {"T1": {"Nunchiro": {"driven": DAY}}, "T2": {"Nunchiro": {"driven": DAY}}}})
    put(d, f"evidence/agent-kinds-{DAY}.json", {})
    for name in ("p36-examples", "p01-integrations", "browser-live", "p32-unattended", "reach"):
        put(d, f"evidence/{name}-{DAY}.txt", "kept output")


def run(d):
    r = subprocess.run([sys.executable, "-B", str(SCRIPT), "--dir", str(d), "--date", DAY], capture_output=True, text=True)
    return r.returncode, r.stdout + r.stderr


def missing(out):
    return [ln for ln in out.splitlines() if ln.startswith("MISSING")]


class CardSteps(unittest.TestCase):
    def setUp(self):
        self.d = tempfile.mkdtemp()

    def edit(self, name, change):
        p = Path(self.d) / name
        doc = json.loads(p.read_text())
        change(doc)
        p.write_text(json.dumps(doc))

    def only_missing(self, needle):
        rc, out = run(self.d)
        self.assertEqual(rc, 1, out)
        self.assertEqual(len(missing(out)), 1, out)
        self.assertIn(needle, missing(out)[0])
        return missing(out)[0]

    def test_an_empty_folder_lists_every_step_missing(self):
        rc, out = run(self.d)
        self.assertEqual(rc, 1, out)
        self.assertEqual(len(missing(out)), len(out.splitlines()), out)
        import card_steps
        self.assertEqual(len(missing(out)), len(card_steps.STEPS))

    def test_a_complete_folder_exits_0(self):
        complete(self.d)
        rc, out = run(self.d)
        self.assertEqual((rc, missing(out)), (0, []), out)

    def test_a_results_file_of_another_day_is_missing(self):
        complete(self.d)
        os.rename(Path(self.d) / f"ops-{DAY}.json", Path(self.d) / "ops-2026-11-30.json")
        self.assertIn("scorecard.py ops", self.only_missing("ops-"))

    def test_a_manual_figure_without_evidence_is_missing(self):
        complete(self.d)
        self.edit(f"manual-{DAY}.json", lambda m: m["figures"]["idle_mib_5"].update(evidence=""))
        line = self.only_missing("idle_mib_5")
        self.assertIn("scorecard.py weigh", line)

    def test_a_test_check_green_at_another_commit_is_missing(self):
        complete(self.d)
        self.edit(f"tests-{DAY}.json", lambda t: t.update(commit="fff0000"))
        line = self.only_missing("RR3")
        self.assertIn("scorecard.py tests --target", line)
        self.assertNotIn("RR1", line)

    def test_an_empty_count_is_missing(self):
        complete(self.d)
        self.edit("parts.json", lambda p: p["parts"][1]["counts"][0].update(Nunchiro=[]))
        self.assertIn("agent-kinds.sh", self.only_missing("p06"))

    def test_absent_agent_kinds_file_is_missing(self):
        complete(self.d)
        os.remove(Path(self.d) / f"evidence/agent-kinds-{DAY}.json")
        self.only_missing("agent-kinds-")

    def test_a_task_driven_on_another_date_is_missing(self):
        complete(self.d)
        self.edit("tasks.json", lambda t: t["tasks"]["T2"]["Nunchiro"].update(driven="2026-11-25"))
        line = self.only_missing("T2")
        self.assertNotIn("T1", line)

    def test_a_kept_output_absent_is_missing(self):
        complete(self.d)
        os.remove(Path(self.d) / f"evidence/reach-{DAY}.txt")
        self.assertIn("RE1", self.only_missing("reach-"))

    def test_every_manual_figure_and_test_check_is_in_the_step_table(self):
        import card_steps
        words = set(" ".join(f"{name} {feeds}" for name, feeds, _, _ in card_steps.STEPS).replace(",", " ").split())
        self.assertEqual(s.MANUAL - words, set())
        self.assertEqual(s.TEST_CHECKS - words, set())

    def test_every_script_the_table_names_exists(self):
        import card_steps
        for _, _, cmd, _ in card_steps.STEPS:
            for path in re.findall(r"(?:scripts|tests)/[\w/.-]+\.(?:py|sh)", cmd):
                self.assertTrue((ROOT / path).is_file(), path)

    def test_it_writes_nothing(self):
        complete(self.d)
        before = sorted(p.name for p in Path(self.d).rglob("*"))
        run(self.d)
        self.assertEqual(sorted(p.name for p in Path(self.d).rglob("*")), before)


if __name__ == "__main__":
    unittest.main()
