"""The review record that writes itself: scripts/lane-log.sh, scripts/measure/lane-record-sync.py and, in
scripts/measure-dev-speed.py, the coverage_start line and the session-to-pull-request join. Fixtures only: no gh, no
nunchiro command, no owner file."""
import datetime
import importlib.util
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "scripts/measure"))


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, ROOT / path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


speed = load("devspeed_sync", "scripts/measure-dev-speed.py")
A, B = "a1b2c3d4e5" * 4, "f6e5d4c3b2" * 4


class Tmp(unittest.TestCase):
    def setUp(self):
        old = os.environ.get("TZ")
        os.environ["TZ"] = "UTC"
        time.tzset()
        self.addCleanup(time.tzset)
        self.addCleanup(lambda: os.environ.pop("TZ") if old is None else os.environ.__setitem__("TZ", old))
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        self.record = self.tmp / "lane-record.jsonl"

    def lines(self):
        return [json.loads(x) for x in self.record.read_text().splitlines()]


class LaneLog(Tmp):
    def log(self, *args, **env):
        base = {k: v for k, v in os.environ.items() if not k.startswith("MEASURE_")}
        return subprocess.run(["sh", str(ROOT / "scripts/lane-log.sh"), *args], capture_output=True, text=True,
                              env=dict(base, **dict(dict(MEASURE_LANE_RECORD=str(self.record)), **env)))

    def test_writes_lines_the_reader_takes_with_a_local_time(self):
        for args in (("coverage_start", "--note", 'a "quoted" note'), ("task", "--branch", "lead/x"),
                     ("review", "--pr", "7", "--sha", "abc1234", "--verdict", "accept", "--by", "acceptance")):
            r = self.log(*args, TZ="Etc/GMT-10")
            self.assertEqual(r.returncode, 0, r.stderr)
        got = self.lines()
        self.assertEqual((got[0]["event"], got[0]["note"]), ("coverage_start", 'a "quoted" note'))
        self.assertEqual((got[2]["kind"], got[2]["pr"], got[2]["verdict"]), ("verdict", 7, "accept"))
        for x in got:
            self.assertEqual(datetime.datetime.fromisoformat(x["at"]).utcoffset(), datetime.timedelta(hours=10), x)
        self.assertEqual([x["kind"] for x in speed.read_record(self.record)], ["task", "verdict"])

    def test_a_given_time_wins(self):
        self.assertEqual(self.log("coverage_start", "--at", "2026-11-26T00:00:00+10:00").returncode, 0)
        self.assertEqual(self.lines(), [dict(event="coverage_start", at="2026-11-26T00:00:00+10:00")])

    def test_refuses_a_bad_line_whole(self):
        for bad in ((), ("merged", "--pr", "1"), ("review", "--pr", "1"), ("task",), ("coverage_start", "--pr", "1"),
                    ("coverage_start", "--at", "yesterday")):
            r = self.log(*bad)
            self.assertEqual(r.returncode, 2, (bad, r.stderr))
        self.assertFalse(self.record.exists())

    def test_the_default_record_is_the_one_the_reader_reads(self):
        base = {k: v for k, v in os.environ.items() if not k.startswith("MEASURE_")}
        r = subprocess.run(["sh", str(ROOT / "scripts/lane-log.sh"), "coverage_start"], capture_output=True, text=True,
                           env=dict(base, MEASURE_CI_LOG=str(self.tmp / "ci-main.log")))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(self.lines()[0]["event"], "coverage_start")

    def test_an_unfinished_last_line_is_not_joined_to_the_new_one(self):
        self.record.write_text('{"event": "coverage_start", "at": "2026-11-26T00:00:00Z"}')
        self.assertEqual(self.log("task", "--branch", "b").returncode, 0)
        self.assertEqual(len(self.lines()), 2)


def comment(body, at="2026-11-27T02:00:00Z", who="OWNER"):
    return dict(body=body, createdAt=at, authorAssociation=who)


def verdict(word="accept", sha=A, model="claude-opus-5-5", started="2026-11-27T01:00:00Z"):
    return f"Review verdict: {word} @{sha} by {model}, started {started}"


class Sync(Tmp):
    START = '{"event": "coverage_start", "at": "2026-11-26T00:00:00Z"}\n'

    def sync(self, prs=None, events=None, *args):
        cmd = [sys.executable, "-B", str(ROOT / "scripts/measure/lane-record-sync.py"), *args]
        for flag, data in (("--prs-json", prs), ("--events-json", events)):
            if data is not None:
                path = self.tmp / f"{flag[2:]}.json"
                path.write_text(json.dumps(data))
                cmd += [flag, str(path)]
        return subprocess.run(cmd, capture_output=True, text=True, env=dict(os.environ, MEASURE_LANE_RECORD=str(self.record)))

    def ok(self, *a):
        r = self.sync(*a)
        self.assertEqual(r.returncode, 0, r.stderr)
        return self.lines()

    def test_a_verdict_comment_becomes_a_review_start_and_a_verdict(self):
        self.record.write_text(self.START)
        got = self.ok([dict(number=7, comments=[comment(verdict("reject") + "\n\nTwo findings.")])])
        self.assertEqual(got[1:], [
            dict(at="2026-11-27T01:00:00+00:00", kind="review_start", pr=7, sha=A, model="claude-opus-5-5"),
            dict(at="2026-11-27T02:00:00+00:00", kind="verdict", pr=7, sha=A, verdict="reject", by="acceptance",
                 model="claude-opus-5-5")])

    def test_other_comments_and_other_authors_are_ignored(self):
        self.record.write_text(self.START)
        bodies = ["Looks good: Review verdict: accept", "> " + verdict(), verdict() + " and more",
                  verdict().replace("accept", "maybe"), verdict(sha="<sha>"), verdict(started="today"),
                  verdict(started="2026-11-27T01:00:00"), "Text first\n" + verdict()]
        comments = [comment(b) for b in bodies] + [comment(verdict(), who="NONE"), comment(verdict(), who="CONTRIBUTOR")]
        self.assertEqual(len(self.ok([dict(number=7, comments=comments)])), 1)

    def test_nothing_before_coverage_start_or_since(self):
        self.record.write_text(self.START)
        prs = [dict(number=1, comments=[comment(verdict(), "2026-11-25T23:59:59Z")]),
               dict(number=2, comments=[comment(verdict(), "2026-11-27T02:00:00Z")]),
               dict(number=3, comments=[comment(verdict(), "2026-11-28T02:00:00Z")])]
        # an earlier --since never reaches back over coverage_start
        got = self.ok(prs, None, "--since", "2026-11-01T00:00:00Z")
        self.assertEqual(sorted({x["pr"] for x in got[1:]}), [2, 3])
        self.record.write_text(self.START)
        got = self.ok(prs, None, "--since", "2026-11-28T00:00:00Z")
        self.assertEqual(sorted({x["pr"] for x in got[1:]}), [3])
        self.record.write_text("")
        got = self.ok(prs, None, "--since", "2026-11-28T00:00:00Z")
        self.assertEqual(sorted({x["pr"] for x in got}), [3])

    def test_no_start_point_writes_nothing(self):
        r = self.sync([dict(number=1, comments=[comment(verdict())])])
        self.assertEqual(r.returncode, 2, r.stderr)
        self.assertFalse(self.record.exists())

    def test_a_second_run_adds_nothing_and_old_lines_stay(self):
        old = self.START + "not json\n" + '{"at": "2026-11-27T00:00:00Z", "kind": "ask", "pr": 7}'
        self.record.write_text(old)
        prs = [dict(number=7, comments=[comment(verdict()), comment(verdict(), "2026-11-27T03:00:00Z"),
                                        comment(verdict(model="other-model"))])]
        self.assertEqual(self.sync(prs).returncode, 0)
        once = self.record.read_text()
        self.assertTrue(once.startswith(old + "\n"))
        self.assertEqual(once.count('"verdict":'), 2)  # one per (pull request, commit, reviewer, verdict)
        self.assertEqual(self.sync(prs).returncode, 0)
        self.assertEqual(self.record.read_text(), once)

    def test_core_events_are_kept_once(self):
        self.record.write_text(self.START)
        ms = lambda t: int(speed.iso(t) * 1000)  # noqa: E731

        def team(n, at, **data):
            return dict(id=n, at=ms(at), type="room_message", project="/p", data=dict(kind="team", **data))
        adv = dict(what="advance", seat="s1")
        events = [team(1, "2026-11-25T00:00:00Z", team=adv, act="card"),  # before the start
                  team(2, "2026-11-27T00:00:00Z", team=adv, act="card"),
                  team(3, "2026-11-27T00:01:00Z", team=adv, act="nudge", quiet_min=21),
                  team(4, "2026-11-27T00:02:00Z", team=adv, body="core sent the review's changes to Builder (round 2)"),
                  team(5, "2026-11-27T00:03:00Z", team=adv, act="moved"),
                  dict(id=6, at=ms("2026-11-27T00:04:00Z"), type="state", session="s1", state="working")]
        got = self.ok([], events)[1:]
        self.assertEqual([(x["event"], x["seat"]) for x in got], [("core_card", "s1"), ("stall_nudge", "s1"), ("review_cycle", "s1")])
        self.assertEqual(got[1]["quiet_min"], 21)
        self.assertNotIn("body", json.dumps(got))
        self.assertEqual(len(self.ok([], events)), 4)
        self.assertEqual(speed.read_record(self.record), [])  # they are not asks or verdicts


def pull(number, head, merged="2026-11-27T04:00:00Z", oid=None, created="2026-11-27T00:00:00Z"):
    return dict(headRefName=head, createdAt=created, mergedAt=merged, mergeCommit=dict(oid="m"), title=head, number=number,
                headRefOid=oid, autoMergeEnabledAt=[], commits=[dict(authoredDate=created)], statusCheckRollup=[])


class Measure(Tmp):
    NOW = "2026-11-28T12:00:00Z"

    def measure(self, record, prs, **kw):
        self.record.write_text("".join(json.dumps(x) + "\n" for x in record))
        keep = speed.git
        self.addCleanup(setattr, speed, "git", keep)
        speed.git = lambda *a: "abc1234\n"
        log = self.tmp / "ci-main.log"
        log.write_text("")
        return speed.measure(7, record_path=self.record, log_path=log, now=speed.iso(self.NOW), core=[], prs=prs, runs=[], **kw)

    def test_zero_touches_after_coverage_start_are_measured(self):
        d = self.measure([dict(event="coverage_start", at="2026-11-20T00:00:00Z")], [pull(1, "lead/a")])
        o = d["owner"]
        self.assertEqual((o["measured"], o["lanes"], o["touches"], o["median_per_lane"], o["max_wait_min"]), ("whole", 1, 0, 0, 0))
        self.assertEqual(d["coverage"]["coverage_start"], "2026-11-20 00:00")

    def test_lanes_before_coverage_start_stay_unknown(self):
        prs = [pull(1, "lead/old", created="2026-11-26T00:00:00Z"), pull(2, "lead/new")]
        d = self.measure([dict(event="coverage_start", at="2026-11-26T12:00:00Z")], prs)
        self.assertEqual((d["owner"]["measured"], d["owner"]["lanes"]), ("part", 1))
        self.assertEqual(["owner_touches" in r for r in d["lanes"]], [False, True])

    def test_a_coverage_start_after_the_window_covers_nothing(self):
        d = self.measure([dict(event="coverage_start", at="2026-12-20T00:00:00Z")], [pull(1, "lead/a")])
        self.assertEqual((d["owner"]["measured"], d["owner"]["touches"], d["coverage"]["coverage_start"]), (None, None, None))

    def test_without_the_line_zero_touches_stay_unknown(self):
        d = self.measure([], [pull(1, "lead/a")])
        self.assertEqual((d["owner"]["measured"], d["owner"]["touches"]), (None, None))

    def test_a_short_commit_id_is_the_head_it_starts(self):
        v = lambda sha, model: dict(at="2026-11-27T01:00:00Z", kind="verdict", pr=1, sha=sha, verdict="accept", model=model)  # noqa: E731
        d = self.measure([v(A[:9], "x"), v(A, "y")], [pull(1, "lead/a", oid=A)])
        self.assertEqual((d["lanes"][0]["changed_after_accept"], d["lanes"][0]["review_rounds"]), (False, 1))
        d = self.measure([v(B[:9], "x")], [pull(1, "lead/a", oid=A)])
        self.assertTrue(d["lanes"][0]["changed_after_accept"])


class Join(Tmp):
    HEADS = ("ops/pushed", "ops/switched", "ops/refspec", "ops/created", "ops/seated", "ops/leaks", "ops/ci-leaks", "ops/gone")

    def landed(self):
        return speed.pr_merges([pull(n, h) for n, h in enumerate(self.HEADS, 1)], 0)

    def claude(self, name, folder="-w-nunchiro-t3-1", commands=(), branch=None, first="hello", at="2026-11-27T01:00:00Z"):
        d = self.tmp / "claude/projects" / folder
        d.mkdir(parents=True, exist_ok=True)
        more = dict(gitBranch=branch) if branch else {}
        rows = [dict(type="user", timestamp=at, message=dict(content=first), **more),
                dict(type="assistant", timestamp=at, message=dict(id=name, model="claude-opus-5-5", usage=dict(input_tokens=1),
                     content=[dict(type="tool_use", input=dict(command=c)) for c in commands]), **more)]
        (d / f"{name}.jsonl").write_text("".join(json.dumps(x) + "\n" for x in rows))

    def joined(self, codex=None):
        landed = self.landed()
        ss = speed.sessions([str(self.tmp / "claude")], codex, speed.iso("2026-11-20T00:00:00Z"), set())
        return [(sorted(landed[i]["branch"] for i in got), builder) for _, got, builder in speed.join(ss, landed)]

    def one(self, **kw):
        shutil.rmtree(self.tmp / "claude", ignore_errors=True)
        self.claude("s", **kw)
        return self.joined()[0]

    def test_the_commands_that_name_a_lanes_branch(self):
        for cmd, branch in (("git push -u github ops/pushed 2>&1", "ops/pushed"),
                            ("git push upstream ops/pushed", "ops/pushed"),
                            ("git fetch github main && git switch -c ops/switched github/main", "ops/switched"),
                            ("git checkout -b ops/switched github/main", "ops/switched"),
                            ("git push -q origin HEAD:ops/refspec", "ops/refspec"),
                            ("git push github +HEAD:refs/heads/ops/refspec", "ops/refspec"),
                            ("gh pr create -R nunchiro/nunchiro --base main --head ops/created --title t", "ops/created")):
            self.assertEqual(self.one(commands=[cmd]), ([branch], True), cmd)

    def test_commands_that_only_name_a_branch_do_not_join(self):
        for cmd in ("git push github --delete ops/pushed", "git push --delete github ops/pushed", "git push github :ops/pushed",
                    "gh pr list --head ops/created", "git checkout ops/switched", "git log github/ops/pushed"):
            self.assertEqual(self.one(commands=[cmd]), ([], False), cmd)

    def test_the_branch_the_transcript_records(self):
        self.assertEqual(self.one(branch="ops/seated"), (["ops/seated"], False))
        self.assertEqual(self.one(branch="main"), ([], False))
        # another repository's branch of the same name
        self.assertEqual(self.one(branch="ops/seated", folder="-w-elsewhere-t3-1"), ([], False))
        # a branch name used again after the pull request merged
        self.assertEqual(self.one(branch="ops/seated", at="2026-11-27T05:00:00Z"), ([], False))
        # the pull request the first message names says more than where the session sat
        self.assertEqual(self.one(branch="ops/seated", first="Review PR #1"), (["ops/pushed"], False))

    def test_a_pull_request_of_another_repository_does_not_join(self):
        self.assertEqual(self.one(first="see https://github.com/someone/other/pull/1"), ([], False))
        self.assertEqual(self.one(first=f"see https://github.com/{speed.REPO}/pull/1"), (["ops/pushed"], False))

    def test_a_folder_takes_the_longest_branch_name_it_ends_with(self):
        self.assertEqual(self.one(folder="-w-nunchiro-worktrees-ci-leaks"), (["ops/ci-leaks"], False))

    def test_a_codex_rollout_joins_by_the_branch_it_records(self):
        now = datetime.date.today()
        d = self.tmp / "codex" / f"{now:%Y/%m/%d}"
        d.mkdir(parents=True)
        for name, url in (("a", f"https://github.com/{speed.REPO}.git"), ("b", "https://github.com/someone/other.git")):
            meta = dict(cwd="/w/seat", git=dict(branch="ops/seated", repository_url=url))
            (d / f"{name}.jsonl").write_text(json.dumps(dict(type="session_meta", timestamp="2026-11-27T01:00:00Z", payload=meta)) + "\n")
        self.assertEqual(self.joined(str(self.tmp / "codex")), [(["ops/seated"], False), ([], False)])


if __name__ == "__main__":
    unittest.main()
