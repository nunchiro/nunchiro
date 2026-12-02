"""Ticket 1098: the scorecard's measured figures on an isolated RC, and the scorecard page. Rubric v2 (ticket 1171):
a figure that was not measured the way docs/measure/rubric.md names scores 0, and a check that rests on a test counts
only when that test ran green in the same run (`tests`).

Usage:
  scorecard.py run [--repeats 5] [--sessions 20] [--no-build] [--out FILE]
      Builds (or reuses, --no-build) the RC bundle of startup.py, then per repeat: an install of that bundle into a fresh
      throwaway folder and its cold launch, a warm launch, the core start, idle memory and CPU of core + window + WebKit
      + holders at 0, 5 and --sessions shell sessions, sessions.json and snapshot growth, the send-to-agent latency, and
      a launch of the window on that home with its sessions and a 5,000-event conversation (the restored launch). Then
      the gate and owner-install figures from the main CI log (read only) and the locale key coverage. Writes
      docs/measure/results-<date>.json (or --out).
  scorecard.py tests [--target DIR] [--out FILE]
      Runs every command a check in parts.json names under "tests" (detached, as `dev` runs the gate's test stage) and
      writes docs/measure/tests-<date>.json: the commit, and per command whether it ended 0 with at least one test run.
      A command that names a spec file missing from web/tests is not run and not green.
  scorecard.py weigh [--secs 60] [--out FILE]
      Read only, the owner-run step for idle memory and CPU with real agent sessions: the owner's running Nunchiro
      (core, window, WebKit helpers, holders) by ps and footprint, with the number of Claude and Codex sessions it
      holds. Opens no file of the owner's home and sends the core nothing. Writes its two figures into
      docs/measure/manual-<date>.json. Run it while the agents wait at their prompts.
  scorecard.py weigh --rc [--settle 60] [--secs 60] [--no-build] [--self-test]
      The same reading on an RC of its own, for when the owner's app does not hold 5 agents: the RC bundle's core on a
      fresh NUNCHIRO_HOME with its window open, 5 real Claude seats (haiku, no MCP server, a folder Claude trusts, the
      owner's sign-ins through the real HOME, inside the config guard of v1b-full.sh) waiting at their prompts. Writes
      rc_idle_mib_5 and rc_idle_cpu_pct_5 only when 5 seats run a Claude process, the window drew its main workspace
      and the guard stayed clean. These keys are a lower bound for checking, not the rubric figure: the scorecard does
      not score them (idle_mib_5 and idle_cpu_pct_5 come only from `weigh` on the owner's app). --self-test (fixture
      agent, throwaway HOME) never writes.
  scorecard.py kills [--days 1] [--every 60] [--home DIR] | --report FILE
      Read only, p14's memory-pressure kills by the rubric's method: every --every s whether the owner's core holds a
      seat (ps and lsof; a holder with a Claude or Codex process), samples in docs/measure/kills-<date>.jsonl; then the
      JetsamEvent reports in /Library/Logs/DiagnosticReports whose time falls from a held sample to the next. After
      1 day writes jetsam_kills_7d: the kills in the worst 1-day window. The raw file keeps --every, so --report uses
      the run's own interval. --home samples another core and never writes.
  scorecard.py paint [--no-build] [--out FILE]
      p15's terminal key to paint as its anchor names it: paint.py --only echo --engines webkit --repeats 5 on the
      measure core of stream8 (3 busy fake sessions, headless WebKit, no window, no dialog). Writes term_paint_p95_ms
      only when all 5 repeats ran with unthrottled frames; exit 1 otherwise.
  scorecard.py accuracy --machine ALIAS --remote-project DIR [--project-root DIR] | --self-test
      The owner-run trial of part p34 (scripts/measure/accuracy.py, real agents on the owner's sign-ins, one Claude seat
      on a second Mac). Writes the raw records to docs/measure/accuracy-<date>.json, and the p34 trial figures and
      p33's prompt delivery time into docs/measure/manual-<date>.json only when the run is counted; a self-test never is.
  scorecard.py waits [--days 1] [--every 30] | --report FILE
      Read only, p34's field figure on the owner's own app: every --every seconds, whether each agent session's screen
      shows a dialog while the core holds no card for it. Appends each sample to docs/measure/waits-<date>.jsonl and,
      after 1 day, writes waited_no_card_min_per_day into the manual file.
  scorecard.py record [--nunchiro BIN] [--report FILE]
      Read only, p08's two field figures from the owner's own app (record.py): `nunchiro serve status --json`, whose
      record holds prompts delivered and those that needed a person, and the sessions before and after each core
      restart. Writes missed_prompts_per_1000 and seats_lost_per_restart into the manual file once the record holds 7
      days (the seats figure only when a restart fell in them).
  scorecard.py bottasks setup TASK RUN | check DIR --touches N --waiting WHAT ... | report [FILE...]
      Part p35's bot task set (bottasks.py; the coordinator's steps in docs/measure/p35-runner.md): a fresh fixture
      copy per run, each task's acceptance checked into docs/measure/bottasks-<date>.jsonl, and `report` writes
      bot_task_success_pct and bot_owner_touches into the manual file only when all ten tasks have three runs.
  scorecard.py chatopen [--repeats 10] [--no-build] [--out FILE]
      The owner-run step for p33's long-chat open. Builds (or reuses) the RC core and interact_window.py's measure app
      (MEASURE_TARGET), starts that app as a copy under its own bundle id on a fresh HOME and NUNCHIRO_HOME with 20
      sessions and the 5,000-event fixture chat (no model). The window is visible and takes the front for about a
      minute: a hidden window draws no frames. --repeats times: another session selected, then the chat's tree row,
      from the press to the page's nunchiro:chat-drawn mark. Writes chat_open_5000_ms (the median; p95, n and misses
      in its evidence) into the manual file only when every open has its mark; exit 1 otherwise.
  scorecard.py stream8 [--no-build] [--out FILE]
      The owner-run step for p33's streaming figure. Builds (or reuses) the RC core with debug assertions on (a release
      core gives its window token to the app only, peer.rs is_app; MEASURE_TARGET + "-assert") and
      runs paint.py's stream phase as the anchor table names it: 8 fake agents stream 20 MiB each into visible
      terminals of the shipped web bundle in headless WebKit, 3 repeats. Writes stream8_worst_frame_ms (the median of
      the repeats' worst frames) into the manual file only when every repeat painted all 8 end markers with
      unthrottled frames; exit 1 otherwise.
  scorecard.py dev [--target DIR] [--out FILE]
      Maintainability figures (part p26): a cold and a warm debug build of the Rust workspace in DIR (a fresh cargo
      target, removed first), the web build, the pull-request gate's Rust test stage (TEST_STAGE) on that target,
      the largest source files, and the files that two or more open lanes (local branches with a commit today or an
      open pull request, less the ones whose pull request is merged or closed; pull requests read with gh) both change. Writes docs/measure/dev-<date>.json; `page` reads the newest one.
  scorecard.py ops [--clones DIR] [--out FILE]
      Parts p27 and p29. Deploy stability from the main CI log (read only): each red episode on main (first RED to
      the next GREEN), the change failure rate over tested main tips and the minutes red; reverts landed (git log).
      Supply chain: lockfiles tracked, audit and outdated tools present (nothing is fetched: an audit that needs the
      network is reported as not run), an SBOM, and two clean clones of origin/main (scripts/update-clone.sh from a
      local bare copy) built with --locked --offline, whose nunchiro binaries are compared. Writes ops-<date>.json.
  scorecard.py fixprs [--prs FILE]
      Read only, evidence for TR3 (p12): the last 10 merged fix pull requests (gh pr list) by the rubric's rule, each
      with whether its body shows red-first proof (a named test and that test failing), and the count.
  scorecard.py merge OUT RUN...
      One results file from several runs: every value kept, median and range over all repeats (the reported range).
  scorecard.py check FIRST SECOND
      Says, per figure, whether the SECOND run's median lies in the FIRST run's range (the repeat check); exit 1 if not.
  scorecard.py page [RESULTS]
      Renders docs/measure/scorecard.html from RESULTS (default: the newest docs/measure/results-*.json),
      docs/measure/parts.json (peer and rubric scores) and docs/measure/tasks.json (the peer task table).

Isolation: every process it starts (the app copy, its core, the core of the window phase and their sessions) gets a
fresh system-temp HOME and NUNCHIRO_HOME; no NUNCHIRO_* variable is inherited; the app runs as a copy under its own
bundle id (measurelib.OwnApp). Code that reads the passwd home instead of HOME (update claims) is not redirected.
Once per launch and once per window phase it lists, with lsof, the open files of the window, its helpers (WebKit, by
responsible pid), the core and every process under the core, and fails the run if one is under ~/.nunchiro, ~/.claude
or ~/.codex; it also fails if the owner's core is not the same process at the end. lsof sees open files at that
moment only, not a file opened and closed in between. Runs before 2026-11-24 run 4 gave the window phase the real HOME.
Stops only the PIDs it started. MEASURE_TARGET (see startup.py) puts the cargo target on another disk.
Stdlib only; the pure parts are tested by tests/scenario/test_measure_scorecard.py."""
import argparse, html, json, math, os, re, shutil, socket, statistics, subprocess, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(ROOT / "scripts/scenario"))

OUT_DIR = ROOT / "docs/measure"
SHOTS = OUT_DIR / "shots"
# The main CI log (scripts/measure/ci-log.py: Actions runs on main and owner installs) lives in the main checkout's
# .scratch (a worktree shares its git common dir).
_COMMON = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "--path-format=absolute", "--git-common-dir"],
                         capture_output=True, text=True).stdout.strip()
CI_LOG = Path(os.environ.get("MEASURE_CI_LOG") or Path(_COMMON or ROOT / ".git").parent / ".scratch/fable/ci-main.log")
OWNER_HOME = Path.home() / ".nunchiro"
# The owner's folders a run must never open: the Nunchiro home and the agents' own settings (read through HOME).
OWNER_DIRS = [OWNER_HOME, Path.home() / ".claude", Path.home() / ".codex"]
LANGS = ("ko", "ja", "zh-Hans", "zh-Hant", "es", "fr", "pt")

RUBRIC = 2  # docs/measure/rubric.md; v1 is rubric-v1.md. A results file without "rubric": 2 was measured the v1 way.
# Anchors: (100 at, 0 at). The same table, with each anchor's source, is in docs/measure/rubric.md; change both together.
ANCHORS = {
    "launch_restored_s": (0.3, 1.5), "launch_cold_s": (1.0, 3.5), "core_start_s": (0.1, 2.0), "term_paint_p95_ms": (16, 50),
    "idle_cpu_pct_5": (0.3, 3.0), "idle_mib_5": (150, 600), "mib_per_session": (1, 20), "sessions_json_kib_per_session": (1, 50),
    "snapshot_kib_per_session": (2, 50), "installs_ok_pct": (100, 0), "owner_installs_landed_pct": (100, 0),
    "gate_green_pct": (100, 70), "gate_median_min": (5, 30), "locale_coverage_pct": (100, 80),
    "build_cold_min": (3, 20), "build_warm_s": (15, 180), "web_build_s": (15, 120), "test_stage_min": (3, 20),
    "largest_file_lines": (2000, 15000), "files_over_2000": (0, 20), "shared_files_open_lanes": (0, 10),
    "change_failure_pct": (5, 30), "restore_median_min": (60, 1440),
    # p08 field figures (1 day)
    "seats_lost_per_restart": (0, 1), "missed_prompts_per_1000": (0, 5), "soak_clean_hours": (24, 0),
    # p14 field figure: low-memory kills per day while the core held a seat (the key keeps its old name); 0-point 3 per
    # 7 days, the same rate as before the 1-day field window
    "jetsam_kills_7d": (0, 0.43),
    # p33 real-use speed and weight
    "chat_open_5000_ms": (100, 1000), "stream8_worst_frame_ms": (200, 2000), "mem_growth_24h_ratio": (1.0, 1.5),
    "prompt_delivery_ms": (1000, 10000),
    # p34 multi-agent accuracy (trial)
    "delivery_missed_per_1000": (0, 5), "state_match_pct": (100, 90), "cards_shown_pct": (100, 95), "outward_unapproved": (0, 1),
    "startup_cards_pct": (100, 95), "waited_no_card_min_per_day": (0, 12),
    # p35 bot quality
    "bot_task_success_pct": (100, 0), "bot_owner_touches": (0, 3), "first_pass_review_pct": (100, 50),
}
# Which figures make each number part (rubric.md, "Parts and methods").
NUMBER_PARTS = {
    "p05": ["installs_ok_pct", "owner_installs_landed_pct"],
    "p08": ["seats_lost_per_restart", "missed_prompts_per_1000", "soak_clean_hours", "gate_green_pct"],
    "p12": ["gate_green_pct", "gate_median_min"],
    "p14": ["idle_cpu_pct_5", "idle_mib_5", "mib_per_session", "sessions_json_kib_per_session", "snapshot_kib_per_session",
            "jetsam_kills_7d"],
    "p15": ["launch_restored_s", "launch_cold_s", "core_start_s", "term_paint_p95_ms"],
    "p18": ["locale_coverage_pct"],
    "p26": ["build_cold_min", "build_warm_s", "web_build_s", "test_stage_min", "gate_median_min",
            "largest_file_lines", "files_over_2000", "shared_files_open_lanes"],
    "p27": ["change_failure_pct", "restore_median_min"],
    "p33": ["chat_open_5000_ms", "stream8_worst_frame_ms", "mem_growth_24h_ratio", "prompt_delivery_ms"],
    "p34": ["delivery_missed_per_1000", "state_match_pct", "cards_shown_pct", "outward_unapproved", "startup_cards_pct",
            "waited_no_card_min_per_day"],
    "p35": ["bot_task_success_pct", "bot_owner_touches", "first_pass_review_pct"],
}
# Figures no script measures yet (rubric.md, "Owner-run steps"): read from docs/measure/manual-<date>.json, where each
# carries its evidence; without an entry they are "not measured" and score 0.
MANUAL = {"term_paint_p95_ms", "idle_cpu_pct_5", "idle_mib_5", "seats_lost_per_restart", "missed_prompts_per_1000",
          "soak_clean_hours", "jetsam_kills_7d", *NUMBER_PARTS["p33"], *NUMBER_PARTS["p34"], "bot_task_success_pct", "bot_owner_touches"}
# Figures of `run` whose method changed in v2: a v1 results file's value of them is not scored.
V2_RUN = {"mib_per_session"}
# Checks whose wording rests on a test or spec: pass or partial only when a command named under the check's "tests"
# ran green in this run (scorecard.py tests), at the commit the results were measured on.
TEST_CHECKS = {"RR3", "ST1", "ST2", "AC1", "AC2", "AC3", "DS3", "DS4", "DE3", "DE4", "IN2"}
SOURCE = re.compile(r"\.(rs|ts|tsx|css|py|sh)$")
NOT_SOURCE = re.compile(r"(^|/)(tests?|fixtures)/|_tests?\.rs$|/tests\.rs$|\.spec\.ts$|\.test\.m?[jt]sx?$|(^|/)i18n/areas/")


def points(value, best, worst):
    """Linear score between the 0 point and the 100 point, clamped; works for lower-is-better and higher-is-better."""
    if value is None:
        return 0
    return round(max(0.0, min(1.0, (value - worst) / (best - worst))) * 100)


def mean_known(values):
    known = [v for v in values if v is not None]
    return round(statistics.mean(known)) if known else 0


def stats(values):
    vals = [v for v in values if v is not None]
    if not vals:
        return dict(median=None, min=None, max=None, n=0, values=values)
    return dict(median=round(statistics.median(vals), 3), min=round(min(vals), 3), max=round(max(vals), 3), n=len(vals), values=values)


def log_start(text):
    """The date of the main CI log's first line, from the "# first day" line ci-log.py writes first; None without it."""
    import datetime
    m = re.match(r"# first day (\d{4}-\d\d-\d\d)\n", text)
    return datetime.date.fromisoformat(m[1]) if m else None


def parse_main_log(text, runs=30, installs=20):
    """Gate runs ("testing <sha>" then "GREEN|RED <sha>") with their minutes, and what became of each of the last
    `installs` green runs on the owner's app: installed when an owner install of its commit is recorded, failed when
    only a failed one is, skipped otherwise (a wait, or nobody tried). landed_pct needs all `installs` green runs.
    A run that crosses midnight adds 24 h. An INFRA run (ci-log.py: no runner was given) is neither green nor red, only
    counted in infra. Lines of other kinds are ignored."""
    def secs(hms):
        h, m, s = map(int, hms.split(":"))
        return h * 3600 + m * 60 + s
    gates, pending, inst, infra = [], {}, {}, 0
    for line in text.splitlines():
        m = re.match(r"^\d\d:\d\d:\d\d INFRA ([0-9a-f]{40})\b", line)
        if m:
            pending.pop(m[1], None)
            infra += 1
            continue
        m = re.match(r"^(\d\d:\d\d:\d\d) testing ([0-9a-f]{40})$", line)
        if m:
            pending[m[2]] = secs(m[1])
            continue
        m = re.match(r"^(\d\d:\d\d:\d\d) (GREEN|RED) ([0-9a-f]{40})\b", line)
        if m and m[3] in pending:
            d = secs(m[1]) - pending.pop(m[3])
            gates.append(dict(sha=m[3][:9], commit=m[3], verdict=m[2], minutes=round((d + 86400 if d < 0 else d) / 60, 1)))
            continue
        m = re.match(r"^\d\d:\d\d:\d\d owner (?:install|build of) ([0-9a-f]{40})[: ](.*)$", line)
        if m:
            if "installed" in m[2] or "FAILED" in m[2] and inst.get(m[1]) != "installed":
                inst[m[1]] = "installed" if "installed" in m[2] else "failed"
    last = gates[-runs:]
    li = [inst.get(g["commit"], "skipped") for g in gates if g["verdict"] == "GREEN"][-installs:]
    green = sum(g["verdict"] == "GREEN" for g in last)
    return dict(runs=len(last), green=green, infra=infra, green_pct=round(100 * green / len(last), 1) if last else None,
                median_min=statistics.median([g["minutes"] for g in last]) if last else None,
                min_min=min((g["minutes"] for g in last), default=None), max_min=max((g["minutes"] for g in last), default=None),
                installs=dict(n=len(li), installed=li.count("installed"), skipped=li.count("skipped"), failed=li.count("failed"),
                              landed_pct=round(100 * li.count("installed") / len(li), 1) if len(li) == installs else None))


def within(first, second):
    """{figure: (second median, first min, first max, inside)} for the figures both runs have."""
    out = {}
    for k, a in first["figures"].items():
        b = second["figures"].get(k)
        if b and None not in (a["min"], a["max"], b["median"]):
            out[k] = (b["median"], a["min"], a["max"], a["min"] <= b["median"] <= a["max"])
    return out


def parse_deploys(text, start=None):
    """Red episodes on main from the main CI log: from the first RED after green to the next GREEN. The log has times
    only; a time earlier than the one before it starts a new day (shortcut: a gap of more than a day is not seen; the
    log is read in one sitting by its owner's loop, so gaps are hours). Infra reds ("red at ... no named failure") are
    not change failures, and an INFRA run (no runner was given) is not a tested tip either: counted in infra only."""
    day, last, tested, episodes, open_, culprits, infra = 0, None, 0, [], None, set(), 0
    import datetime
    label = lambda d, hh, mm: f"{(start + datetime.timedelta(days=d)).isoformat() if start else f'day {d}'} {hh}:{mm}"  # noqa: E731
    for line in text.splitlines():
        c = re.match(r"^\d\d:\d\d:\d\d culprit ([0-9a-f]{40})", line)
        if c:
            culprits.add(c[1][:9])
        m = re.match(r"^(\d\d):(\d\d):(\d\d) (testing|GREEN|RED|INFRA) ([0-9a-f]{40})", line)
        if not m:
            continue
        t = int(m[1]) * 3600 + int(m[2]) * 60 + int(m[3])
        if last is not None and t < last:
            day += 1
        last = t
        at = day * 86400 + t
        if m[4] == "testing":
            tested += 1
        elif m[4] == "INFRA":
            tested, infra = tested - 1, infra + 1
        elif m[4] == "RED" and open_ is None:
            open_ = dict(sha=m[5][:9], red_at=label(day, m[1], m[2]), t=at)
        elif m[4] == "GREEN" and open_ is not None:
            episodes.append(dict(sha=open_["sha"], red_at=open_["red_at"], green_at=label(day, m[1], m[2]),
                                 minutes=round((at - open_["t"]) / 60)))
            open_ = None
    mins = [e["minutes"] for e in episodes]
    # A change failure is a landing that broke main: a culprit lane, or a red episode with none named.
    failures = max(len(episodes) + (open_ is not None), len(culprits))
    return dict(tested=tested, infra=infra, episodes=episodes, still_red=open_ is not None, culprits=sorted(culprits), failures=failures,
                change_failure_pct=round(100 * failures / tested, 1) if tested else None,
                restore_median_min=statistics.median(mins) if mins else None, restore_max_min=max(mins, default=None))


# A revert lane: the retired local gate's fable-revert-<lane>, GitHub's revert-<n>-<branch> and a lead's lead-revert<ticket>
# (ticket 1157).
REVERT_LANE = re.compile(r"^(?:fable-revert-|revert-\d+-|lead-revert-?)(.+)$")
REVERT_SUBJECT = re.compile(r'^Revert (?!"Revert )')  # git's default subject; a revert of a revert lands the change again


def attempts(runs, fetch):
    """One row per attempt. "gh run list" gives a run's last attempt only; fetch(run id, n) gives an earlier one (the
    REST attempts endpoint), so a failed attempt stays a red gate run when its rerun is green."""
    out = []
    for r in runs:
        for n in range(1, r.get("attempt") or 1):
            a = fetch(r["databaseId"], n)
            out.append(dict(r, attempt=n, status=a["status"], conclusion=a["conclusion"], startedAt=a["run_started_at"], updatedAt=a["updated_at"]))
        out.append(r)
    return out


def revert_of(lane, subjects=()):
    """What a landed lane reverts, or None when it is no revert. Its name says so (REVERT_LANE), or every commit of its
    own is a revert (subject 'Revert ...'); git's `Revert "Merge lane <lane> (...)"` names the lane, else "" (unknown)."""
    m = REVERT_LANE.match(lane)
    if m:
        return m[1]
    if subjects and all(REVERT_SUBJECT.match(x) for x in subjects):
        named = re.match(r'Revert "Merge lane (\S+) ', subjects[0])
        return named[1] if named else ""
    return None


def lane_subjects(since=None):
    """{lane: [own commit subjects]} for the first-parent "Merge lane" merges on origin/main (since a date)."""
    out = {}
    args = ["--since", since] if since else []
    for line in git("log", "origin/main", "--first-parent", "--merges", *args, "--format=%H %s").splitlines():
        sha, subject = line.split(" ", 1)
        m = re.match(r"Merge lane (\S+) \(", subject)
        if m:
            out[m[1]] = git("log", "--no-merges", "--format=%s", f"{sha}^1..{sha}^2").splitlines()
    return out


def reverts_landed(main_subjects, subjects=None):
    """The reverts among the first-parent commit subjects of origin/main: a "Merge lane" merge whose lane is a revert
    (revert_of; subjects: {lane: own commit subjects}), named by its lane, or a squashed pull request with git's revert
    subject (GitHub's Revert button), named by its subject."""
    out = []
    for s in main_subjects:
        m = re.match(r"Merge lane (\S+) \(", s)
        if m and revert_of(m[1], (subjects or {}).get(m[1], ())) is not None or not m and REVERT_SUBJECT.match(s):
            out.append(m[1] if m else s)
    return out


# TR3 (p12): a merged pull request is a fix when its title has one of these words or its body a "Red first" line; it
# shows red-first proof when the text from its first line that starts with "Red first" to the next heading names a test
# and says it failed (docs/measure/rubric.md p12).
FIX_TITLE = re.compile(r"\b(fix|fixes|fixed|fixing|flake|flakes|flaky|race|races)\b", re.I)
RED_FIRST = re.compile(r"^\W*red[- ]first\b", re.I | re.M)
RED_FIRST_PART = re.compile(r"^\W*red[- ]first\b.*?(?=^#|\Z)", re.I | re.M | re.S)
TEST_NAME = re.compile(r"\btest_\w+|`[\w-]+[-_][\w-]+`|\b\w+\.(?:spec|test)\.[jt]sx?\b|\btests?/\S+|\b\w+::\w+")
FAILED = re.compile(r"\bfail(?:s|ed|ing)?\b|panicked|AssertionError", re.I)
# A fail word right after one of these ("did not fail", "would fail", "0 tests failed") or before ": 0" says it passed.
NOT_FAILED = re.compile(r"^(?:not|no|never|would|can|0|\w+n't)$", re.I)


def failed_in(text):
    for m in FAILED.finditer(text):
        before = re.findall(r"[\w']+", text[:m.start()].rsplit("\n", 1)[-1])[-3:]
        if not any(NOT_FAILED.match(w) for w in before) and not re.match(r"\s*:\s*0\b", text[m.end():]):
            return True
    return False


def fix_prs(prs, n=10):
    """The last n merged fix pull requests (gh pr list --json number,title,body,mergedAt), newest first, each with
    red_first: its "Red first" part names a test and says it failed."""
    fixes = sorted((p for p in prs if p.get("mergedAt") and (FIX_TITLE.search(p["title"]) or RED_FIRST.search(p.get("body") or ""))),
                   key=lambda p: p["mergedAt"], reverse=True)[:n]
    return [dict(number=p["number"], title=p["title"], mergedAt=p["mergedAt"],
                 red_first=red_first(p.get("body") or "")) for p in fixes]


def red_first(body):
    m = RED_FIRST_PART.search(body)
    return bool(m and TEST_NAME.search(m[0]) and failed_in(m[0]))


def fixprs_cmd(a):
    prs = json.loads(Path(a.prs).read_text()) if a.prs else json.loads(subprocess.run(
        ["gh", "pr", "list", "--repo", os.environ.get("MEASURE_REPO") or "nunchiro/nunchiro", "--state", "merged",
         "--limit", "300", "--json", "number,title,body,mergedAt"], capture_output=True, text=True, check=True).stdout)
    rows = fix_prs(prs)
    for r in rows:
        print(f"#{r['number']} {r['mergedAt'][:10]} {'red-first' if r['red_first'] else 'NO proof '} {r['title']}")
    print(f"TR3: {sum(r['red_first'] for r in rows)} of {len(rows)} show red-first proof (pass: 8 of 10)")


def largest(paths_lines, limit=2000):
    """(top 5 [(path, lines)], count over limit) for source files that are not tests, fixtures or i18n catalogues."""
    src = sorted(((p, n) for p, n in paths_lines if SOURCE.search(p) and not NOT_SOURCE.search(p)), key=lambda x: -x[1])
    return src[:5], sum(n > limit for _, n in src)


def shared_files(lanes):
    """{path: [lane, ...]} for the paths two or more lanes change."""
    by = {}
    for lane, files in lanes.items():
        for f in files:
            by.setdefault(f, []).append(lane)
    return {f: sorted(ls) for f, ls in sorted(by.items()) if len(ls) > 1}


def git(*args):
    return subprocess.run(["git", "-C", str(ROOT), *args], capture_output=True, text=True).stdout


def live_lanes(branches, prs, today, contains):
    """The names of the open lanes among local branches [(name, tip, day and time of the tip's commit)]. Open: a commit
    today, or an open pull request. Not open: its pull request is merged or closed (the tip is that pull request's
    head, or a pull request of that name was merged after the tip's commit; a squash merge leaves the branch's own
    commits outside main), or another open branch carries it (`contains(a, b)`: commit a is b or an ancestor of b):
    a lane built on another, or a reviewer's copy, is the same line of work, and its files are not changed twice."""
    import datetime
    when = lambda x: datetime.datetime.fromisoformat(x.replace("Z", "+00:00"))  # noqa: E731
    has_pr = {p["headRefName"] for p in prs if p["state"] == "OPEN"}
    landed = {p["headRefOid"] for p in prs if p["state"] != "OPEN"}
    merged = {}
    for p in prs:
        if p["state"] == "MERGED":
            merged[p["headRefName"]] = max(when(p["mergedAt"]), merged.get(p["headRefName"], when(p["mergedAt"])))
    live = sorted(((n not in has_pr, n, tip) for n, tip, day, at in branches if n in has_pr or day == today
                   and tip not in landed and not (n in merged and when(at) <= merged[n])))
    return sorted(n for i, (_, n, tip) in enumerate(live)
                  if not any(j != i and contains(tip, other) and (tip != other or j < i) for j, (_, _, other) in enumerate(live)))


def open_lanes():
    """{branch: changed files} of the open lanes (live_lanes) among the local branches that origin/main does not
    contain. The pull requests are read with gh (read only); when gh cannot say, no branch counts as landed.
    shortcut: the newest 300 pull requests, so an older landed branch with a commit today reads open; raise the limit
    when that is seen.
    shortcut: two branches that both carry a third lane's commits (a reviewer's merge of it beside a lane built on it)
    still show that lane's files as shared: worse, never better; compare their own commits pair by pair if it hides
    the real figure."""
    refs = [line.split(" ") for line in git("for-each-ref", "refs/heads", "--format=%(refname:short) %(objectname) %(committerdate:short) %(committerdate:iso-strict)").splitlines()]
    r = subprocess.run(["gh", "pr", "list", "--repo", os.environ.get("MEASURE_REPO") or "nunchiro/nunchiro", "--state", "all", "--limit", "300",
                        "--json", "state,headRefName,headRefOid,mergedAt"], capture_output=True, text=True)
    contains = lambda a, b: a == b or subprocess.run(["git", "-C", str(ROOT), "merge-base", "--is-ancestor", a, b]).returncode == 0  # noqa: E731
    names = live_lanes([x for x in refs if git("rev-list", "-1", f"origin/main..{x[0]}").strip()], json.loads(r.stdout) if r.returncode == 0 else [],
                       time.strftime("%Y-%m-%d"), contains)
    return {n: [f for f in git("diff", "--name-only", git("merge-base", "origin/main", n).strip(), n).splitlines() if f] for n in names}


MARK = ".scorecard-owned"


def own_folder(path):
    """A folder this script may empty: a new path (made here, with a marker file), or one holding the marker from an
    earlier run of this script. Refused: a link, /, a home, any folder above a home or above this checkout, the owner's
    Nunchiro home or anything in it, any git checkout, this checkout and its target. Returns the empty folder."""
    raw = Path(path).expanduser()
    p = raw.resolve()
    home, root = Path.home().resolve(), ROOT.resolve()
    why = ("is a link" if raw.is_symlink() else
           "is / or a top folder" if len(p.parts) < 3 else
           "is a home or above one" if home.is_relative_to(p) else
           "is this checkout or above it" if root.is_relative_to(p) else
           "is this checkout's target" if p == root / "target" else
           "is in the owner's Nunchiro home" if p.is_relative_to(OWNER_HOME.resolve()) else
           "is a git checkout" if (p / ".git").exists() else None)
    if why:
        raise SystemExit(f"refused: {p} {why}")
    if p.exists():
        if not (p / MARK).is_file():
            raise SystemExit(f"refused: {p} exists and was not made by scorecard.py (no {MARK} in it)")
        shutil.rmtree(p)
    p.mkdir(parents=True)
    (p / MARK).write_text("Made by scripts/measure/scorecard.py, which may empty this folder on its next run.\n")
    return p


# The pull-request gate's Rust test stage (.github/workflows/ci.yml runs it from an archive, split over runners).
TEST_STAGE = ["cargo", "nextest", "run", "--workspace", "--config-file", "scripts/nextest.toml"]


def outside_holder(cmd, env, timeout=3600):
    """(seconds, exit code, output) of cmd run with launchd as its parent: a double fork, so no Nunchiro holder is
    above it (crates/nunchiro-core/src/peer.rs under_holder walks the parents; 29 holder tests fail inside a session).
    The run is bounded by timeout (exit 124); the waiting side polls its result file."""
    box = Path(tempfile.mkdtemp(prefix="ns-detach-"))
    t0 = time.monotonic()
    pid = os.fork()
    if pid == 0:
        try:
            os.setsid()
            if os.fork():
                os._exit(0)
            with open(box / "out", "wb") as f:
                try:
                    rc = subprocess.run(cmd, cwd=ROOT, env=env, stdin=subprocess.DEVNULL, stdout=f, stderr=subprocess.STDOUT,
                                        timeout=timeout).returncode
                except subprocess.TimeoutExpired:
                    rc = 124
            (box / "rc.tmp").write_text(str(rc))
            os.replace(box / "rc.tmp", box / "rc")
        finally:
            os._exit(0)
    os.waitpid(pid, 0)
    while not (box / "rc").exists():
        if time.monotonic() - t0 > timeout + 120:
            raise SystemExit(f"the detached run gave no result in {timeout + 120} s; its output is in {box}")
        time.sleep(2)
    out = (box / "out").read_text(errors="replace")
    rc = int((box / "rc").read_text())
    shutil.rmtree(box, ignore_errors=True)
    return round(time.monotonic() - t0, 1), rc, out


# Ticket 1130 C9 (MD2 evidence): one setup-free command in a fresh worktree; a small targeted test, cold build included.
MD2_CMD = ["sh", "scripts/test.sh", "cargo", "test", "-p", "nunchiro", "--test", "version"]


def fresh_worktree_test(env, target, root=ROOT, cmd=MD2_CMD):
    """MD2: seconds from `git worktree add` of HEAD to the end of cmd run in it (its own empty CARGO_TARGET_DIR), and
    cmd's exit code. The worktree is removed after."""
    wt = Path(tempfile.mkdtemp(prefix="ns-md2-")) / "wt"
    shutil.rmtree(target, ignore_errors=True)
    t0 = time.monotonic()
    try:
        # A failed worktree add is recorded like a failed cmd, so the other dev figures are kept.
        p = subprocess.run(["git", "worktree", "add", "--detach", "-q", str(wt), "HEAD"], cwd=root, capture_output=True, text=True)
        if p.returncode == 0:
            p = subprocess.run(cmd, cwd=wt, env=dict(env, CARGO_TARGET_DIR=str(target)), capture_output=True, text=True)
        secs = round(time.monotonic() - t0, 1)
    finally:
        subprocess.run(["git", "worktree", "remove", "--force", str(wt)], cwd=root, capture_output=True)
        shutil.rmtree(wt.parent, ignore_errors=True)
    return dict(seconds=secs, exit=p.returncode, steps=1, copy=False, command=" ".join(cmd), tail=(p.stdout + p.stderr)[-300:] if p.returncode else "")


def timed(cmd, env, cwd=ROOT):
    t0 = time.monotonic()
    p = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True)
    return round(time.monotonic() - t0, 1), p


def dev_cmd(a):
    from lib import clean_env
    env = {k: v for k, v in clean_env().items() if not k.startswith("NUNCHIRO_")}
    target = own_folder(a.target)
    env.update(CARGO_TARGET_DIR=str(target))
    load0 = round(os.getloadavg()[0], 2)
    cold, p = timed(["cargo", "build", "--workspace"], env)
    if p.returncode:
        raise SystemExit(f"cold build failed: {p.stderr[-800:]}")
    # A warm rebuild after a one-file change in the core crate (the file most lanes touch is in it).
    touched = ROOT / "crates/nunchiro-core/src/lib.rs"
    os.utime(touched)
    warm, p = timed(["cargo", "build", "--workspace"], env)
    web, pw = timed(["pnpm", "--filter", "nunchiro-web", "build"], env)
    md2 = fresh_worktree_test(env, target / "md2")
    tests, test_rc, test_out = outside_holder(TEST_STAGE, env)
    summary = next((l for l in reversed(test_out.splitlines()) if "Summary" in l or "test result" in l), "")
    files = [(p, int(n)) for n, p in (l.split(None, 1) for l in subprocess.run(
        "git ls-files -z | xargs -0 wc -l", shell=True, cwd=ROOT, capture_output=True, text=True).stdout.splitlines()
        if l.strip() and not l.strip().endswith(" total"))]
    top, over = largest(files)
    lanes = open_lanes()
    shared = shared_files(lanes)
    out = dict(date=time.strftime("%Y-%m-%d %H:%M"), commit=git("rev-parse", "--short", "HEAD").strip(), load=[load0, round(os.getloadavg()[0], 2)],
               figures=dict(build_cold_min=round(cold / 60, 2), build_warm_s=warm, web_build_s=web if pw.returncode == 0 else None,
                            test_stage_min=round(tests / 60, 2), largest_file_lines=top[0][1] if top else None,
                            files_over_2000=over, shared_files_open_lanes=len(shared)),
               test_stage=dict(exit=test_rc, summary=summary.strip(), run="detached: launchd is its parent, no Nunchiro holder above it"), largest_files=top, open_lanes={k: len(v) for k, v in lanes.items()},
               shared=shared, warm_touch=str(touched.relative_to(ROOT)), md2=md2)
    path = Path(a.out) if a.out else OUT_DIR / f"dev-{time.strftime('%Y-%m-%d')}.json"
    path.write_text(json.dumps(out, indent=1) + "\n")
    print(json.dumps(out["figures"]), out["test_stage"], f"wrote {path}")


def ops_cmd(a):
    out = dict(date=time.strftime("%Y-%m-%d %H:%M"), commit=git("rev-parse", "--short", "origin/main").strip())
    log = CI_LOG.read_text() if CI_LOG.is_file() else ""
    start = log_start(log)
    deploy = parse_deploys(log, start)
    since = start and start.isoformat()
    deploy["reverts_landed"] = reverts_landed(git("log", "origin/main", "--first-parent", *(["--since", since] if since else []),
                                                  "--format=%s").splitlines(), lane_subjects(since)) if start else None
    out["deploy"] = deploy
    have = lambda *cmd: subprocess.run(list(cmd), capture_output=True).returncode == 0  # noqa: E731
    sup = dict(tools={"cargo audit": have("cargo", "audit", "--version"), "cargo outdated": have("cargo", "outdated", "--version"),
                      "cargo deny": have("cargo", "deny", "--version")},
               not_run="pnpm audit and pnpm outdated send the package list to the npm registry; cargo audit needs the RustSec database from the network: not run (offline-safe rule)",
               lockfiles=[f for f in ("Cargo.lock", "app/src-tauri/Cargo.lock", "pnpm-lock.yaml") if git("ls-files", f).strip()],
               sbom_files=[f for f in git("ls-files").splitlines() if re.search(r"sbom|cyclonedx|spdx", f, re.I)],
               dependabot=bool(git("ls-files", ".github/dependabot.yml", "renovate.json").strip()))
    meta = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--offline"], cwd=ROOT, capture_output=True, text=True)
    if meta.returncode == 0:
        pk = json.loads(meta.stdout)["packages"]
        names = {}
        for p in pk:
            names.setdefault(p["name"], set()).add(p["version"])
        sup.update(rust_packages=len(pk), rust_duplicate_names=sum(len(v) > 1 for v in names.values()))
    lock = (ROOT / "pnpm-lock.yaml").read_text()
    sup["npm_packages"] = len(re.findall(r"^  '?[@a-z0-9][^:\n]*@[0-9][^:\n]*'?:\s*$", lock.split("\nsnapshots:")[0], re.M))
    if a.clones:
        sup["clean_clone"] = clean_clone_build(Path(a.clones))
    out["supply"] = sup
    path = Path(a.out) if a.out else OUT_DIR / f"ops-{time.strftime('%Y-%m-%d')}.json"
    path.write_text(json.dumps(out, indent=1) + "\n")
    print(json.dumps(dict(deploy={k: v for k, v in deploy.items() if k != "episodes"}, clean=sup.get("clean_clone"))), f"wrote {path}")


def clean_clone_build(base):
    """Two clones of origin/main through scripts/update-clone.sh (taken from origin/main when this checkout lacks it),
    from a local bare copy (no network, no keychain), each built with cargo --release --locked --offline -p nunchiro
    in its own target; the two binaries' sha256 are compared."""
    import hashlib
    base = own_folder(base)
    script = ROOT / "scripts/update-clone.sh"
    if not script.is_file():
        script = base / "update-clone.sh"
        script.write_text(git("show", "origin/main:scripts/update-clone.sh"))
    bare = base / "main.git"
    subprocess.run(["git", "init", "-q", "--bare", str(bare)], check=True)
    subprocess.run(["git", "-C", str(ROOT), "push", "-q", str(bare), "origin/main:refs/heads/main"], check=True)
    env = {k: v for k, v in os.environ.items() if not k.startswith("NUNCHIRO_")}
    res = {}
    for side in ("a", "b"):
        d = base / side
        c = subprocess.run(["sh", str(script), str(d)], env=dict(env, NUNCHIRO_UPDATE_REPO=str(bare)), capture_output=True, text=True)
        if c.returncode:
            return dict(error=f"update-clone.sh: {c.stderr.strip()[-300:]}")
        secs, p = timed(["cargo", "build", "--release", "--locked", "--offline", "-p", "nunchiro"], dict(env, CARGO_TARGET_DIR=str(d / "target")), cwd=d)
        if p.returncode:
            return dict(error=f"build {side}: {p.stderr.strip()[-400:]}")
        res[side] = dict(commit=c.stdout.strip()[:9], build_min=round(secs / 60, 2),
                         sha256=hashlib.sha256((d / "target/release/nunchiro").read_bytes()).hexdigest())
    res["same_binary"] = res["a"]["sha256"] == res["b"]["sha256"]
    return res


def merge(runs):
    """Several runs as one: values joined per figure, counts summed, the owner check failing if any run's did."""
    first = runs[0]
    out = dict(first, date=" / ".join(r["date"] for r in runs), repeats=sum(r["repeats"] for r in runs),
               load=[min(r["load"][0] for r in runs), max(r["load"][1] for r in runs)],
               figures={k: dict(stats([v for r in runs for v in r["figures"][k]["values"]]),
                                run_medians=[m for r in runs for m in r["figures"][k].get("run_medians", [r["figures"][k]["median"]])])
                        for k in first["figures"]},
               repeat_loads=[x for r in runs for x in r.get("repeat_loads", [])],
               run_loads=[r["load"] for r in runs],
               installs={k: sum(r["installs"][k] for r in runs) for k in ("ok", "of")},
               launches={k: sum(r["launches"][k] for r in runs) for k in ("drawn", "of")},
               sessions_alive_pct=stats([v for r in runs for v in r["sessions_alive_pct"]["values"]]),
               restored=[x for r in runs for x in r.get("restored", [])],
               owner_check=dict(same=all(r["owner_check"]["same"] for r in runs),
                                owner_files_open_by_our_processes=[h for r in runs for h in r["owner_check"]["owner_files_open_by_our_processes"]],
                                owner_core=sorted({p for r in runs for p in r["owner_check"]["owner_core_before"] or []})),
               runs=len(runs))
    return out


def score_numbers(figs):
    """{part: (score, [(figure, value, points)])} for the number parts; a missing figure scores 0 (never skipped)."""
    out = {}
    for part, names in NUMBER_PARTS.items():
        rows = [(n, figs.get(n), points(figs.get(n), *ANCHORS[n])) for n in names]
        out[part] = (round(sum(p for _, _, p in rows) / len(rows)), rows)
    return out


def combine(number_rows, checks):
    """Number + rubric parts: each figure and each check is one item (rubric.md)."""
    items = [p for _, _, p in number_rows] + [{"pass": 100, "partial": 50, "fail": 0}[c["verdict"]] for c in checks]
    return round(sum(items) / len(items)) if items else 0


def peer_scores(tasks, apps, run=None, us="Nunchiro"):
    """tasks: {task: {app: {"result", "steps", "seconds", "driven"}}}. Rubric v2: a cell counts only when the task was
    driven in the running app, ours in this run (driven == run), a peer's on any recorded date. Per task the score is
    the lower of 100 x fewest steps / steps and 100 x fastest seconds / seconds (partial halves it, no = 0). A task
    with fewer than two driven peers has no best to compare with. Ours not driven, or without two peers: 0 (not
    measured, never skipped). A peer not driven: None, left out of its mean and of the best. Returns {app: {task: score}}."""
    out = {a: {} for a in apps}
    for t, by in tasks.items():
        cell = lambda a: by.get(a) or {}  # noqa: E731
        driven = {a for a in apps if cell(a).get("driven") and (a != us or (run and cell(a)["driven"] == run))}
        done = {a: cell(a) for a in driven if cell(a).get("result") in ("yes", "partial") and cell(a).get("steps") and cell(a).get("seconds")}
        enough = len(driven - {us}) >= 2 and bool(done)
        for a in apps:
            c = cell(a)
            if a not in driven or not enough:
                out[a][t] = 0 if a == us else None
            elif a not in done:
                out[a][t] = 0
            else:
                ratio = min(min(d["steps"] for d in done.values()) / c["steps"], min(d["seconds"] for d in done.values()) / c["seconds"])
                out[a][t] = round(100 * ratio * (0.5 if c["result"] == "partial" else 1))
    return out


ROW = {"yes": 1, "partial": 0.5, "no": 0}


def count_of(c, us="Nunchiro"):
    """Our value of one count: a number, or with a standard set the ids of the set in our list. With a set, None or a
    missing value counts 0 and any other non-list (a number names no kind) raises, so a judge's number is not lost."""
    if "set" in c:
        v = c.get(us)
        if v is None:
            return 0
        if not isinstance(v, list):
            raise ValueError('p06 count: write the ids of the set, e.g. ["claude","codex"]')
        return len(set(c["set"]) & set(v))
    return c.get(us) or 0


def rows_score(rows, peers, counts=(), us="Nunchiro"):
    """Capability parts (rubric.md, "Capability rows"): (score, depth, breadth). depth = 100 x our row sum / the best
    peer's row sum; a peer cell nobody searched counts yes, ours counts no. breadth = the mean over the counts of
    100 x log2(1 + ours) / log2(1 + the best peer's count): each further agent or service serves fewer people, and a
    count of ours that was not proven in this run is 0. With counts the score is the mean of depth and breadth.
    A count with a "set" (the owner's standard set of ids) takes ours as the list of ids proven in this run and counts
    only the ids of the set: another kind may be listed, but it does not change the score."""
    ours = sum(ROW[r.get(us, "no")] for r in rows.values())
    best = max((sum(ROW[r.get(p, "yes")] for r in rows.values()) for p in peers), default=0)
    depth = round(min(1.0, ours / best) * 100) if best else 0
    if not counts:
        return depth, depth, None
    breadth = round(statistics.mean(min(1.0, math.log2(1 + count_of(c, us)) / math.log2(1 + c["best"])) for c in counts) * 100)
    return round((depth + breadth) / 2), depth, breadth


def ran_green(rc, output):
    """(green, tests run) for one test command: exit 0 is not enough, a filter that matches nothing also ends 0.
    Counts cargo's "test result: ok. N passed", Playwright's "N passed" and unittest's "Ran N tests"."""
    n = sum(int(x) for x in re.findall(r"test result: ok\. (\d+) passed", output))
    n = n or sum(int(x) for x in re.findall(r"^\s*(\d+) passed\b", output, re.M))
    n = n or sum(int(x) for x in re.findall(r"^Ran (\d+) tests? in", output, re.M))
    flaky = re.search(r"^\s*\d+ flaky\b", output, re.M)  # Playwright: passed only on a retry
    return rc == 0 and n > 0 and not flaky, n


def missing_specs(cmd):
    """The spec files a command names that are not in web/tests. Playwright runs the ones it finds and still ends 0,
    so such a command is never green, whatever the rest of it does."""
    return [x for x in cmd if x.endswith(".spec.ts") and not (ROOT / "web/tests" / x).is_file()]


def run_test(cmd, env):
    """One row of tests-<date>.json. A command that names a missing spec is not run and not green."""
    gone = missing_specs(cmd)
    if gone:
        return dict(cmd=cmd, green=False, tests=0, exit=None, seconds=0, tail="names a spec that is not in web/tests: " + ", ".join(gone))
    secs, rc, out = outside_holder(cmd, env)
    ok, n = ran_green(rc, out)
    return dict(cmd=cmd, green=ok, tests=n, exit=rc, seconds=secs, tail="" if ok else out[-400:])


def green_commands(doc, commit):
    """The commands of a tests-<date>.json that ran green, as joined strings; none when it is of another commit."""
    if not doc or not commit or not str(doc.get("commit", "")).startswith(commit[:7]):
        return set()
    return {" ".join(r["cmd"]) for r in doc.get("results", []) if r.get("green")}


def effective(check, green):
    """A check as scored: one of TEST_CHECKS keeps its verdict only when it names tests and each ran green in this run."""
    if check["id"] not in TEST_CHECKS or check["verdict"] == "fail":
        return check
    cmds = [" ".join(c) for c in check.get("tests", [])]
    if cmds and all(c in green for c in cmds):
        return check
    why = "names no test command" if not cmds else "its tests did not run green in this run: " + "; ".join(c for c in cmds if c not in green)
    return dict(check, verdict="fail", evidence=f"NOT COUNTED ({why}; the reading was {check['verdict']}). {check['evidence']}")


def manual_figures(doc, res_date, days=7):
    """{figure: value} from a manual-<date>.json: only the figures no script measures (MANUAL), only entries that say
    how they were measured, and only a file dated in the `days` before the results or after them."""
    import datetime
    if not doc:
        return {}
    day = lambda x: datetime.date.fromisoformat(str(x)[:10])  # noqa: E731
    if (day(res_date) - day(doc["date"])).days > days:
        return {}
    out = {k: v["value"] for k, v in doc.get("figures", {}).items()
           if k in MANUAL and isinstance(v.get("value"), (int, float)) and str(v.get("evidence", "")).strip()}
    if "jetsam_kills_7d" in out and day(doc["date"]) < datetime.date(2026, 11, 30):
        out["jetsam_kills_7d"] = round(out["jetsam_kills_7d"] / 7, 2)  # a file from before then holds a 7-day count
    return out


HOLD = re.compile(r"^(.*) hold ([0-9a-f]{8}-[0-9a-f-]{27})\s*$")


def holder_pids(args, exe=None, ids=None):
    """The `nunchiro hold <session id>` processes (crates/nunchiro-core/src/holder/mod.rs:1) in {pid: command line}: of
    the given session ids, or of the core binary `exe`. A holder outlives its core, so it is not found under it."""
    out = []
    for pid, line in args.items():
        m = HOLD.match(line)
        if m and (m[2] in ids if ids is not None else m[1] == exe):
            out.append(pid)
    return sorted(out)


def ps_args():
    out = subprocess.run(["ps", "-A", "-o", "pid=,args="], capture_output=True, text=True).stdout
    return {int(l.split(None, 1)[0]): l.split(None, 1)[1] for l in out.splitlines() if len(l.split(None, 1)) == 2}


# ---------------------------------------------------------------- run (needs the RC build and macOS)

def owner_core_pid(home=OWNER_HOME):
    sock = home / "core.sock"
    if not sock.exists():
        return None
    out = subprocess.run(["lsof", "-t", str(sock)], capture_output=True, text=True).stdout.split()
    return sorted(set(out))


def touches_owner(pids):
    """Files under the owner's folders (OWNER_DIRS) that any of the pids has open at this moment (expected empty)."""
    roots = tuple(f"{d}/" for d in OWNER_DIRS)
    hits = []
    for pid in sorted(set(pids)):
        out = subprocess.run(["lsof", "-Fn", "-p", str(pid)], capture_output=True, text=True).stdout
        hits += [f"{pid}:{l[1:]}" for l in out.splitlines() if l.startswith("n") and l[1:].startswith(roots)]
    return hits


def home_of(pid):
    """The HOME in a process's environment (ps eww shows it for the user's own processes), or None."""
    out = subprocess.run(["ps", "eww", "-o", "command=", "-p", str(pid)], capture_output=True, text=True).stdout
    m = re.search(r"(?:^| )HOME=(\S+)", out)
    return m[1] if m else None


def must_home(pids, home, seen):
    """Fails the run when a process we started does not carry the fresh HOME; counts the ones that do."""
    for pid in pids:
        h = home_of(pid)
        if h != str(home):
            raise SystemExit(f"refused: process {pid} has HOME={h}, not the run's own {home}")
        seen.append(pid)


def our_pids(app_pid, core_pid):
    """The window, its WebKit and other helpers (by responsible pid), the core and everything under it (holders,
    sessions)."""
    import release as rel
    from lib import descendants
    pids = [app_pid] + rel.helpers(app_pid, set())[0]
    if core_pid:
        pids += [core_pid] + list(descendants(core_pid))
    return pids


def fresh(prefix):
    d = Path(tempfile.mkdtemp(prefix=prefix)).resolve()
    if d.is_relative_to(OWNER_HOME.resolve()):
        raise SystemExit(f"refused: {d} is inside the owner's home")
    return d


def run_cmd(a):
    import baseline as bl
    import release as rel
    import startup as su
    import measurelib as ml
    from lib import clean_env

    app = su.BUILD / su.NAME if a.no_build else su.build()
    cli = app / "Contents/MacOS/nunchiro"
    if not cli.is_file():
        raise SystemExit(f"no build at {app}; run without --no-build")
    owner_before = owner_core_pid()
    base_env = {k: v for k, v in clean_env().items() if not k.startswith("NUNCHIRO_")}
    figs = {k: [] for k in ("launch_cold_s", "launch_warm_s", "launch_restored_s", "core_start_s", "send_ms", "idle_cpu_pct",
                            "idle_mib", "idle_mib_5_shell", "idle_cpu_pct_5_shell", "mib_per_session",
                            "sessions_json_kib_per_session", "snapshot_kib_per_session", "cpu_pct_sessions", "mib_sessions")}
    installs, drawn, launches, alive, touched, loads, checked, homes_ok, restores = 0, 0, 0, [], [], [], [], [], []
    SHOTS.mkdir(parents=True, exist_ok=True)
    for r in range(a.repeats):
        loads.append(rel.load())
        # 1. install: copy the bundle into a fresh throwaway folder, check it is whole, start it cold, wait for DRAWN.
        inst = fresh("ns-inst-")
        home, nhome = fresh("ns-sh-"), fresh("ns-sn-")
        ok = subprocess.run(["ditto", str(app), str(inst / su.NAME)]).returncode == 0
        ok = ok and subprocess.run([str(inst / su.NAME / "Contents/MacOS/nunchiro"), "--version"], capture_output=True,
                                   env=dict(base_env, HOME=str(home), NUNCHIRO_HOME=str(nhome))).returncode == 0
        own = ml.OwnApp(inst / su.NAME)
        own_cli = own.exe.parent / "nunchiro"
        env = dict(base_env, HOME=str(home), NUNCHIRO_HOME=str(nhome), NUNCHIRO_BIN=str(own_cli), NUNCHIRO_GATE_RUN="1",
                   NUNCHIRO_KEYCHAIN="")
        log = open(nhome.parent / f"{nhome.name}-app.log", "ab")
        try:
            for kind in ("launch_cold_s", "launch_warm_s"):
                run = su.Run(own.exe, env, log)
                s = run.wait()
                launches += 1
                drawn += s is not None
                figs[kind].append(s)
                if s is not None and r == 0 and kind == "launch_warm_s":
                    time.sleep(3)
                    shot(nhome, "nunchiro-launch")
                try:
                    core = su.core_pid(nhome)
                except RuntimeError:
                    core = None
                must_home([p for p in (run.proc.pid, core) if p], home, homes_ok)
                checked.append(len(set(our_pids(run.proc.pid, core))))
                touched += touches_owner(our_pids(run.proc.pid, core))
                run.stop(env, own_cli, nhome)
            installs += ok and figs["launch_cold_s"][-1] is not None
        finally:
            own.remove()
            shutil.rmtree(inst, ignore_errors=True)
        print(f"repeat {r + 1}: install {'ok' if ok else 'FAILED'}, cold {figs['launch_cold_s'][-1]} s, warm {figs['launch_warm_s'][-1]} s", flush=True)

        # 2. core start, window, sessions, growth, latency on one fresh home (release.Nunchiro, own bundle id).
        rel.CORE, rel.APP = cli, app
        # release.Nunchiro gives the core and window a fresh NUNCHIRO_HOME but the real HOME; this run gives them a
        # fresh HOME too, so neither reads the owner's agent settings (~/.claude, ~/.codex).
        home2 = fresh("ns-sh-")
        rel.clean_env = lambda extra=None: clean_env(dict(extra or {}, HOME=str(home2)))
        t0 = time.monotonic()
        try:
            arm = rel.Nunchiro()
        finally:
            rel.clean_env = clean_env
        figs["core_start_s"].append(round(time.monotonic() - t0, 3))
        try:
            sj = arm.home / "sessions.json"
            snap0 = len(json.dumps(arm.call({"op": "snapshot"})))
            sj0 = sj.stat().st_size if sj.exists() else 0
            # A normal launch (it takes the front once): a gate run shoots its page every second, which inflated the
            # window's idle CPU to 5.26 % in ticket 549 and to 50 % in this script's first try.
            arm.open()
            time.sleep(a.settle)  # loads, connects, draws, settles
            rec = []
            m0 = rel.sample(arm, "idle0", True, rec)
            pids = lambda: [arm.core.pid, arm.app.pid] + arm.parts(True)[1]  # noqa: E731
            c0, t1 = bl.cputime(pids()), time.monotonic()
            time.sleep(a.idle_secs)
            figs["idle_cpu_pct"].append(round((bl.cputime(pids()) - c0) / (time.monotonic() - t1) * 100, 2))
            figs["idle_mib"].append(m0["app_mib"])
            # The cost base is sampled after the idle window: just after launch the window still holds its load-time
            # memory (about 75 MiB more), which made 20 sessions read as a negative cost.
            base = rel.sample(arm, "idle0_settled", True, rec)
            start = lambda i: arm.cli("session", "start", "--kind", "shell", "--project", str(arm.home), "--label", f"s{i}",  # noqa: E731
                                      "--", "/bin/cat")["session"]["id"]
            # Five sessions first: the floor of the scored idle figures (rubric v2 names five real agent sessions,
            # which an isolated home cannot sign in; `weigh` reads those on the owner's app). Holders are counted.
            sids = [start(i) for i in range(min(5, a.sessions))]
            time.sleep(a.settle)
            h5, h5_mib = holders_of(arm)
            m5 = rel.sample(arm, "idle5", True, rec)
            c0, t1 = bl.cputime(pids() + h5), time.monotonic()
            time.sleep(a.idle_secs)
            figs["idle_cpu_pct_5_shell"].append(round((bl.cputime(pids() + h5) - c0) / (time.monotonic() - t1) * 100, 2))
            figs["idle_mib_5_shell"].append(round(m5["app_mib"] + h5_mib, 1))
            sids += [start(i) for i in range(len(sids), a.sessions)]
            time.sleep(a.settle)
            hn, hn_mib = holders_of(arm)
            m1 = rel.sample(arm, "idleN", True, rec)
            c0, t1 = bl.cputime(pids() + hn), time.monotonic()
            time.sleep(a.idle_secs)
            figs["cpu_pct_sessions"].append(round((bl.cputime(pids() + hn) - c0) / (time.monotonic() - t1) * 100, 2))
            figs["mib_sessions"].append(round(m1["app_mib"] + hn_mib, 1))
            # A session's holder is part of what it costs; a sum that found no holder per session is refused.
            figs["mib_per_session"].append(mib_per_session(base["app_mib"], m1["app_mib"], hn_mib, a.sessions, len(hn)))
            snap1 = len(json.dumps(arm.call({"op": "snapshot"})))
            figs["snapshot_kib_per_session"].append(round((snap1 - snap0) / a.sessions / 1024, 2))
            figs["sessions_json_kib_per_session"].append(round(((sj.stat().st_size if sj.exists() else 0) - sj0) / a.sessions / 1024, 2))
            live = {s["id"] for s in arm.call({"op": "snapshot"})["sessions"]}
            alive.append(round(100 * len(set(sids) & live) / len(sids), 1))
            figs["send_ms"].append(send_latency(arm, a.sends))
            must_home([arm.core.pid, arm.app.pid], home2, homes_ok)
            checked.append(len(set(our_pids(arm.app.pid, arm.core.pid))))
            touched += touches_owner(our_pids(arm.app.pid, arm.core.pid))
            if r == 0:  # one picture of the window with the sessions: a gate run draws its page to gate-shot.png
                arm.close()
                arm.env["NUNCHIRO_GATE_RUN"] = "1"
                arm.open()
                time.sleep(a.settle)
                shot(arm.home, f"nunchiro-{a.sessions}-sessions")
        finally:
            arm.stop()
            shutil.rmtree(home2, ignore_errors=True)
        def check(app_pid, core_pid):
            checked.append(len(set(our_pids(app_pid, core_pid))))
            touched.extend(touches_owner(our_pids(app_pid, core_pid)))
        try:
            secs, restored = restored_launch(cli, app, a.sessions, fresh("ns-sh-"), check)
        except Exception as error:  # noqa: BLE001 - this figure stays "not measured"; the other figures are kept
            secs, restored = None, dict(sessions=0, chat_events=0, error=str(error)[:300])
        figs["launch_restored_s"].append(secs)
        restores.append(restored)
        print(f"repeat {r + 1}: core {figs['core_start_s'][-1]} s, idle {figs['idle_mib'][-1]} MiB {figs['idle_cpu_pct'][-1]} %, "
              f"5 sessions {figs['idle_mib_5_shell'][-1]} MiB, {a.sessions} sessions {figs['mib_sessions'][-1]} MiB, "
              f"send {figs['send_ms'][-1]} ms, restored launch {secs} s {restored}", flush=True)
    loads.append(rel.load())
    owner_after = owner_core_pid()
    gate = parse_main_log(CI_LOG.read_text()) if CI_LOG.is_file() else None
    out = dict(
        rubric=RUBRIC, agents="shell", restored=restores,
        date=time.strftime("%Y-%m-%d %H:%M"), commit=rel.versions()["commit"], host=rel.versions()["host"],
        macos=rel.versions()["macos"], repeats=a.repeats, sessions=a.sessions, load=ml.load_range(loads),
        figures={k: stats(v) for k, v in figs.items()},
        installs=dict(ok=installs, of=a.repeats), launches=dict(drawn=drawn, of=launches), sessions_alive_pct=stats(alive),
        main_log=gate, locale=locale_coverage(),
        repeat_loads=loads[:-1],
        owner_check=dict(owner_core_before=owner_before, owner_core_after=owner_after, same=owner_before == owner_after,
                         owner_files_open_by_our_processes=touched, dirs_checked=[d.name for d in OWNER_DIRS],
                         processes_checked_per_sample=checked, home_verified_processes=len(homes_ok), home="fresh temp HOME and NUNCHIRO_HOME for every process started"),
    )
    path = Path(a.out) if a.out else OUT_DIR / f"results-{time.strftime('%Y-%m-%d')}.json"
    path.write_text(json.dumps(out, indent=1, ensure_ascii=False) + "\n")
    print(f"wrote {path.relative_to(ROOT) if path.is_relative_to(ROOT) else path}")
    if touched or owner_before != owner_after:
        raise SystemExit(f"owner check FAILED: {out['owner_check']}")


def mib_per_session(base_mib, after_mib, holders_mib, sessions, holders):
    """MiB one session adds, holder included; None when a holder was not found or the sum is negative (a session
    cannot free memory, so a negative figure means the base was not a settled window)."""
    if holders != sessions:
        return None
    per = round((after_mib + holders_mib - base_mib) / sessions, 2)
    return per if per >= 0 else None


def holders_of(arm):
    """(pids, MiB) of the holders of the core's sessions."""
    import release as rel
    pids = holder_pids(ps_args(), ids={s["id"] for s in arm.call({"op": "snapshot"})["sessions"]})
    return pids, (rel.mib(sum(rel.footprint(pids).values())) if pids else 0.0)


def restored_launch(cli, app, sessions, home, check):
    """(seconds, {"sessions", "chat_events"}): the second launch of the window on a home whose core holds `sessions`
    shell sessions and one fixture agent session with the 5,000-event conversation (workload_v1b.py, no model), to
    the first drawn snapshot; the first launch on that home warms WebKit. check(app pid, core pid) is the owner check.
    shortcut: DRAWN is the first snapshot drawn, not the conversation's own first paint (chat_open_5000_ms, p33). The
    page reports that paint (chat-drawn mark, read by measurelib.chat_open), but this gate window is hidden and draws
    no frames; `chatopen` reads that mark in a visible window."""
    import measurelib as ml
    import release as rel
    import startup as su
    from lib import clean_env
    rel.CORE, rel.APP = cli, app
    rel.clean_env = lambda extra=None: clean_env(dict(extra or {}, HOME=str(home)))
    try:
        arm = rel.Nunchiro(v1b="chat")
    finally:
        rel.clean_env = clean_env
    own = None
    try:
        chat = arm.start(0)
        arm.wait_ready([chat], timeout=60)
        arm.after_ready([chat])  # refuses unless the core serves all 5,000 events
        for i in range(sessions):
            arm.cli("session", "start", "--kind", "shell", "--project", str(arm.home), "--label", f"s{i}", "--", "/bin/cat")
        live = len(arm.call({"op": "snapshot"})["sessions"])
        own = ml.OwnApp(app)
        secs = None
        with open(arm.home / "app.log", "ab") as log:
            for _ in range(2):
                run = su.Run(own.exe, dict(arm.env, NUNCHIRO_GATE_RUN="1"), log)
                try:
                    secs = run.wait()
                    check(run.proc.pid, arm.core.pid)
                finally:
                    run.proc.terminate()
                    try:
                        run.proc.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        run.proc.kill()
                        run.proc.wait()
        return secs, dict(sessions=live - 1, chat_events=arm.served["events"])
    finally:
        arm.stop()
        if own is not None:
            own.remove()
        shutil.rmtree(home, ignore_errors=True)


def shot(home, name):
    """The gate run's own page picture, kept as a 1200 px JPEG (a PNG of the full window is about 0.5 MB)."""
    if (home / "gate-shot.png").is_file():
        subprocess.run(["sips", "-s", "format", "jpeg", "-Z", "1200", str(home / "gate-shot.png"), "--out", str(SHOTS / f"{name}.jpg")],
                       capture_output=True, check=True)


def send_latency(arm, n):
    """Median ms from just before `nunchiro session send-text` to the bytes read in the session's PTY (echo_target.py
    stamps each read with time.monotonic_ns, the same system clock as here)."""
    log = arm.home / "echo.log"
    sid = arm.start_echo(log)
    until = time.monotonic() + 20
    while "ECHO_READY" not in arm.screen(sid) and time.monotonic() < until:
        time.sleep(0.2)
    lat = []
    for i in range(n):
        token = f"q{i:03d}z"
        t = time.monotonic_ns()
        arm.cli("session", "send-text", sid, token)
        hexed, end = token.encode().hex(), time.monotonic() + 5
        while time.monotonic() < end:
            hit = next((l for l in log.read_text().splitlines() if hexed in l), None) if log.exists() else None
            if hit:
                lat.append((int(hit.split()[0]) - t) / 1e6)
                break
            time.sleep(0.005)
    return round(statistics.median(lat), 1) if len(lat) == n else None


def locale_coverage():
    """Per language: share of the English keys it has, over web/src/i18n/areas (node strips the TypeScript types)."""
    js = ("import {readdirSync} from 'node:fs'; const d=process.argv[1]; const en={}, l={};"
          "for (const f of readdirSync(d).filter(n=>n.endsWith('.ts'))) { const m=await import(d+'/'+f);"
          "Object.assign(en, m.en||{}); for (const [k0,v] of Object.entries(m)) { const k=k0.replace(/^zhHan([st])$/,'zh-Han$1'); if (k!=='en') Object.assign(l[k] ??= {}, v); } }"
          "console.log(JSON.stringify({en:Object.keys(en).length, langs:Object.fromEntries(Object.entries(l).map(([k,v])=>[k,Object.keys(v).filter(x=>x in en).length]))}))")
    p = subprocess.run(["node", "--input-type=module", "-e", js, str(ROOT / "web/src/i18n/areas")], capture_output=True, text=True)
    if p.returncode:
        return dict(error=p.stderr.strip()[-300:])
    d = json.loads(p.stdout)
    per = {k: round(100 * d["langs"].get(k, 0) / d["en"], 1) for k in LANGS}
    return dict(english_keys=d["en"], per_language_pct=per, mean_pct=round(statistics.mean(per.values()), 1))


# ---------------------------------------------------------------- page

def flat(res, dev=None, manual=None):
    """The figure values the anchors read, from one results file (the newest dev file for p26, the manual file for the
    figures no script measures). A figure measured under an easier condition than rubric.md names is None here: the
    page shows it as a floor and it scores 0."""
    f = {k: v["median"] for k, v in res["figures"].items()}
    if res.get("rubric") != RUBRIC:
        f.update({k: None for k in V2_RUN})
    restored = res.get("restored") or []
    if not restored or any(r.get("sessions", 0) < 20 or r.get("chat_events", 0) < 5000 for r in restored):
        f["launch_restored_s"] = None
    f.update((dev or {}).get("figures", {}))
    f["first_pass_review_pct"] = (((dev or {}).get("devspeed") or {}).get("rework") or {}).get("first_pass_pct")
    f.update(manual_figures(manual, res["date"]))
    mw = res.get("main_log") or res.get("mainwatch") or {}  # the second key: results files written before 2026-11-26
    f.update(installs_ok_pct=round(100 * res["installs"]["ok"] / res["installs"]["of"], 1), owner_installs_landed_pct=(mw.get("installs") or {}).get("landed_pct"),
             gate_green_pct=mw.get("green_pct"), gate_median_min=mw.get("median_min"),
             launches_drawn_pct=round(100 * res["launches"]["drawn"] / res["launches"]["of"], 1) if res["launches"]["of"] else None,
             sessions_alive_pct=res["sessions_alive_pct"]["median"], locale_coverage_pct=(res.get("locale") or {}).get("mean_pct"))
    return f


def page_cmd(a):
    results = Path(a.results) if a.results else max(OUT_DIR.glob("results-*.json"))
    res = json.loads(results.read_text())
    parts = json.loads((OUT_DIR / "parts.json").read_text())
    tasks = json.loads((OUT_DIR / "tasks.json").read_text())
    devs = sorted(OUT_DIR.glob("dev-*.json"))
    dev = json.loads(devs[-1].read_text()) if devs else None
    opss = sorted(OUT_DIR.glob("ops-*.json"))
    if opss:  # p27 figures ride with the dev figures into flat()
        ops = json.loads(opss[-1].read_text())
        dev = dict(dev or {}, ops=ops)
        dev.setdefault("figures", {})
        dev["figures"] = dict(dev["figures"], change_failure_pct=ops["deploy"]["change_failure_pct"],
                              restore_median_min=ops["deploy"]["restore_median_min"])
    newest = lambda pattern: json.loads(max(OUT_DIR.glob(pattern)).read_text()) if list(OUT_DIR.glob(pattern)) else None  # noqa: E731
    if newest("devspeed-*.json"):  # first-pass review rate (p35) from scripts/measure-dev-speed.py
        dev = dict(dev or {}, devspeed=newest("devspeed-*.json"))
    (OUT_DIR / "scorecard.html").write_text(render(res, parts, tasks, results.name, dev, newest("manual-*.json"), newest("tests-*.json")))
    print(f"wrote {OUT_DIR.relative_to(ROOT)}/scorecard.html from {results.name}")


FLOOR = {"idle_mib_5": "idle_mib_5_shell", "idle_cpu_pct_5": "idle_cpu_pct_5_shell", "launch_restored_s": "launch_restored_s",
         "mib_per_session": "mib_per_session"}


def figure_line(name, value, pts, res):
    """One evidence line of a number part; a missing figure says so, with the easier-condition floor when one was read."""
    if value is not None:
        return f"{name} = {value} ({pts} pts)"
    floor = (res["figures"].get(FLOOR.get(name, "")) or {}).get("median")
    return f"{name}: not measured (0 pts)" + (f"; floor under an easier condition than the rubric names: {floor}" if floor is not None else "")


def render(res, parts, tasks, results_name, dev=None, manual=None, tests=None):
    e = html.escape
    figs = flat(res, dev, manual)
    nums = score_numbers(figs)
    apps = tasks["apps"]
    peer = peer_scores(tasks["tasks"], apps, tasks.get("run"))
    green = green_commands(tests, res.get("commit"))
    rows, unmeasured = [], 0
    for p in parts["parts"]:
        pid, method = p["id"], p["method"]
        checks = [effective(c, green) for c in p.get("checks", [])]
        ev = []
        if pid in nums:
            ev += [figure_line(n, v, pt, res) for n, v, pt in nums[pid][1]]
            unmeasured += sum(v is None for _, v, _ in nums[pid][1])
        if method == "peer-tasks":
            sc = mean_known(peer["Nunchiro"][t] for t in p["tasks"])
            best = max(apps, key=lambda x: mean_known(peer[x][t] for t in p["tasks"]))
            ev.append(f"tasks {', '.join(p['tasks'])}: Nunchiro {sc}; best {best} {mean_known(peer[best][t] for t in p['tasks'])}")
            for t in p["tasks"]:
                c = tasks["tasks"][t]["Nunchiro"]
                top = max(apps, key=lambda x: peer[x][t] or 0)
                ev.append(f"{t} {tasks['names'][t]}: Nunchiro {peer['Nunchiro'][t]} ({c.get('result')}, {c.get('steps')} steps: "
                          f"{c.get('path')}; {c.get('evidence')}); best {top}, {tasks['tasks'][t][top].get('steps')} steps")
        elif method == "peer-rows" and p.get("rows"):
            sc, depth, breadth = rows_score(p["rows"], p["peers"], p.get("counts", ()))
            ev.append(f"rows against {', '.join(p['peers'])}: depth {depth}" + ("" if breadth is None else f", breadth {breadth} (counts, log scale)"))
            ev += [f"{k}: " + "; ".join(f"{a} {v}" for a, v in r.items()) for k, r in p["rows"].items()]
            ev += [f"count {c['id']}: Nunchiro {count_of(c)}{' ' + json.dumps(c['Nunchiro']) if isinstance(c.get('Nunchiro'), list) else ''}, "
                   f"best {c['best']} ({c['source']})" + (f"; note: {c['note']}" if c.get("note") else "") for c in p.get("counts", ())]
        elif method == "peer-rows":
            sc = p["score"]
        elif pid in nums and checks:
            sc = combine(nums[pid][1], checks)
        elif pid in nums:
            sc = nums[pid][0]
        else:
            sc = round(sum({"pass": 20, "partial": 10, "fail": 0}[c["verdict"]] for c in checks) * 5 / len(checks))
        ev += [f"{c['id']} {c['verdict']}: {c['evidence']}" for c in checks]
        ev += p.get("evidence", [])
        rows.append((pid, p["name"], sc, p["label"], ev, p.get("was")))
    avg = round(statistics.mean(r[2] for r in rows), 1)
    devsec = ""
    ops = (dev or {}).get("ops")
    if ops:
        d, sp = ops["deploy"], ops["supply"]
        devsec += (f"<h2>Deploy stability and supply chain (scorecard.py ops, {e(ops['date'])}, origin/main {e(ops['commit'])})</h2><ul>"
                   f"<li>Tested main tips: {d['tested']}; landings that broke main (culprit lanes): {d['failures']}; red episodes: {len(d['episodes'])}{' (main is red now)' if d['still_red'] else ''}; "
                   f"change failure rate {d['change_failure_pct']} %; minutes red: median {d['restore_median_min']}, max {d['restore_max_min']}</li>"
                   + f"<li>Infrastructure runs (no runner given; neither green nor red): {d.get('infra', 0)}</li>"
                   + "".join(f"<li>{e(x['sha'])}: red {e(x['red_at'])}, green {e(x['green_at'])}, {x['minutes']} min</li>" for x in d["episodes"])
                   + f"<li>Reverts landed: {e(', '.join(d['reverts_landed'] or []))}</li>"
                   f"<li>Supply: {e(json.dumps({k: v for k, v in sp.items() if k != 'not_run'}))}</li><li>{e(sp['not_run'])}</li></ul>")
    if dev and dev.get("date"):
        devsec += (f"<h2>Maintainability details (scorecard.py dev, {e(dev['date'])}, commit {e(dev['commit'])}, load {dev['load'][0]}-{dev['load'][1]})</h2><ul>"
                  f"<li>Rust test stage: exit {dev['test_stage']['exit']}, {e(dev['test_stage']['summary'])}</li>"
                  f"<li>Largest source files: {e(', '.join(f'{p} {n}' for p, n in dev['largest_files']))}</li>"
                  f"<li>Open lanes today (changed files): {e(', '.join(f'{k} {v}' for k, v in dev['open_lanes'].items()))}</li>"
                  + "".join(f"<li>{e(f)}: {e(', '.join(ls))}</li>" for f, ls in dev["shared"].items()) + "</ul>")
    trs = "".join(
        f"<tr><td>{e(n)}</td><td class=s>{s}</td><td class=b><div class=bar style='width:{s}%'></div></td><td>{e(m)}</td>"
        f"<td class=s>{'' if w is None else w}</td><td><details><summary>{len(ev)} items</summary><ul>"
        + "".join(f"<li>{e(x)}</li>" for x in ev) + "</ul></details></td></tr>"
        for _, n, s, m, ev, w in sorted(rows, key=lambda r: r[2]))
    head = "".join(f"<th>{e(x)}</th>" for x in apps)
    trows = ""
    for t, by in tasks["tasks"].items():
        cells = ""
        for x in apps:
            c = by.get(x) or {}
            shot = "".join(f" <a href='shots/{e(s)}'>shot</a>" for s in c.get("shots", []))
            steps = c.get("steps")
            tf = (tasks.get("timed") or {}).get(x, {}).get(t)  # a figure of this run, e.g. the cold launch for T1
            fv = res["figures"].get(tf) if tf else None
            timed = (f"<br><i>timed: {e(tf)} {fv['median']} s (repeats {fv['min']}-{fv['max']}; run medians "
                     f"{', '.join(map(str, fv.get('run_medians', [fv['median']])))})</i>") if fv else ""
            cells += (f"<td class=c title='{e(c.get('path', ''))} | {e(c.get('evidence', ''))}'><b>{'?' if peer[x][t] is None else peer[x][t]}</b><br>"
                      f"{e(c.get('result', '?'))}{'' if steps is None else f', {steps} step' + ('' if steps == 1 else 's')}{timed}"
                      f"{('<br><span class=n>' + e(c['stuck']) + '</span>') if c.get('stuck') else ''}{shot}</td>")
        trows += f"<tr><td><b>{e(t)}</b> {e(tasks['names'][t])}</td>{cells}</tr>"
    means = "".join(f"<td class=c><b>{mean_known(peer[x].values())}</b></td>" for x in apps)
    f = res["figures"]
    def runs_cell(v):
        rm = [m for m in v.get("run_medians", []) if m is not None]
        return f"{', '.join(map(str, rm))} (spread {round(max(rm) - min(rm), 3)})" if len(rm) > 1 else "one run"
    numtab = "".join(f"<tr><td>{e(k)}</td><td class=s>{v['median']}</td><td class=s>{v['min']} - {v['max']}</td>"
                     f"<td class=s>{runs_cell(v)}</td><td class=s>{v['n']}</td></tr>" for k, v in f.items())
    shots = "".join(f"<figure><img src='shots/{e(s)}' alt='{e(c)}'><figcaption>{e(c)}</figcaption></figure>" for s, c in tasks.get("gallery", []))
    return f"""<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Nunchiro scorecard (measured)</title>
<style>body{{font:14px/1.5 -apple-system,system-ui,sans-serif;margin:16px;color:#1d1d1f;background:#fff}}
@media(prefers-color-scheme:dark){{body{{background:#1c1c1e;color:#f2f2f7}}td,th{{border-color:#3a3a3c!important}}}}
h1{{font-size:18px;margin:0 0 4px}}h2{{font-size:15px;margin:22px 0 6px}}.n{{color:#8e8e93;font-size:12px}}
table{{border-collapse:collapse;width:100%}}td,th{{border-bottom:1px solid #e5e5ea;padding:5px 7px;text-align:left;vertical-align:top}}
td.s{{text-align:center;font-variant-numeric:tabular-nums}}td.c{{text-align:center;font-size:12px}}td.b{{width:22%}}
.bar{{height:8px;border-radius:4px;background:#0a84ff}}ul{{margin:4px 0;padding-left:18px;font-size:12px}}
figure{{display:inline-block;margin:6px;width:300px;vertical-align:top}}img{{width:100%;border:1px solid #8e8e93}}figcaption{{font-size:12px}}</style></head><body>
<h1>Nunchiro scorecard</h1><div class=n>Measured {e(res['date'])} on commit {e(res['commit'])} ({e(res['host'])}, macOS {e(res['macos'])}, 1-min load {res['load'][0]}-{res['load'][1]}),
{res['repeats']} repeats{f" over {res['runs']} runs" if res.get('runs') else ''}; figures from {e(results_name)}. Each part 0-100 on its own. Method and checks: rubric.md; tasks: tasks.md.
"was" = the lead's estimate of 2026-11-24 (before measuring). Rubric v{parts.get('version', 1)}: a figure not measured the way the rubric
names scores 0 ({unmeasured} figures here), and a check that rests on a test counts only when the test ran green in this run.</div>
<h2>All {len(rows)} parts, average {avg}</h2><table><tr><th>Part</th><th>Score</th><th></th><th>Method</th><th>was</th><th>Evidence</th></tr>{trs}</table>
<h2>Limits of this scorecard</h2><ul>{"".join(f"<li>{e(x)}</li>" for x in parts.get("limits", []))}</ul>
<h2>Rubric changes</h2><ul>{"".join(f"<li>{e(x)}</li>" for x in parts.get("notes", []))}</ul>
<h2>Peer tasks (100 = the best app on that task; a cell counts only when driven in the running app)</h2>
<div class=n>{e(tasks['note'])}</div>
<table><tr><th>Task</th>{head}</tr>{trows}<tr><td><b>Mean</b></td>{means}</tr></table>
<h2>Shots</h2>{shots}
{devsec}
<h2>Measured figures (median and range over all repeats; each run's median and the run-to-run spread)</h2>
<table><tr><th>Figure</th><th>Median</th><th>Range (all repeats)</th><th>Run medians (run-to-run spread)</th><th>n</th></tr>{numtab}</table>
<div class=n>1-min load per run: {e(json.dumps(res.get('run_loads') or [res['load']]))}</div>
<div class=n>Gate on main, last {(res.get('main_log') or {}).get('runs')} runs: {e(json.dumps(res.get('main_log'), ensure_ascii=False))}<br>
Infrastructure runs on main (no runner given; neither green nor red): {(res.get('main_log') or {}).get('infra', 0)}<br>
Locale: {e(json.dumps(res.get('locale'), ensure_ascii=False))}<br>Owner check: {e(json.dumps(res['owner_check']))}</div>
</body></html>
"""


def tests_cmd(a):
    from lib import clean_env
    cmds = []
    for p in json.loads((OUT_DIR / "parts.json").read_text())["parts"]:
        for c in p.get("checks", []):
            cmds += [cmd for cmd in c.get("tests", []) if cmd not in cmds]
    env = {k: v for k, v in clean_env().items() if not k.startswith("NUNCHIRO_")}
    if a.target:
        env["CARGO_TARGET_DIR"] = str(Path(a.target).resolve())
    results = []
    for cmd in cmds:
        r = run_test(cmd, env)
        results.append(r)
        print(f"{'green' if r['green'] else 'NOT GREEN'} ({r['tests']} tests, exit {r['exit']}, {r['seconds']} s): {' '.join(cmd)}"
              + ("" if r["exit"] is not None else f" ({r['tail']})"), flush=True)
    doc = dict(date=time.strftime("%Y-%m-%d %H:%M"), commit=git("rev-parse", "--short", "HEAD").strip(), results=results)
    path = Path(a.out) if a.out else OUT_DIR / f"tests-{time.strftime('%Y-%m-%d')}.json"
    path.write_text(json.dumps(doc, indent=1) + "\n")
    print(f"wrote {path}: {sum(r['green'] for r in results)} of {len(results)} green")


WEIGHED = ("core", "window", "helpers", "holders")  # the groups idle_cpu_pct sums; "agents" is reported beside it


def weigh_cpu(groups, secs, cputime, sleep=time.sleep, clock=time.monotonic):
    """(idle_cpu_pct, CPU % per group) over `secs`: idle_cpu_pct is the WEIGHED groups' summed CPU time, rounded once."""
    def used(pids):
        return cputime(pids) if pids else 0.0
    before, t0 = {g: used(p) for g, p in groups.items()}, clock()
    sleep(secs)
    dt = clock() - t0
    delta = {g: used(p) - before[g] for g, p in groups.items()}
    return round(sum(delta[g] for g in WEIGHED) / dt * 100, 2), {g: round(d / dt * 100, 2) for g, d in delta.items()}


def agent_holders(table, holders):
    """(holders with a Claude or Codex process under them, every process under the holders) from peers.ps_table()."""
    import peers
    under = {h: peers.tree(table, h)[1:] for h in holders}
    agents = [h for h, kids in under.items() if any(os.path.basename(table[p][1]).startswith(("claude", "codex")) for p in kids)]
    return agents, [p for ks in under.values() for p in ks]


def weigh_app(core, window, holders, kids, secs):
    """(MiB, idle_cpu_pct, CPU % per group, process count) of core + window + its helpers (WebKit, by responsible pid) +
    holders, over `secs`; the agents' own CPU (`kids`) is a group beside it, never in the figure."""
    import baseline as bl
    import measurelib as ml
    import release as rel
    procs = ml.parse_ps(subprocess.run(["ps", "-A", "-o", "pid=,comm="], capture_output=True, text=True).stdout)
    helpers = ml.attribute(procs, {p: ml.responsible_pid(p) for p in procs}, window, set(holders) | set(kids) | {core})[0]
    pids = [core, window, *helpers, *holders]
    mib = rel.mib(sum(rel.footprint(pids).values()))
    cpu, by_group = weigh_cpu(dict(core=[core], window=[window], helpers=helpers, holders=holders, agents=kids), secs, bl.cputime)
    return mib, cpu, by_group, len(pids)


def weigh_cmd(a):
    if a.rc:
        return weigh_rc(a)
    import peers
    import release as rel
    core = owner_core_pid() or []
    if len(core) != 1:
        raise SystemExit(f"needs the owner's Nunchiro running: one process on {OWNER_HOME / 'core.sock'}, found {core}")
    core, table = int(core[0]), peers.ps_table()
    exe = table[core][1]
    holders = holder_pids(ps_args(), exe=exe)
    agents, kids = agent_holders(table, holders)
    window = [p for p, (_, cmd) in table.items() if cmd == exe + "-app"]
    if len(window) != 1:
        raise SystemExit(f"needs the owner's window open: one {exe}-app, found {window}")
    mib, cpu, by_group, n = weigh_app(core, window[0], holders, kids, a.secs)
    now = time.strftime("%Y-%m-%d %H:%M")
    split = ", ".join(f"{g} {v} %" for g, v in by_group.items())
    evidence = (f"scorecard.py weigh {now}: the owner's running app ({exe}), window open, {len(holders)} sessions held, {len(agents)} with a "
                f"Claude or Codex process; {n} processes (core, window, helpers, holders); the agents' own CPU in the "
                f"same {a.secs} s was {by_group['agents']} % (idle means near 0); by group: {split}; 1-min load {rel.load()}")
    print(json.dumps(dict(idle_mib=mib, idle_cpu_pct=cpu, sessions=len(holders), agent_sessions=len(agents),
                          agents_cpu_pct=by_group["agents"], cpu_pct_by_group=by_group), indent=1))
    if len(agents) < 5:
        print(f"not written: the rubric's figure needs at least 5 Claude or Codex sessions, this app holds {len(agents)}")
        return
    write_manual(a.out, dict(idle_mib_5=mib, idle_cpu_pct_5=cpu), evidence)


WEIGH_SEATS = 5  # the anchor's "5 real agent sessions waiting"
READY = re.compile(r"for shortcuts|mode on|context left|^❯ ", re.M | re.I)  # soak.py's: a Claude seat at its prompt


def weigh_rc(a):
    """`weigh --rc`: the same reading on an RC of its own instead of the owner's app. The RC bundle's core on a fresh
    NUNCHIRO_HOME with its window open (own bundle id), 5 Claude seats (haiku, no MCP server, in lib.TRUSTED_CWD) on the
    real HOME's sign-ins inside the config guard of v1b-full.sh, waiting at their prompts; --settle s, then --secs of
    reading. --self-test: the fixture agent of accuracy.py on a throwaway HOME, never written."""
    import accuracy as acc
    import lib
    import release as rel
    import startup as su
    app = su.BUILD / su.NAME if a.no_build else su.build()
    rel.CORE, rel.APP = app / "Contents/MacOS/nunchiro", app
    if not rel.CORE.is_file():
        raise SystemExit(f"no build at {app}; run without --no-build")
    tmp, extra, mcp = Path(tempfile.mkdtemp(prefix="ns-wr-")), {}, []
    if a.self_test:
        (tmp / "bin").mkdir()
        shutil.copy(acc.FAKE, tmp / "bin/claude")
        os.chmod(tmp / "bin/claude", 0o700)
        extra = dict(PATH=f"{tmp / 'bin'}:/usr/bin:/bin", HOME=str(tmp), CLAUDE_CONFIG_DIR=str(tmp / "claude-data"),
                     NUNCHIRO_LOGIN_PATH="off", NUNCHIRO_KEYCHAIN="")
        project = tmp / "proj"
    else:
        free = rel.memory_free_pct()
        if free is not None and free < 25:
            raise SystemExit(f"memory free {free} % (< 25 %): not starting {WEIGH_SEATS} real seats")
        project, mcp = Path(lib.TRUSTED_CWD), ["--", "--strict-mcp-config", "--mcp-config", '{"mcpServers": {}}']
    project.mkdir(parents=True, exist_ok=True)

    def seated():  # a stop inside the reading still reports the config guard below
        try:
            return weigh_rc_seats(a, extra, project, mcp)
        except (Exception, SystemExit) as e:
            return e
    try:
        res, problems = (seated(), None) if a.self_test else acc.guarded(seated)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    if isinstance(res, BaseException):
        print(json.dumps(dict(config_guard=problems or "clean"), indent=1))
        raise res
    print(json.dumps(dict(res, config_guard=problems or "clean"), indent=1))
    if a.self_test or res["agent_sessions"] < WEIGH_SEATS or problems:
        print("not written: " + ("self-test on the fixture agent" if a.self_test else
                                 f"config guard: {problems}" if problems else
                                 f"{res['agent_sessions']} of {WEIGH_SEATS} seats run a Claude process"))
        return
    split = ", ".join(f"{g} {v} %" for g, v in res["cpu_pct_by_group"].items())
    # Own keys, never scored (not in MANUAL): a fresh RC home is a lower bound of the owner's app, not the rubric figure.
    write_manual(a.out, dict(rc_idle_mib_5=res["idle_mib"], rc_idle_cpu_pct_5=res["idle_cpu_pct"]), (
        f"scorecard.py weigh --rc {time.strftime('%Y-%m-%d %H:%M')} (a lower bound for checking, not the rubric figure): "
        f"the RC bundle's core on its own NUNCHIRO_HOME, window open on the main workspace, "
        f"{res['sessions']} real seats ({res['agent']}) waiting at their prompts; {res['processes']} processes (core, window, "
        f"helpers, holders) over {a.secs} s after {a.settle} s settled; by group: {split}; config guard clean; 1-min load {res['load']}"))


def weigh_rc_seats(a, extra, project, mcp):
    """weigh_rc's reading: the core, the seats at their prompts, then the window on the main workspace, then weigh_app.
    Stops only what it started."""
    import accuracy as acc
    import lib
    import peers
    import release as rel
    import startup as su
    clean = rel.clean_env
    rel.clean_env = lambda e=None: clean(dict(e or {}, **extra))
    try:
        arm = rel.Nunchiro()
    finally:
        rel.clean_env = clean
    seats = []
    cli = lambda *args, t=90: subprocess.run([str(rel.CORE), *args], env=arm.env, capture_output=True, text=True, timeout=t)  # noqa: E731
    try:
        for i in range(WEIGH_SEATS):
            r = cli("agent", "start", f"weigh-c{i}", "--kind", "claude", "--project", str(project), "--model", acc.CLAUDE_MODEL, *mcp)
            if r.returncode:  # a memory hold too: never --anyway
                raise SystemExit(f"agent start weigh-c{i}: {(r.stderr or r.stdout).strip()}")
            seats.append(json.loads(r.stdout.splitlines()[-1])["session"]["id"])
        for sid in seats:
            def ready(sid=sid):
                text = cli("agent", "read", sid, "--lines", "60", t=20).stdout
                if acc.TRUST.search(text):
                    raise SystemExit(f"{sid}: a trust dialog shows (never answered here)")
                return READY.search(text)
            acc.until(ready, 120, f"seat {sid} at its prompt")
        # The seats exist before the window opens: web/src/App.tsx opens onboarding only on an empty first snapshot and
        # prints DRAWN once that first snapshot has drawn, so DRAWN with the seats held means the main workspace shows.
        listed = len(arm.call({"op": "snapshot"})["sessions"])
        if listed < WEIGH_SEATS:
            raise SystemExit(f"the core lists {listed} sessions before the window opens, needs {WEIGH_SEATS}; not read")
        arm.open()
        acc.until(lambda: su.DRAWN in (arm.home / "app.log").read_bytes(), su.WAIT_S,
                  "the window's first snapshot drawn on the main workspace; not read")
        time.sleep(a.settle)
        table = peers.ps_table()
        held = holder_pids(ps_args(), ids=set(seats))
        agents, kids = agent_holders(table, held)
        mib, cpu, by_group, n = weigh_app(arm.core.pid, arm.app.pid, held, kids, a.secs)
        version = subprocess.run(["claude", "--version"], env=arm.env, capture_output=True, text=True).stdout.strip()
        return dict(idle_mib=mib, idle_cpu_pct=cpu, sessions=len(held), agent_sessions=len(agents), processes=n,
                    agent=f"claude {version} --model {acc.CLAUDE_MODEL}", cpu_pct_by_group=by_group, load=rel.load())
    finally:
        held = holder_pids(ps_args(), ids=set(seats))
        kids = [p for h in held for p in lib.descendants(h)]
        for sid in seats:
            try:  # a stuck close must not skip the stops below
                cli("session", "close", sid, t=30)
            except (OSError, subprocess.SubprocessError) as e:
                print(f"session close {sid}: {e}", file=sys.stderr)
        arm.stop()
        rel.kill_pids([*held, *kids])  # only this run's own holders and agents


JETSAM = Path("/Library/Logs/DiagnosticReports")  # the rubric's source of memory-pressure kills


def jetsam_times(folder=JETSAM):
    """{report name: epoch seconds} of the JetsamEvent reports, from each report's first line (its JSON header)."""
    import datetime
    out = {}
    for f in folder.glob("JetsamEvent-*.ips"):
        try:
            with f.open() as fh:
                stamp = json.loads(fh.readline())["timestamp"]
            out[f.name] = datetime.datetime.strptime(stamp, "%Y-%m-%d %H:%M:%S.%f %z").timestamp()
        except (OSError, ValueError, KeyError):
            continue
    return out


def kills_per_day(samples, every, reports):
    """(kills per day or None, the reports counted, days sampled): reports whose time falls from a sample in which the
    core held at least one seat up to the next sample (the last one up to `every`), since ps and lsof can stall past
    `every` under pressure. From 1 day on, the figure is the worst 1-day window (a kill is never diluted by a longer
    run); shorter runs give the rate. The days as `waits` counts them."""
    spans = [(x["t"], nxt["t"] if nxt else x["t"] + every)
             for x, nxt in zip(samples, [*samples[1:], None]) if x["seats"]]
    hit = {n: at for n, at in reports.items() if any(a <= at < b for a, b in spans)}
    days = (samples[-1]["t"] - samples[0]["t"] + every) / 86400 if samples else 0
    if days >= 1:
        value = max((sum(t <= at < t + 86400 for at in hit.values()) for t in hit.values()), default=0)
    else:
        value = round(len(hit) / days, 2) if days else None
    return value, sorted(hit), round(days, 2)


def seats_held(home):
    """Seats (holders with a Claude or Codex process) of the core on home/core.sock, by ps and lsof; 0 when none runs."""
    import peers
    core = owner_core_pid(home) or []
    if len(core) != 1:
        return 0
    table = peers.ps_table()
    exe = table.get(int(core[0]), (0, ""))[1]
    return len(agent_holders(table, holder_pids(ps_args(), exe=exe))[0]) if exe else 0


def kills_cmd(a):
    """p14's memory-pressure kills, the rubric's method: every --every s whether the core holds a seat (read only), then
    the JetsamEvent reports whose time falls in a held sample; written after 1 day as kills per day."""
    home = Path(a.home) if a.home else OWNER_HOME
    raw = Path(a.report) if a.report else Path(a.raw) if a.raw else OUT_DIR / f"kills-{time.strftime('%Y-%m-%d')}.jsonl"
    if not a.report:
        end = time.time() + a.days * 86400
        while True:
            with raw.open("a") as f:
                f.write(json.dumps(dict(t=round(time.time()), seats=seats_held(home), every=a.every)) + "\n")
            if time.time() + a.every > end:
                break
            time.sleep(a.every)
    samples = [json.loads(x) for x in raw.read_text().splitlines() if x.strip()]
    every = next((x["every"] for x in samples if "every" in x), a.every)  # the run's own interval, not today's flag
    value, hits, days = kills_per_day(samples, every, jetsam_times())
    held = sum(bool(x["seats"]) for x in samples)
    print(json.dumps(dict(kills_per_day=value, reports=hits, days=days, samples=len(samples), held_samples=held,
                          raw=str(raw)), indent=1))
    if days < 1 or home != OWNER_HOME:
        print(f"not written: {days} days of samples, the rubric's figure needs 1" if days < 1 else "not written: not the owner's app")
        return
    write_manual(a.out, dict(jetsam_kills_7d=value), (
        f"scorecard.py kills: {len(samples)} samples every {every} s over {days} days of the owner's own app (a seat held "
        f"in {held}); JetsamEvent reports in {JETSAM} from a held sample to the next: {', '.join(hits) or 'none'}; the "
        f"figure is the worst 1-day window; raw {raw.name}"))


def waits_cmd(a):
    """p34's field figure (accuracy.waits_main, its arguments passed on); written only after 1 day of samples."""
    import accuracy
    res = accuracy.waits_main(a.args)
    if not res["enough"] or res["waited_no_card_min_per_day"] is None:
        print(f"not written: {res['days']} days of samples, the rubric's figure needs 1")
        return
    write_manual(None, dict(waited_no_card_min_per_day=res["waited_no_card_min_per_day"]),
                 f"scorecard.py waits: {res['samples']} samples every {res['every_s']} s over {res['days']} days of the owner's "
                 f"own app (each agent session's screen against its cards); raw samples {Path(res['raw']).name}")


def record_cmd(a):
    """p08's field figures (record.main, its arguments passed on); written only from 1 day of record."""
    import record
    res = record.main(a.args)
    if not res["figures"]:
        print(f"not written: the record starts {res['first_day']}, the rubric's figures need 1 day"
              + ("" if not res["enough"] else " with a delivered prompt or a restart"))
        return
    write_manual(None, res["figures"],
                 f"scorecard.py record: `nunchiro serve status --json` of the owner's own app, the day to "
                 f"{time.strftime('%Y-%m-%d')}: {res['delivered']} prompts delivered, {res['resent']} sent again by the "
                 f"core, {res['person']} needed a person; {res['restarts']} core restarts, {res['lost']} sessions not back")


def bottasks_cmd(a):
    """p35's task set (bottasks.main, its arguments passed on); only a complete `report` writes the two figures."""
    import bottasks
    res = bottasks.main(a.args)
    if not a.args or a.args[0] != "report":
        return
    if not res["complete"]:
        print(f"not written: {res['runs']} of 30 runs" + (f", missing {' '.join(res['missing'])}" if res["missing"] else "")
              + ("" if len(res["versions"]) < 2 else f", fixture versions {', '.join(res['versions'])} mixed")
              + (f", checked before the stopped-wait rule (check them again with --waiting): {' '.join(res['before_rule'])}"
                 if res["before_rule"] else ""))
        return
    waits = [w.split(":")[0] for w in res["stopped_waits"]]
    write_manual(None, res["figures"],
                 f"scorecard.py bottasks report: the p35 set, 10 tasks x 3 runs on fixture {res['versions'][0]} "
                 f"(scripts/measure/fixtures/p35), {res['passed']} of 30 runs passed with no owner input; "
                 f"{len(waits)} runs were stopped while they waited for the owner"
                 + (f" (one touch each: {', '.join(waits)})" if waits else "") + f"; raw lines {', '.join(res['files'])}")


def chat_open_verdict(opens, want):
    """(measurelib.chat_open figures, why it is not written or None): written only when all `want` opens have a mark."""
    import measurelib as ml
    r = ml.chat_open(opens)
    why = ([f"{r['misses']} opens with no chat-drawn mark in 5 s"] if r["misses"] else []) + \
          ([f"{r['n']} marked opens of the {want} asked"] if r["n"] < want else [])
    return r, "; ".join(why) or None


def chatopen_cmd(a):
    """p33's long-chat open in a visible window: interact_window.py's measure app (its driver page, own bundle id)
    on the RC core, row chat-open-mark; the page clock times leave the page over the driver's 127.0.0.1 sink."""
    import interact_window as iw
    import release as rel
    from lib import clean_env
    os.environ.setdefault("CARGO_BUILD_JOBS", "2")
    core = iw.TARGET / "release/nunchiro"
    if a.no_build:
        sink = iw.win.Sink(json.loads((iw.Q4W / "sink.json").read_text())["port"])
    else:
        # NUNCHIRO_BUILD: an RC CLI, which refuses to start a core on the owner's home (startup.py build).
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "nunchiro"], cwd=ROOT, check=True,
                       env=dict(os.environ, CARGO_TARGET_DIR=str(iw.TARGET), NUNCHIRO_BUILD="1"))
        sink = iw.win.Sink()
        iw.build(sink.port)
    if not (core.is_file() and iw.APP.is_file()):
        raise SystemExit(f"no build at {core} and {iw.APP}; run without --no-build")
    rel.CORE = core
    home = fresh("ns-sh-")  # a fresh HOME too, as restored_launch: the fixture never reads ~/.claude
    rel.clean_env = lambda extra=None: clean_env(dict(extra or {}, HOME=str(home)))
    try:
        res, out = iw.measure(sink, a.repeats, 0, a.max_load, ["chat-open-mark"], tag="chatopen",
                              timeout=60 + 30 * a.repeats)  # about 5 s per open; a stuck driver ends the run
    finally:
        rel.clean_env = clean_env
    (out / "result.json").write_text(json.dumps(res, indent=1, ensure_ascii=False))
    row = res["raw"].get("chat-open-mark") or {}
    if res.get("fatal") or row.get("error") or "opens" not in row:
        raise SystemExit(f"not written: the driver stopped ({res.get('fatal') or row.get('error') or 'no chat-open-mark row'}); "
                         f"see {out / 'result.json'}")
    r, why = chat_open_verdict(row["opens"], a.repeats)
    print(json.dumps({k: r[k] for k in ("n", "misses", "median_ms", "p95_ms", "max_ms", "values")}))
    if why:
        print(f"not written: {why}")
        sys.exit(1)
    now = time.strftime("%Y-%m-%d %H:%M")
    write_manual(a.out, dict(chat_open_5000_ms=r["median_ms"]),
                 f"scorecard.py chatopen {now}: the measure app's visible window (own bundle id, fresh HOME and NUNCHIRO_HOME) "
                 f"on the RC core, {res['sessions']} sessions incl. the {iw.ia.LONG_EVENTS}-event fixture chat (no model); "
                 f"{r['n']} opens (another session selected, then the chat's tree row, its tab closed), press to the page's "
                 f"nunchiro:chat-drawn mark: median {r['median_ms']} ms, p95 {r['p95_ms']} ms, max {r['max_ms']} ms, "
                 f"misses {r['misses']}; 1-min load {res['load_start']} to {res['load_end']}; raw {out.name}/result.json")


def stream8_verdict(row):
    """(stream8_worst_frame_ms, why it is not written or None) from paint.py's stream-8-webkit row: the median of the
    repeats' worst frames, written only when every repeat ran, painted all 8 end markers and drew unthrottled frames."""
    if row.get("not_run"):
        return None, row["not_run"]
    why = ([f"{row['skipped_repeats']} repeats not run"] if row.get("skipped_repeats") else []) + \
          ([f"end markers painted {row['painted']} of 8"] if any(p != 8 for p in row["painted"]) else []) + \
          (["frames throttled (idle rAF under the floor), frame figures invalid"] if not row["frames_valid"] else [])
    return (None, "; ".join(why)) if why else (statistics.median(row["worst_frame_ms"]), None)


def measure_core_paint(no_build, *args):
    """(result.json of paint.py, its folder): paint.py with `args` and --no-record on the measure core (release
    optimisation with debug assertions, MEASURE_TARGET + "-assert"), detached from any Nunchiro holder."""
    import interact_window as iw
    os.environ.setdefault("CARGO_BUILD_JOBS", "2")
    # The page takes its window token straight from the core, which a release core gives only to the app (peer.rs
    # is_app); its test seam is debug assertions on a throwaway home. So: release optimisation with debug assertions,
    # in a target of its own.
    target = iw.TARGET.with_name(iw.TARGET.name + "-assert")
    core = target / "release/nunchiro"
    if not no_build:
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "nunchiro"], cwd=ROOT, check=True,
                       env=dict(os.environ, CARGO_TARGET_DIR=str(target), NUNCHIRO_BUILD="1",
                                CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS="true"))
    if not core.is_file():
        raise SystemExit(f"no build at {core}; run without --no-build")
    runs = ROOT / ".scratch/measure"
    before = set(runs.glob("*-paint")) if runs.is_dir() else set()
    env = {k: v for k, v in os.environ.items() if not k.startswith("NUNCHIRO_")}
    # Detached, as `tests` runs: no Nunchiro holder above the run.
    secs, rc, log = outside_holder([sys.executable, "-B", str(HERE / "paint.py"), *args, "--no-record"],
                                   dict(env, NUNCHIRO_MEASURE_CORE=str(core)))
    print(log[-3000:])
    if rc:
        raise SystemExit(f"paint.py ended {rc} after {secs} s; nothing written")
    out = max(set(runs.glob("*-paint")) - before)
    return json.loads((out / "result.json").read_text()), out


def stream8_cmd(a):
    """p33's streaming figure: paint.py's stream phase as the anchor table names it (`--only stream --sizes 8
    --engines webkit --no-record`, fake agents on an RC core, headless WebKit), its row read back into the manual file."""
    res, out = measure_core_paint(a.no_build, "--only", "stream", "--sizes", "8", "--engines", "webkit")
    row = res["rows"]["stream-8-webkit"]
    value, why = stream8_verdict(row)
    if why:
        print(f"not written: {why}; see {out / 'result.json'}")
        sys.exit(1)
    write_manual(a.out, dict(stream8_worst_frame_ms=value),
                 f"scorecard.py stream8 {time.strftime('%Y-%m-%d %H:%M')}: paint.py --only stream --sizes 8 --engines webkit "
                 f"on the RC core built with release optimisation and debug assertions (the page's window token; fake agents, 8 terminals x {res['stream_size'] // 2**20} MiB, headless WebKit "
                 f"{row.get('browser')}); worst frame per repeat {row['worst_frame_ms']} ms, the median written; stalls "
                 f"{row['stalls']}, probe max {row['probe_max_ms']} ms, wall {row['wall_s']} s; 1-min load "
                 f"{res['load_start']} to {res['load_end']}; raw {out.relative_to(ROOT)}/result.json")


PAINT_REPEATS = 5  # the anchor table's `--repeats 5`


def paint_verdict(row, repeats=PAINT_REPEATS):
    """(term_paint_p95_ms, why it is not written or None) from paint.py's paint-busy3-webkit row: its p95 (a missed key
    is judged as the 2 s miss inside it), written only when all `repeats` ran with unthrottled frames."""
    if row.get("not_run"):
        return None, row["not_run"]
    ran = len(row.get("p95_per_repeat", []))
    why = ([f"{repeats - ran} repeats not run"] if ran != repeats else []) + \
          (["frames throttled (idle rAF under the floor), frame figures invalid"] if not row["frames_valid"] else [])
    return (None, "; ".join(why)) if why else (row["p95_ms"], None)


def paint_cmd(a):
    """p15's terminal key to paint as the anchor table names it (`paint.sh --only echo --engines webkit --repeats 5
    --no-record`: 3 busy fake sessions, headless WebKit) on the measure core, its row read back into the manual file."""
    res, out = measure_core_paint(a.no_build, "--only", "echo", "--engines", "webkit", "--repeats", str(PAINT_REPEATS))
    row = res["rows"]["paint-busy3-webkit"]
    value, why = paint_verdict(row)
    if why:
        print(f"not written: {why}; see {out / 'result.json'}")
        sys.exit(1)
    write_manual(a.out, dict(term_paint_p95_ms=value),
                 f"scorecard.py paint {time.strftime('%Y-%m-%d %H:%M')}: paint.py --only echo --engines webkit --repeats 5 on the RC "
                 f"core built with release optimisation and debug assertions (fake agents, 3 busy sessions, headless WebKit "
                 f"{row.get('browser')}); n {row['n']}, misses {row['misses']}, p50 {row['p50_ms']} ms, p95 {row['p95_ms']} ms, "
                 f"max {row['max_ms']} ms, p95 per repeat {row['p95_per_repeat']}; 1-min load {res['load_start']} to "
                 f"{res['load_end']}; raw {out.relative_to(ROOT)}/result.json")


def write_manual(out, values, evidence):
    """An owner-run step's figures into docs/measure/manual-<date>.json (or `out`), other figures kept."""
    path = Path(out) if out else OUT_DIR / f"manual-{time.strftime('%Y-%m-%d')}.json"
    doc = json.loads(path.read_text()) if path.is_file() else dict(date=time.strftime("%Y-%m-%d"), figures={})
    doc["figures"].update({k: dict(value=v, evidence=evidence) for k, v in values.items()})
    path.write_text(json.dumps(doc, indent=1) + "\n")
    print(f"wrote {', '.join(values)} to {path}")


def accuracy_cmd(a):
    """p34's trial (accuracy.py, its arguments passed on); only a counted run writes its figures and p33's prompt
    delivery time (the total median; each side's median and p95 in its evidence)."""
    import accuracy
    res, raw = accuracy.main(a.args)
    if not res["counted"]:
        print(f"not written ({res['mode']}): " + "; ".join(res["not_counted"]))
        return
    t, r = res["figures"]["total"], res["figures"]["remote"]
    names = [k for k in NUMBER_PARTS["p34"] if k != "waited_no_card_min_per_day"]  # the field figure is `waits`
    agents = "; ".join(f"{x['where']} {x['kind']} {x['version']}" for x in res["agents"])
    evidence = (f"scorecard.py accuracy {res['started']}: {res['minutes']} min, {res['prompts']} prompts to 5 real seats "
                f"({agents}), one Claude on the second Mac '{res['machine']}' whose own figures were "
                + ", ".join(f"{k} {r[k]}" for k in names) + f"; counts {t['counts']}; raw records {raw.name}")
    write_manual(None, {k: t[k] for k in names}, evidence)
    side = lambda f, where: f"{where}median {f['delivery_median_ms']} ms, p95 {f['delivery_p95_ms']} ms"  # noqa: E731
    write_manual(None, dict(prompt_delivery_ms=t["delivery_median_ms"]),
                 f"scorecard.py accuracy {res['started']}: the send to its exact text above the input box, "
                 f"{t['counts']['sends']} sends to 5 real seats ({agents}): {side(t, '')} in total; "
                 f"{side(res['figures']['local'], 'this Mac ')}; {side(r, 'second Mac ')}; raw records {raw.name}")


def merge_cmd(a):
    out = merge([json.loads(Path(p).read_text()) for p in a.runs])
    Path(a.out).write_text(json.dumps(out, indent=1, ensure_ascii=False) + "\n")
    print(f"wrote {a.out} ({out['repeats']} repeats from {len(a.runs)} runs)")


def check_cmd(a):
    rows = within(json.loads(Path(a.first).read_text()), json.loads(Path(a.second).read_text()))
    for k, (m, lo, hi, ok) in rows.items():
        print(f"{'ok ' if ok else 'OUT'} {k}: second median {m}, first range {lo}-{hi}")
    sys.exit(0 if all(r[3] for r in rows.values()) else 1)


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("--repeats", type=int, default=5)
    r.add_argument("--sessions", type=int, default=20)
    r.add_argument("--idle-secs", type=int, default=30)
    r.add_argument("--sends", type=int, default=20)
    r.add_argument("--settle", type=int, default=20, help="seconds after the window opens and after the sessions start")
    r.add_argument("--no-build", action="store_true")
    r.add_argument("--out")
    o = sub.add_parser("ops")
    o.add_argument("--clones", help="a new folder for the two clean clones, or one an earlier run made; without it no clone build")
    o.add_argument("--out")
    d = sub.add_parser("dev")
    d.add_argument("--target", required=True, help="a new folder, or one an earlier run made (it holds .scorecard-owned)")
    d.add_argument("--out")
    m = sub.add_parser("merge")
    m.add_argument("out")
    m.add_argument("runs", nargs="+")
    c = sub.add_parser("check")
    c.add_argument("first")
    c.add_argument("second")
    p = sub.add_parser("page")
    p.add_argument("results", nargs="?")
    t = sub.add_parser("tests")
    t.add_argument("--target", help="CARGO_TARGET_DIR for the cargo test commands")
    t.add_argument("--out")
    x = sub.add_parser("accuracy", add_help=False)
    x.add_argument("args", nargs=argparse.REMAINDER)
    x = sub.add_parser("waits", add_help=False)
    x.add_argument("args", nargs=argparse.REMAINDER)
    x = sub.add_parser("record", add_help=False)
    x.add_argument("args", nargs=argparse.REMAINDER)
    x = sub.add_parser("bottasks", add_help=False)
    x.add_argument("args", nargs=argparse.REMAINDER)
    w = sub.add_parser("weigh")
    w.add_argument("--secs", type=int, default=60)
    w.add_argument("--out")
    w.add_argument("--rc", action="store_true", help="an RC of its own with 5 real Claude seats; writes rc_idle_mib_5 and "
                   "rc_idle_cpu_pct_5, a lower bound for checking, not the rubric figure (never scored)")
    w.add_argument("--self-test", action="store_true", help="with --rc: the fixture agent, never written")
    w.add_argument("--settle", type=int, default=60, help="with --rc: seconds the seats wait at their prompts first")
    w.add_argument("--no-build", action="store_true")
    k = sub.add_parser("kills")
    k.add_argument("--days", type=float, default=1)
    k.add_argument("--every", type=int, default=60)
    k.add_argument("--report", help="a raw file of an earlier run: its figure, no sampling")
    k.add_argument("--raw", help="where the samples go (default docs/measure/kills-<date>.jsonl)")
    k.add_argument("--home", help="a NUNCHIRO_HOME other than the owner's (a check run; never written)")
    k.add_argument("--out")
    pt = sub.add_parser("paint", help="p15 key to paint: 3 busy fake sessions into headless WebKit, 5 repeats")
    pt.add_argument("--no-build", action="store_true")
    pt.add_argument("--out")
    co = sub.add_parser("chatopen", help="p33 long-chat open; the measure app's window shows and takes the front "
                                         "for about a minute")
    co.add_argument("--repeats", type=int, default=10)
    co.add_argument("--max-load", type=float, default=6.0, help="refuse to start above this 1-min load")
    co.add_argument("--no-build", action="store_true")
    co.add_argument("--out")
    st = sub.add_parser("stream8", help="p33 streaming: 8 fake agents stream 20 MiB each into headless WebKit")
    st.add_argument("--no-build", action="store_true")
    st.add_argument("--out")
    fp = sub.add_parser("fixprs", help="TR3 evidence: the last 10 merged fix pull requests and their red-first proof")
    fp.add_argument("--prs", help='a file with the JSON of "gh pr list --json number,title,body,mergedAt" (default: ask gh)')
    a, rest = ap.parse_known_args()
    if a.cmd in ("accuracy", "waits", "record", "bottasks"):
        # accuracy.py's own options, --help too, in the order given: parse_known_args splits "--days 7" into
        # rest ["--days"] and args ["7"], so the raw argv after the command is passed on instead
        a.args = sys.argv[sys.argv.index(a.cmd) + 1:]
    elif rest:
        ap.error("unrecognized arguments: " + " ".join(rest))
    {"run": run_cmd, "ops": ops_cmd, "dev": dev_cmd, "merge": merge_cmd, "check": check_cmd, "page": page_cmd, "fixprs": fixprs_cmd,
     "tests": tests_cmd, "weigh": weigh_cmd, "accuracy": accuracy_cmd, "waits": waits_cmd,
     "record": record_cmd, "bottasks": bottasks_cmd, "chatopen": chatopen_cmd, "stream8": stream8_cmd,
     "kills": kills_cmd, "paint": paint_cmd}[a.cmd](a)


if __name__ == "__main__":
    main()
