#!/usr/bin/env python3
"""The main CI log (ticket 1148): the GitHub Actions runs of ci.yml on main and the owner installs made by hand, in
the line format scorecard.py parse_main_log and parse_deploys read.

  python3 -B scripts/measure/ci-log.py [--since LOCAL-TIME] [--runs FILE] [--history FILE --history-start DATE]
  python3 -B scripts/measure/ci-log.py --install SHA --rc N "the line owner-install.sh printed"

It writes ci-main.log (the file MEASURE_CI_LOG names, default the main checkout's .scratch/fable/ci-main.log) and
replaces it whole on every run: a "# first day <date>" line that dates the log for its readers, then --history as it
is (an earlier log in the same line format, whose first line is on --history-start; read only, so the runs before the
PR flow still count in "the last 30 runs"), then one "testing <sha>" line per run at its start and "GREEN <sha>" or
"RED <sha>: ..." at its end, then the lines of ci-installs.log (beside ci-main.log).

A failed run whose only failures are GitHub capacity cancels (owner decision 2026-12-01, method) ends in
"INFRA <sha>: Actions run <id> (runner not acquired)" instead of RED: every failed or cancelled job of the attempt
except `gate` (which fails because of them) carries GitHub's annotation "The job was not acquired by Runner
of type hosted even after multiple attempts" and ran 0 steps, there is at least one, and every skipped job except `gate` needs one of them or needs only jobs that succeeded
(ci.yml `needs`). The scorecard counts such a run neither green nor red. Each failed attempt's jobs are read with
"gh api .../actions/runs/<id>/attempts/<n>/jobs" and each failed or cancelled job's annotations with
"gh api .../check-runs/<job id>/annotations".

--install adds one line to ci-installs.log (exit 0: "owner install <sha>: <line>"; 3 or 4: "owner wait", which is no
outcome; any other: "owner install <sha>: FAILED: ..."), then writes the log again. It installs nothing.

The log has times only and its readers start a new day when a time is earlier than the one before. So for every
midnight between two lines this script writes a "23:59:59" and a "00:00:00" line that repeat main's state (GREEN or
RED of commit 0000...): the readers count the day and nothing else. Times are local.
Read only on GitHub ("gh run list", and "gh api .../actions/runs/<id>/attempts/<n>" for the earlier attempts of a
rerun: every attempt is a gate run of its own). MEASURE_REPO names the repository (default nunchiro/nunchiro).

Which run is a main tip's (owner decision 2026-11-30, method): each commit on main since --since is read from its
merge-queue run of the same commit, every attempt, and only from a run that ran the Rust jobs (rust-build not
skipped: the tests ran, or the build they need failed). A push run of a commit the queue already tested runs no test
job, so it would read green without testing anything. A tip with no such queue run (a bypass of the queue, or a run
from before the queue) is read from its push run, under the same rule. A tip with neither (a docs-only or window-only
change, whose Rust jobs were skipped) gives no line. Limit: a queue run that landed is green by construction, so red
comes only from failed earlier attempts.

A main tip whose red run .github/workflows/auto-revert.yml answered with a revert pull request (its body says "This
reverts commit <sha>.") gets a "culprit <sha>" line at the pull request's opening: parse_deploys counts it as a landing
that broke main, and reverts_landed lists the revert once it lands, so DP2 compares the two lists.

Runs on main overlap, and parse_deploys ends a red episode at any GREEN line. So the GREEN of a commit older than the
newest red commit of the open episode (an older tip that ended late, or its rerun) is held back and written right
after the GREEN that really ends the episode: it is a gate run, it restores nothing. Until then its run reads as
still going, and its minutes then run to that later time: both make the score worse, never better.
shortcut: a commit is rerun again while its green is held: that green is not counted; give the held line its own
testing line when that is ever seen.
shortcut: the last 500 runs; older ones leave the log (the --history part stays).
"""
import argparse, datetime, json, os, re, subprocess, sys, time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import scorecard  # noqa: E402  (where the log goes)

REPO = os.environ.get("MEASURE_REPO") or "nunchiro/nunchiro"
OUT = scorecard.CI_LOG
INSTALLS = OUT.parent / "ci-installs.log"
ZERO, FIRST = "0" * 40, ("", 0)
NOT_ACQUIRED = "The job was not acquired by Runner of type hosted even after multiple attempts"


def local(utc):
    return datetime.datetime.fromisoformat(utc.replace("Z", "+00:00")).astimezone().replace(tzinfo=None)


def end_of(text, start):
    """(time of the last line, main is red) of a log whose first line is on the date 'start', days counted as the
    readers count them (parse_deploys counts on the testing, GREEN and RED lines only; on the history log of
    2026-11-20 to 11-25 both ways give the same day, 2026-11-25)."""
    day, last, red = 0, None, False
    for m in re.finditer(r"^(\d\d):(\d\d):(\d\d) (\S+)", text, re.M):
        t = int(m[1]) * 3600 + int(m[2]) * 60 + int(m[3])
        day += last is not None and t < last
        last, red = t, {"RED": True, "GREEN": False}.get(m[4], red)
    if last is None:
        return None, False
    return datetime.datetime.combine(start, datetime.time()) + datetime.timedelta(days=day, seconds=last), red


attempts = scorecard.attempts  # shared with scripts/measure-dev-speed.py


def build(old, start, runs, installs=(), since="0001-01-01", reverts=()):
    """The whole log. old, start: the history log and the date of its first line; runs: one row per attempt
    (attempts()); installs: the lines of ci-installs.log; since: runs created before it (local time, ISO) are left out;
    reverts: revert pull requests (createdAt, body), each naming the main tip it reverts (culprits())."""
    at, red = end_of(old, start) if old.strip() else (None, False)
    rows = []  # (time, line, the run's creation time and id: a run is created by its push, so they order the commits on main)
    for r in runs:
        if local(r["createdAt"]) < datetime.datetime.fromisoformat(since):
            continue
        sha, c, commit = r["headSha"], r.get("conclusion"), (r["createdAt"], r["databaseId"])
        rows.append((local(r["startedAt"]), f"testing {sha}", commit))
        if r["status"] == "completed":
            rows.append((local(r["updatedAt"]), f"GREEN {sha}" if c == "success" else
                         f"INFRA {sha}: Actions run {r['databaseId']} (runner not acquired)" if r.get("infra") else
                         f"RED {sha}: Actions run {r['databaseId']}" if c in ("failure", "timed_out") else
                         f"red at {sha} with no named failure ({c}): infra or unnamed", commit))
    for created, sha in culprits(reverts):
        if local(created) >= datetime.datetime.fromisoformat(since):
            rows.append((local(created), f"culprit {sha}", FIRST))
    for line in installs:
        ts, _, rest = line.partition(" ")
        rows.append((datetime.datetime.fromisoformat(ts), rest, FIRST))
    out = [old.rstrip("\n")] if at else []
    first_day = start if at else min((r[0] for r in rows), default=None)
    newest_red, held = FIRST, []  # of the open red episode; FIRST for one the old log left open: every commit here is newer
    for t, text, commit in sorted((r for r in rows if not at or r[0] > at), key=lambda r: r[0]):  # stable: testing before its verdict
        kind = text.split()[0]
        if kind == "GREEN" and red and commit < newest_red:
            held.append(text)
            continue
        for d in range((t.date() - at.date()).days if at else 0):
            mark = f"{'RED' if red else 'GREEN'} {ZERO} day {at.date() + datetime.timedelta(days=d + 1)}"
            out += ["23:59:59 " + mark, "00:00:00 " + mark]
        out += [f"{t:%H:%M:%S} {text}"] + ([f"{t:%H:%M:%S} {h}" for h in held] if kind == "GREEN" else [])
        at = t
        if kind == "RED":
            newest_red, red = max(newest_red, commit) if red else commit, True
        elif kind == "GREEN":
            red, held = False, []
    return "".join(f"{x}\n" for x in ([f"# first day {first_day:%Y-%m-%d}"] if first_day else []) + out)


def ci_needs(text):
    """{job key: the jobs it needs} from a workflow file (one-line `needs: x` or `needs: [x, y]`, as ci.yml writes them)."""
    out, job = {}, None
    for line in text.splitlines():
        m = re.match(r"^  ([\w-]+):\s*$", line)
        if m:
            job = m[1]
        m = re.match(r"^    needs:\s*\[?([^\]#]*)\]?", line)
        if m and job:
            out[job] = [x.strip() for x in m[1].split(",") if x.strip()]
    return out


def capacity_only(jobs, notes, needs):
    """True when every failed or cancelled job but `gate` was never given a runner (GitHub's NOT_ACQUIRED annotation and
    0 steps), there is at least one, and every skipped job but `gate` is explained: it needs one of them, or needs
    only jobs that succeeded or are themselves explained skips. The last kind covers a skip by its own condition (the
    merge queue skips `app`) and the chain behind a switch that is off: `route` is skipped, so are `watch-idle`,
    `rust-mac`, `web-mac`, `watch-rust` and `watch-web`. jobs: the REST jobs of one attempt; notes(job id): its
    annotation messages; needs: ci_needs() of ci.yml. A matrix job "rust-test (1)" is its key "rust-test"; a key
    passes only when every one of its jobs succeeded."""
    key = lambda j: j.get("name", "").split(" (")[0]  # noqa: E731
    bad = [j for j in jobs if j.get("conclusion") in ("failure", "cancelled", "timed_out") and j.get("name") != "gate"]
    if not bad or not all(not j.get("steps") and any(NOT_ACQUIRED in m for m in notes(j["id"])) for j in bad):
        return False
    lost = {key(j) for j in bad}
    ok = {key(j) for j in jobs} - {key(j) for j in jobs if j.get("conclusion") != "success"}
    skips = {key(j) for j in jobs if j.get("conclusion") == "skipped" and j.get("name") != "gate"}
    explained, grew = set(), True
    while grew:  # a skip behind an explained skip is explained in turn: route, then watch-idle, then rust-mac
        more = {k for k in skips - explained if lost & set(needs.get(k, ())) or set(needs.get(k, ())) <= ok | explained}
        explained, grew = explained | more, bool(more)
    return explained == skips


def mark_infra(runs, jobs_of, notes, needs=None):
    """runs with infra=True on each failed attempt that capacity_only() reads as a capacity cancel.
    jobs_of(run id, attempt n): that attempt's jobs; needs: default ci_needs() of this checkout's ci.yml."""
    needs = ci_needs((Path(__file__).resolve().parents[2] / ".github/workflows/ci.yml").read_text()) if needs is None else needs
    return [dict(r, infra=True) if r["status"] == "completed" and r.get("conclusion") in ("failure", "timed_out")
            and capacity_only(jobs_of(r["databaseId"], r.get("attempt") or 1), notes, needs) else r for r in runs]


def culprits(reverts):
    """(opened, sha) of each revert pull request whose body names a reverted commit, as git revert writes it."""
    out = []
    for r in reverts:
        m = re.search(r"This reverts commit ([0-9a-f]{40})", r.get("body") or "")
        if m:
            out.append((r["createdAt"], m[1]))
    return out


def install_line(sha, rc, line, now):
    """The ci-installs.log line for one run of owner-install.sh (a line for a build that did not land never holds the
    word "installed", which is what parse_main_log counts as landed)."""
    if not re.fullmatch(r"[0-9a-f]{40}", sha):
        sys.exit(f"ci-log: {sha!r} is not a full 40-character commit; the scorecard reads no other form")
    line = " ".join(line.split())
    what = (f"owner install {sha}: {line}" if rc == 0 else f"owner wait {sha}: {line}" if rc in (3, 4) else
            f"owner install {sha}: FAILED: {line.replace('installed', 'in place')}")
    return f"{now:%Y-%m-%dT%H:%M:%S} {what}"


GH_TRIES, GH_WAIT = 4, 5  # GitHub answers a read with a 502 or a cut stream now and then; every call here only reads


def gh(*args):
    for left in range(GH_TRIES - 1, -1, -1):
        r = subprocess.run(["gh", *args], capture_output=True, text=True)
        if not r.returncode:
            return r.stdout
        if left:
            time.sleep(GH_WAIT)
    # a run or an attempt that cannot be read must not leave a log without it
    sys.exit(f"ci-log: gh {' '.join(args[:2])} failed {GH_TRIES} times, {OUT} is unchanged: {r.stderr.strip()}")


def main_runs(tips, queue_runs, push_runs, ran):
    """The runs to log, one per main tip at most (tips: the commits on main; queue_runs, push_runs: "gh run list" rows
    of the merge_group and push runs; ran(run): its Rust jobs ran). The tip's merge-queue runs that ran come first; a
    tip with none falls back to its push runs that ran."""
    out = []
    for sha in tips:
        for pool in (queue_runs, push_runs):
            kept = [r for r in pool if r["headSha"] == sha and ran(r)]
            if kept:
                out += kept
                break
    return out


def gate_verdicts(rows, jobs):
    """Each completed attempt reads as its `gate` job concluded, the run's own conclusion only when it has no gate job
    (a run from before it). A queue run that passed through a copy (ci.yml `runner-1`, `rust-build-2` and the like)
    still holds the job that got no runner, so the run concludes failure while its gate passed. rows: one per attempt in
    the order of attempts() (a run's earlier attempts 1, 2, ..., then its last); jobs(run id, n): [[name, conclusion]]."""
    out, seen = [], {}
    for r in rows:
        n = seen[r["databaseId"]] = seen.get(r["databaseId"], 0) + 1
        if r.get("status") == "completed":
            gate = [c for name, c in jobs(r["databaseId"], n) if name == "gate"]
            if gate:
                r = dict(r, conclusion=gate[0])
        out.append(r)
    return out


def rust_ran(run):
    """The run's rust-build job ran (its latest attempt; the tests need it, so a skip means no test ran), or the MacBook
    built and tested it: ci.yml's QUEUE_MAC_JOBS switch skips rust-build and rust-test when rust-mac passed. A MacBook
    job that did not pass only sent the slot to rust-build, which then counts."""
    jobs = json.loads(gh("api", f"repos/{REPO}/actions/runs/{run['databaseId']}/jobs?per_page=100", "--jq", "[.jobs[] | [.name, .conclusion]]"))
    return any(c != "skipped" if name == "rust-build" else c == "success" for name, c in jobs if name in ("rust-build", "rust-mac"))


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--since", default=os.environ.get("MEASURE_CI_SINCE") or "2026-11-26",
                    help="leave out runs created before this local time (default: the day of the PR-flow cutover; before it a main run had no gate job)")
    ap.add_argument("--runs", help='a file with the JSON of "gh run list" (default: ask gh); earlier attempts are still asked from gh')
    ap.add_argument("--history", help="an earlier log in the same line format, written first as it is")
    ap.add_argument("--history-start", help="with --history: the local date of its first line (YYYY-MM-DD)")
    ap.add_argument("--install", metavar="SHA", help="record one owner-install.sh run of this commit")
    ap.add_argument("--rc", type=int, help="with --install: the exit code of owner-install.sh")
    ap.add_argument("line", nargs="?", help="with --install: the line owner-install.sh printed")
    a = ap.parse_args()
    if bool(a.history) != bool(a.history_start):
        ap.error("--history and --history-start go together")
    if a.install:
        if a.rc is None or not a.line:
            ap.error("--install needs --rc and the line")
        with open(INSTALLS, "a") as f:
            f.write(install_line(a.install, a.rc, a.line, datetime.datetime.now()) + "\n")
    if a.runs:
        runs = json.loads(Path(a.runs).read_text())
    else:
        def listed(*more):
            return json.loads(gh("run", "list", "--repo", REPO, "--workflow", "ci.yml", *more, "--limit", "500",
                                 "--json", "databaseId,attempt,headSha,status,conclusion,createdAt,startedAt,updatedAt"))
        after = datetime.datetime.fromisoformat(a.since).astimezone(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        tips = gh("api", "--paginate", f"repos/{REPO}/commits?sha=main&per_page=100&since={after}", "--jq", ".[].sha").split()
        runs = main_runs(tips, listed("--event", "merge_group"), listed("--branch", "main", "--event", "push"), rust_ran)
    # The auto-revert workflow's pull requests (head revert-<n>-<branch>); with --runs (a fixture) none are asked.
    reverts = [] if a.runs else json.loads(gh("pr", "list", "--repo", REPO, "--state", "all", "--search", "head:revert-",
                                              "--limit", "200", "--json", "createdAt,body"))
    # Order matters: the gate's verdict first (a run that passed through a copy is green), then a still-failed
    # attempt is asked whether only capacity cancels failed it (INFRA).
    runs = gate_verdicts(attempts(runs, lambda run, n: json.loads(gh("api", f"repos/{REPO}/actions/runs/{run}/attempts/{n}"))),
                         lambda run, n: json.loads(gh("api", f"repos/{REPO}/actions/runs/{run}/attempts/{n}/jobs?per_page=100",
                                                      "--jq", "[.jobs[] | [.name, .conclusion]]")))
    runs = mark_infra(runs, lambda run, n: json.loads(gh("api", f"repos/{REPO}/actions/runs/{run}/attempts/{n}/jobs?per_page=100"))["jobs"],
                      lambda job: [x.get("message") or "" for x in json.loads(gh("api", f"repos/{REPO}/check-runs/{job}/annotations"))])
    old = Path(a.history).read_text() if a.history else ""
    installs = [x for x in INSTALLS.read_text().splitlines() if x.strip()] if INSTALLS.is_file() else []
    text = build(old, a.history_start and datetime.date.fromisoformat(a.history_start), runs, installs, a.since, reverts)
    tmp = OUT.with_suffix(".tmp")
    tmp.write_text(text)  # a reader never sees half a log
    tmp.replace(OUT)
    green = re.findall(r"^\d\d:\d\d:\d\d GREEN ([0-9a-f]{40})$", text, re.M)
    print(f"wrote {OUT}: {text.count(' testing ') - old.count(' testing ')} runs, {len(installs)} install lines; "
          f"latest green {green[-1] if green else 'none'}")


if __name__ == "__main__":
    main()
