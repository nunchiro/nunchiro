"""Every scorecard step a run has not done yet (rubric.md rule 1: not measured is 0).

Usage: card_steps.py [--dir docs/measure] [--date YYYY-MM-DD]
Prints one line per step: done or MISSING, the step, what it feeds and the command that fills it. Exit 1 while any
step is MISSING. Reads files only: it starts nothing and writes nothing. It reuses scorecard.py's own readers, so the
list cannot disagree with the judge. Tested by tests/scenario/test_measure_card_steps.py.
"""
import argparse, json, sys, time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import scorecard as s  # noqa: E402

SC = "python3 -B scripts/measure/scorecard.py"
# (step, feeds, command, done when). "done when": a file pattern under --dir (<date> is the run's date), or one of
# manual (each figure of feeds has a counted value in the newest manual-*.json), tests (no check of TEST_CHECKS is
# turned to fail by effective()), kinds (agent-kinds-<date>.json and every count with a set holds an id of it),
# tasks (every Nunchiro cell of tasks.json was driven in the file's run).
STEPS = [
    ("run", "p05 p08 p12 p14 p15 p18 script figures", f"python3 -B scripts/measure/ci-log.py, then {SC} run", "results-<date>*.json"),
    ("dev", "p26 figures", f"{SC} dev --target <throwaway dir>", "dev-<date>.json"),
    ("ops", "p27 figures, p29", f"{SC} ops --clones <throwaway dir>", "ops-<date>.json"),
    ("tests", "RR3 ST1 ST2 AC1 AC2 AC3 DS3 DS4 DE3 DE4 IN2", f"{SC} tests --target <dir>", "tests"),
    ("weigh", "idle_mib_5 idle_cpu_pct_5", f"{SC} weigh (5 real agents at their prompts)", "manual"),
    ("paint", "term_paint_p95_ms", f"{SC} paint", "manual"),
    ("stream8", "stream8_worst_frame_ms", f"{SC} stream8", "manual"),
    ("chatopen", "chat_open_5000_ms", f"{SC} chatopen", "manual"),
    ("record", "seats_lost_per_restart missed_prompts_per_1000", f"{SC} record (7 days of the owner's record)", "manual"),
    ("soak", "soak_clean_hours", "python3 -B scripts/measure/soak.py --nunchiro <RC nunchiro> --sessions 20", "manual"),
    ("memory growth", "mem_growth_24h_ratio", "a day's memory growth: the soak's run with 5 real sessions (rubric.md, Owner-run steps)", "manual"),
    ("accuracy", "delivery_missed_per_1000 state_match_pct cards_shown_pct outward_unapproved startup_cards_pct prompt_delivery_ms",
     f"{SC} accuracy --machine <alias> --remote-project <dir>", "manual"),
    ("waits", "waited_no_card_min_per_day", f"{SC} waits (1 day)", "manual"),
    ("kills", "jetsam_kills_7d", f"{SC} kills (1 day)", "manual"),
    ("bottasks", "bot_task_success_pct bot_owner_touches", f"{SC} bottasks setup, check, report (docs/measure/p35-runner.md)", "manual"),
    ("agent kinds", "p06 count, A3, EX5", "sh scripts/scenario/agent-kinds.sh, then the ids in the p06 count of parts.json", "kinds"),
    ("peer tasks", "p04 p11 p13", "drive the tasks in an isolated RC; record steps, seconds and driven in tasks.json", "tasks"),
    ("p36 examples", "XO1-XO5", "python3 -B scripts/measure/p36_examples.py --nunchiro <RC CLI>", "evidence/p36-examples-<date>.txt"),
    ("p01 integrations", "p01 rows and count, EX1-EX4", "python3 -B scripts/measure/p01_integrations.py --nunchiro <RC CLI>",
     "evidence/p01-integrations-<date>.txt"),
    ("browser live", "B2", "python3 -B tests/scenario/browser_tasks.py <RC app (debug)> <RC CLI>", "evidence/browser-live-<date>.txt"),
    ("p32 unattended", "UO1 UO2 UO4", "python3 -B scripts/measure/p32_unattended.py --nunchiro <RC CLI>", "evidence/p32-unattended-<date>.txt"),
    ("reach", "RE1-RE3", "download the RC build; keep its URL, spctl -a -vv output and the update done", "evidence/reach-<date>.txt"),
]


def load(path):
    return json.loads(path.read_text()) if path and path.is_file() else None


def newest(d, pattern):
    found = sorted(d.glob(pattern))
    return found[-1] if found else None


def gaps(feeds, done, d, day):
    """What is missing for one step: a list of names, empty when the step is done."""
    if done == "manual":
        have = s.manual_figures(load(newest(d, "manual-*.json")), day)
        return [f for f in feeds.split() if f not in have]
    parts = (load(d / "parts.json") or {}).get("parts", [])
    if done == "tests":
        res = load(newest(d, f"results-{day}*.json")) or {}
        green = s.green_commands(load(d / f"tests-{day}.json"), res.get("commit"))
        turned = [c["id"] for p in parts for c in p.get("checks", []) if s.effective(c, green)["verdict"] != c["verdict"]]
        return turned if parts else feeds.split()
    if done == "kinds":
        empty = [p["id"] for p in parts for c in p.get("counts", ()) if "set" in c and not s.count_of(c)]
        return ([] if (d / f"evidence/agent-kinds-{day}.json").is_file() else [f"agent-kinds-{day}.json"]) + empty + ([] if parts else ["parts.json"])
    if done == "tasks":
        tasks = load(d / "tasks.json")
        if not tasks:
            return ["tasks.json"]
        run = tasks.get("run")
        return [t for t, by in tasks.get("tasks", {}).items() if not run or (by.get("Nunchiro") or {}).get("driven") != run]
    pattern = done.replace("<date>", day)
    return [] if list(d.glob(pattern)) else [pattern]


def main(argv=None):
    ap = argparse.ArgumentParser(description="Every scorecard step a run has not done yet (read only).")
    ap.add_argument("--dir", default=str(s.OUT_DIR))
    ap.add_argument("--date", default=time.strftime("%Y-%m-%d"))
    a = ap.parse_args(argv)
    d, short = Path(a.dir), 0
    for name, feeds, cmd, done in STEPS:
        miss = gaps(feeds, done, d, a.date)
        short += bool(miss)
        print(f"{'MISSING' if miss else 'done   '} {name}" + (f" (missing: {', '.join(miss)})" if miss else "")
              + f"; feeds {feeds}; command: {cmd}")
    return 1 if short else 0


if __name__ == "__main__":
    sys.exit(main())
