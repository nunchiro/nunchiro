#!/usr/bin/env python3
"""Writes review verdicts, and optionally what the core did unattended, into the private review record.

  python3 -B scripts/measure/lane-record-sync.py [--since ISO] [--prs-json FILE] [--events | --events-json FILE]

The record is the one scripts/measure-dev-speed.py reads (MEASURE_LANE_RECORD). Lines are only added, each once, so the
script may run again at any time. Nothing older than the record's coverage_start line is written, nor older than
--since: without either it refuses to run, so old pull requests are never copied in.

- Review verdicts: a pull-request comment by the owner, a member or a collaborator whose first line is
    Review verdict: accept|reject @<sha> by <model>, started <ISO time with a zone>
  becomes a review_start line and a verdict line. Read through "gh pr list" (read only), or --prs-json FILE with the
  fields number and comments (body, createdAt, authorAssociation).
- Core events (--events: "nunchiro events --history"; --events-json FILE: the same lines, or a JSON list): the core's
  cards to the user, its stall nudges and its review steps become "event" lines, kept after the journal drops its days.
  The journal keeps no message body, so review steps are only seen in events that still have it.
"""
import argparse, datetime, importlib.util, json, math, re, sys, time
from pathlib import Path

spec = importlib.util.spec_from_file_location("devspeed", Path(__file__).resolve().parents[1] / "measure-dev-speed.py")
speed = importlib.util.module_from_spec(spec)
spec.loader.exec_module(speed)

VERDICT = re.compile(r"Review verdict: (accept|reject) @([0-9a-f]{7,40}) by (\S(?:.*\S)?), started (\S+)")
TRUSTED = ("OWNER", "MEMBER", "COLLABORATOR")  # anyone may comment on a public repository
STEPS = (("core started ", "started"), ("core sent the review's changes to ", "changes"), ("core closed ", "recorded"))
LIMIT = 1000  # the most a GitHub search gives


def zoned(text):
    """The epoch of an ISO time with a zone; None for any other text."""
    try:
        at = datetime.datetime.fromisoformat(text.replace("Z", "+00:00"))
    except ValueError:
        return None
    return at.timestamp() if at.tzinfo else None


def local(t):
    return datetime.datetime.fromtimestamp(t).astimezone().isoformat(timespec="seconds")


def key(x):
    """What makes two record lines the same fact."""
    if x.get("event"):
        return x["event"], x.get("key")
    return x.get("kind"), x.get("pr"), x.get("sha"), x.get("model"), x.get("verdict")


def review_lines(prs, floor):
    for p in prs:
        for c in p.get("comments") or []:
            m = VERDICT.fullmatch((c.get("body") or "").split("\n", 1)[0].rstrip())
            at = zoned(c.get("createdAt") or "")
            started = m and zoned(m[4])
            if started is None or at is None or at < floor or c.get("authorAssociation") not in TRUSTED:
                continue
            about = dict(pr=p["number"], sha=m[2])
            yield dict(at=local(started), kind="review_start", **about, model=m[3])
            yield dict(at=local(at), kind="verdict", **about, verdict=m[1], by="acceptance", model=m[3])


def event_lines(events, floor):
    for e in sorted((e for e in events if e.get("at") is not None), key=lambda e: e["at"]):
        t, data = e["at"] / 1000, e.get("data") or {}
        if t < floor or e.get("type") != "room_message" or (data.get("team") or {}).get("what") != "advance":
            continue
        body = data.get("body") or ""
        step = next((s for start, s in STEPS if body.startswith(start)), None)
        stall = speed.seat_time([e], t)[1][0]  # the reader's own telling of a card from a nudge
        name = "review_cycle" if step else dict(card="core_card", nudge="stall_nudge").get(stall["kind"])
        if not name:
            continue
        line = dict(event=name, at=local(t), key=f"{e.get('id')}:{e['at']}", seat=stall["seat"])
        if step:
            line["step"] = step
        if name == "stall_nudge":
            line["quiet_min"] = stall["quiet_min"]
        yield line


def read_events(path):
    text = Path(path).read_text()
    if text.lstrip().startswith("["):
        return json.loads(text)
    return [json.loads(x) for x in text.splitlines() if x.strip()]


def read_prs(path, floor):
    if path:
        return json.loads(Path(path).read_text())
    day = datetime.datetime.fromtimestamp(floor - speed.DAY, datetime.timezone.utc).date()
    prs = speed.gh_json("pr", "list", "--repo", speed.REPO, "--state", "all", "--limit", str(LIMIT),
                        "--search", f"updated:>={day}", "--json", "number,comments")
    if len(prs) >= LIMIT:
        print(f"only {LIMIT} pull requests read: run again with a later --since for the rest", file=sys.stderr)
    return prs


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--since", help="ISO time with a zone: write nothing older")
    ap.add_argument("--prs-json", help="pull requests as JSON (default: ask GitHub through gh)")
    source = ap.add_mutually_exclusive_group()
    source.add_argument("--events", action="store_true", help="also read the core's event journal of --project")
    source.add_argument("--events-json", help="also read core events from a file")
    ap.add_argument("--project", default=str(Path(speed.scorecard._COMMON).parent) if speed.scorecard._COMMON else None,
                    help="the place whose core events --events reads (default: the main checkout)")
    a = ap.parse_args()
    now = time.time()
    since = None
    if a.since:
        since = zoned(a.since)
        if since is None:
            ap.error(f"--since {a.since!r} is not an ISO time with a zone")
    starts = [t for t in (since, speed.coverage_from(speed.RECORD, now)) if t is not None]
    if not starts:
        ap.error(f"no coverage_start line in {speed.RECORD} and no --since: nothing says from when to copy")
    floor = max(starts)
    try:
        new = list(review_lines(read_prs(a.prs_json, floor), floor))
        events = read_events(a.events_json) if a.events_json else None
    except (OSError, ValueError) as e:
        sys.exit(f"lane-record-sync: not read, nothing written: {e}")
    if a.events:
        events = speed.core_events(a.project, math.ceil((now - floor) / speed.DAY))
        if events is None:
            sys.exit("lane-record-sync: core events not read, nothing written")
    new += event_lines(events or [], floor)
    have = {key(x) for x in speed.timed_lines(speed.RECORD)}
    add = []
    for line in new:
        if key(line) not in have:
            have.add(key(line))
            add.append(line)
    if add:
        speed.append(speed.RECORD, add)
    print(f"added {len(add)} lines to {speed.RECORD}")


if __name__ == "__main__":
    main()
