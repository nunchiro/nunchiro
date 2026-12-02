"""Scorecard p01 `--real` mode (scripts/measure/p01_real.py behind scripts/measure/p01_integrations.py).

No network, no real gh, glab, claude or ssh: every command goes through a stub runner, so these tests check the
command lines the real mode would run (read-only, with a timeout), how a missing tool or a failure is reported, and
the evidence record (Rule 6) the scorecard cites. The default mock mode must stay as it was.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
MEASURE = os.path.join(HERE, "..", "..", "scripts", "measure")
SCRIPT = os.path.join(MEASURE, "p01_integrations.py")
sys.path.insert(0, MEASURE)

import p01_real as real  # noqa: E402

PR_CHECKS = [{"name": "build", "status": "COMPLETED", "conclusion": "SUCCESS"},
             {"name": "lint", "status": "COMPLETED", "conclusion": "FAILURE"}]
ISSUES = [{"number": 41, "title": "Crash", "url": "https://github.com/nunchiro/nunchiro/issues/41"}]
PRS = [{"number": 7, "title": "A change", "url": "https://github.com/nunchiro/nunchiro/pull/7", "state": "MERGED",
        "statusCheckRollup": []},
       {"number": 9, "title": "Another", "url": "https://github.com/nunchiro/nunchiro/pull/9", "state": "OPEN",
        "statusCheckRollup": PR_CHECKS}]
GL_ISSUES = [{"iid": 3, "title": "Login", "web_url": "https://gitlab.com/acme/app/-/issues/3"}]


def done(out="", code=0, err="", timed_out=False, missing=False):
    return {"argv": [], "exit_code": code, "stdout": out, "stderr": err, "timed_out": timed_out,
            "missing": missing, "seconds": 0.01}


class Stub:
    """A runner: answers by a rule, records every argv and timeout."""

    def __init__(self, rule):
        self.rule, self.calls = rule, []

    def __call__(self, argv, timeout, stdin=None):
        self.calls.append((list(argv), timeout, stdin))
        r = dict(self.rule(list(argv), stdin) or done(code=1, err="no rule"))
        r["argv"] = list(argv)
        return r

    def argvs(self):
        return [c[0] for c in self.calls]


def gh_rule(argv, _stdin):
    tail = argv[1:]
    if tail[:2] == ["auth", "status"]:
        return done("Logged in to github.com")
    if tail[:2] == ["issue", "list"]:
        return done(json.dumps(ISSUES))
    if tail[:2] == ["issue", "view"]:
        return done(json.dumps({**ISSUES[0], "state": "OPEN", "comments": []}))
    if tail[:2] == ["pr", "list"]:
        return done(json.dumps(PRS))
    if tail[:2] == ["pr", "view"]:
        return done(json.dumps({"number": 9, "url": PRS[1]["url"], "state": "OPEN", "statusCheckRollup": PR_CHECKS}))
    if tail[:1] == ["--version"]:
        return done("gh version 2.99.0 (2026-01-01)")
    return None


def have(*names):
    return lambda name: f"/usr/bin/{name}" if name in names else None


class Parsing(unittest.TestCase):
    def test_the_real_flags_parse(self):
        a = real.parse_args(["--real", "--machine", "mini", "--remote-project", "/srv/app", "--gitlab-project",
                             "acme/app", "--repo", "nunchiro/nunchiro", "--claude-timeout", "30", "--issues-repo", "cli/cli"])
        self.assertTrue(a.real)
        self.assertEqual((a.machine, a.remote_project, a.gitlab_project, a.repo, a.claude_timeout, a.issues_repo),
                         ("mini", "/srv/app", "acme/app", "nunchiro/nunchiro", 30, "cli/cli"))

    def test_the_defaults_are_read_only_and_bounded(self):
        a = real.parse_args(["--real"])
        self.assertEqual(a.repo, "nunchiro/nunchiro")
        self.assertIsNone(a.machine)
        self.assertIsNone(a.gitlab_project)
        self.assertGreater(a.timeout, 0)
        self.assertGreater(a.claude_timeout, 0)

    def test_the_script_offers_the_real_flags_and_keeps_its_old_ones(self):
        r = subprocess.run([sys.executable, "-B", SCRIPT, "--help"], capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 0, r.stderr)
        for flag in ("--real", "--machine", "--remote-project", "--gitlab-project", "--nunchiro", "--self-test"):
            self.assertIn(flag, r.stdout)

    def test_the_default_mode_self_test_is_unchanged(self):
        r = subprocess.run([sys.executable, "-B", SCRIPT, "--self-test"], capture_output=True, text=True, timeout=60)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("p01_integrations.py self-test ok", r.stdout)

    def test_the_remote_flags_go_together(self):
        with self.assertRaises(SystemExit):
            real.parse_args(["--real", "--machine", "mini"])
        with self.assertRaises(SystemExit):
            real.parse_args(["--real", "--remote-project", "/srv/app"])


class ReadOnly(unittest.TestCase):
    def test_reads_are_allowed(self):
        for argv in (["gh", "auth", "status"], ["gh", "issue", "list", "--repo", "a/b"], ["gh", "issue", "view", "1"],
                     ["gh", "pr", "list", "--repo", "a/b"], ["gh", "pr", "view", "9"], ["gh", "--version"],
                     ["glab", "issue", "list", "-R", "x"], ["glab", "issue", "view", "3"], ["glab", "auth", "status"],
                     ["glab", "--version"]):
            real.assert_read_only(argv)

    def test_writes_are_refused(self):
        for argv in (["gh", "pr", "create"], ["gh", "pr", "merge", "9"], ["gh", "issue", "close", "1"],
                     ["gh", "issue", "comment", "1"], ["gh", "api", "-X", "POST", "x"], ["gh", "repo", "delete"],
                     ["glab", "issue", "note", "3"], ["glab", "issue", "close", "3"], ["glab", "api", "x"],
                     ["gh"], []):
            with self.assertRaises(ValueError, msg=argv):
                real.assert_read_only(argv)

    def test_the_runner_will_not_start_a_write(self):
        with self.assertRaises(ValueError):
            real.run_cmd(["gh", "pr", "create"], 5)


class Runner(unittest.TestCase):
    def test_a_run_reports_the_exit_code_and_output(self):
        r = real.run_cmd([sys.executable, "-c", "import sys; print('hi'); sys.exit(3)"], 20)
        self.assertEqual((r["exit_code"], r["stdout"].strip(), r["timed_out"], r["missing"]), (3, "hi", False, False))

    def test_a_timeout_is_reported_not_raised(self):
        r = real.run_cmd([sys.executable, "-c", "import time; time.sleep(30)"], 1)
        self.assertTrue(r["timed_out"])
        self.assertIsNone(r["exit_code"])

    def test_a_missing_tool_is_reported_not_raised(self):
        r = real.run_cmd(["definitely-not-a-tool-p01"], 5)
        self.assertTrue(r["missing"])
        self.assertIsNone(r["exit_code"])


class Gh(unittest.TestCase):
    def rows(self, rule=gh_rule, which=have("gh")):
        stub = Stub(rule)
        return real.check_gh(stub, which, "nunchiro/nunchiro", 20), stub

    def test_the_commands_are_the_read_only_issue_and_pr_reads(self):
        _, stub = self.rows()
        shapes = [tuple(a[1:3]) for a in stub.argvs()]
        self.assertEqual(shapes, [("auth", "status"), ("issue", "list"), ("issue", "view"), ("pr", "list"),
                                  ("pr", "view")])
        for argv in stub.argvs():
            real.assert_read_only(argv)
            self.assertEqual(argv[0], "gh")
        listing = stub.argvs()[1]
        self.assertEqual(listing[listing.index("--repo") + 1], "nunchiro/nunchiro")
        self.assertTrue(all(c[1] == 20 for c in stub.calls))

    def test_the_pr_with_checks_is_the_one_viewed(self):
        _, stub = self.rows()
        view = stub.argvs()[-1]
        self.assertIn("9", view)
        self.assertNotIn("7", view[3:4])

    def test_g3_x1_x8_are_yes_with_real_output(self):
        rows, _ = self.rows()
        for row in ("G3", "X1", "X8"):
            self.assertEqual(rows[row]["status"], "yes", rows[row])
            self.assertTrue(rows[row]["commands"])
            for c in rows[row]["commands"]:
                self.assertEqual(c["exit_code"], 0)
        self.assertIn("build", rows["G3"]["evidence"])
        self.assertIn("#41", rows["X1"]["evidence"])

    def test_a_failing_gh_is_a_no_with_its_exit_code(self):
        rows, _ = self.rows(lambda argv, _s: done(code=4, err="HTTP 401") if argv[1:3] != ["--version"] else done("v"))
        for row in ("G3", "X1", "X8"):
            self.assertEqual(rows[row]["status"], "no")
            self.assertIn("4", rows[row]["evidence"])

    def test_a_repository_with_no_issues_cannot_show_x1(self):
        def rule(argv, s):
            return done("[]") if argv[1:3] == ["issue", "list"] else gh_rule(argv, s)
        rows, _ = self.rows(rule)
        self.assertEqual(rows["X1"]["status"], "no")
        self.assertEqual(rows["X8"]["status"], "yes")

    def test_a_repository_with_only_closed_issues_still_shows_x1(self):
        def rule(argv, s):
            if argv[1:3] == ["issue", "list"]:
                return done(json.dumps(ISSUES if "all" in argv else []))
            return gh_rule(argv, s)
        rows, stub = self.rows(rule)
        self.assertEqual(rows["X1"]["status"], "yes", rows["X1"])
        states = [a[a.index("--state") + 1] for a in stub.argvs() if a[1:3] == ["issue", "list"]]
        self.assertEqual(states, ["open", "all"])

    def test_x1_can_read_another_repository_than_the_pull_requests(self):
        stub = Stub(gh_rule)
        rows = real.check_gh(stub, have("gh"), "nunchiro/nunchiro", 20, "cli/cli")
        repos = {a[1:3] and tuple(a[1:3]): a[a.index("--repo") + 1] for a in stub.argvs() if "--repo" in a}
        self.assertEqual(repos[("issue", "list")], "cli/cli")
        self.assertEqual(repos[("issue", "view")], "cli/cli")
        self.assertEqual(repos[("pr", "list")], "nunchiro/nunchiro")
        self.assertEqual(repos[("pr", "view")], "nunchiro/nunchiro")
        self.assertEqual(rows["X1"]["status"], "yes")
        self.assertIn("cli/cli", rows["X1"]["evidence"])

    def test_a_missing_gh_is_a_skip_not_a_no(self):
        rows, stub = self.rows(which=have())
        for row in ("G3", "X1", "X8"):
            self.assertEqual(rows[row]["status"], "skip")
            self.assertIn("gh", rows[row]["evidence"])
        self.assertEqual(stub.calls, [])

    def test_a_timeout_is_a_no_that_says_so(self):
        rows, _ = self.rows(lambda argv, _s: done(code=None, timed_out=True) if argv[1] != "--version" else done("v"))
        self.assertEqual(rows["X8"]["status"], "no")
        self.assertIn("timed out", rows["X8"]["evidence"])


class Claude(unittest.TestCase):
    ANSWER = json.dumps({"type": "result", "is_error": False, "result": "Add the lexer fix"})

    def row(self, rule, which=have("claude"), timeout=45):
        stub = Stub(rule)
        return real.check_claude(stub, which, timeout, "haiku"), stub

    def test_one_print_mode_run_with_no_tools_and_a_timeout(self):
        row, stub = self.row(lambda a, s: done(self.ANSWER))
        argv, timeout, stdin = stub.calls[0]
        self.assertEqual(argv[:2], ["claude", "-p"])
        self.assertEqual(argv[argv.index("--tools") + 1], "")
        self.assertIn("--strict-mcp-config", argv)
        self.assertIn("--no-session-persistence", argv)
        self.assertEqual(argv[argv.index("--model") + 1], "haiku")
        self.assertEqual(timeout, 45)
        self.assertIn("diff", stdin)
        self.assertEqual(row["G6"]["status"], "yes")
        self.assertIn("Add the lexer fix", row["G6"]["evidence"])
        self.assertEqual(row["G6"]["commands"][0]["exit_code"], 0)

    def test_a_list_of_events_ending_in_the_result_is_read(self):
        events = json.dumps([{"type": "system"}, {"type": "rate_limit_event"},
                             {"type": "result", "is_error": False, "result": "Add the lexer fix"}])
        row, _ = self.row(lambda a, s: done(events))
        self.assertEqual(row["G6"]["status"], "yes", row)
        self.assertIn("Add the lexer fix", row["G6"]["evidence"])

    def test_a_list_of_events_with_no_result_is_a_no(self):
        row, _ = self.row(lambda a, s: done(json.dumps([{"type": "rate_limit_event"}])))
        self.assertEqual(row["G6"]["status"], "no")

    def test_an_error_answer_is_a_no(self):
        bad = json.dumps({"type": "result", "is_error": True, "result": "not logged in"})
        row, _ = self.row(lambda a, s: done(bad))
        self.assertEqual(row["G6"]["status"], "no")
        self.assertIn("not logged in", row["G6"]["evidence"])

    def test_a_nonzero_exit_is_a_no_with_the_code(self):
        row, _ = self.row(lambda a, s: done(code=2, err="boom"))
        self.assertEqual(row["G6"]["status"], "no")
        self.assertIn("2", row["G6"]["evidence"])

    def test_a_timeout_is_a_no_that_says_so(self):
        row, _ = self.row(lambda a, s: done(code=None, timed_out=True))
        self.assertEqual(row["G6"]["status"], "no")
        self.assertIn("timed out after 45", row["G6"]["evidence"])

    def test_no_claude_is_a_skip(self):
        row, stub = self.row(lambda a, s: done(self.ANSWER), which=have())
        self.assertEqual(row["G6"]["status"], "skip")
        self.assertEqual(stub.calls, [])

    def test_x1_and_x8_rows_are_not_claimed_by_a_claude_run(self):
        row, _ = self.row(lambda a, s: done(self.ANSWER))
        self.assertEqual(set(row), {"G6"})


class Glab(unittest.TestCase):
    def rule(self, signed_in=True):
        def rule(argv, _s):
            tail = argv[1:]
            if tail[:2] == ["auth", "status"]:
                return done(code=0 if signed_in else 1, err="Logged in" if signed_in else "not logged in")
            if tail[:2] == ["issue", "list"]:
                return done(json.dumps(GL_ISSUES))
            if tail[:2] == ["issue", "view"]:
                return done(json.dumps({**GL_ISSUES[0], "notes": []}))
            return done("glab 1.0") if tail[:1] == ["--version"] else None
        return rule

    def test_without_a_project_nothing_is_asked(self):
        stub = Stub(self.rule())
        row = real.check_glab(stub, have("glab"), None, 20)
        self.assertEqual(row["status"], "skip")
        self.assertEqual(stub.calls, [])

    def test_glab_absent_reports_cleanly(self):
        stub = Stub(self.rule())
        row = real.check_glab(stub, have(), "acme/app", 20)
        self.assertEqual(row["status"], "skip")
        self.assertIn("glab", row["evidence"])
        self.assertEqual(stub.calls, [])

    def test_a_signed_in_glab_lists_and_views_read_only(self):
        stub = Stub(self.rule())
        row = real.check_glab(stub, have("glab"), "acme/app", 20)
        self.assertEqual(row["status"], "yes", row)
        for argv in stub.argvs():
            real.assert_read_only(argv)
        listing = next(a for a in stub.argvs() if a[1:3] == ["issue", "list"])
        self.assertEqual(listing[listing.index("-R") + 1], "https://gitlab.com/acme/app")
        self.assertIn("json", listing)

    def test_a_glab_that_is_not_signed_in_is_a_skip_with_the_reason(self):
        stub = Stub(self.rule(signed_in=False))
        row = real.check_glab(stub, have("glab"), "acme/app", 20)
        self.assertEqual(row["status"], "skip")
        self.assertIn("not signed in", row["evidence"])
        self.assertFalse([a for a in stub.argvs() if a[1:3] in (["issue", "list"], ["issue", "view"])])

    def test_the_source_count_follows_what_was_proven(self):
        gh_only = real.sources({"X1": {"status": "yes"}}, {"status": "skip"})
        self.assertEqual(gh_only["count"], 1)
        both = real.sources({"X1": {"status": "yes"}}, {"status": "yes"})
        self.assertEqual(both["count"], 2)
        none = real.sources({"X1": {"status": "no"}}, {"status": "skip"})
        self.assertEqual(none["count"], 0)


class Remote(unittest.TestCase):
    """M1 through a fake window: the remote answers like the app's confined file requests."""

    def make(self, confined=True, search_hits=True, write_ok=True):
        state = {"calls": []}

        def files(req):
            state["calls"].append(req)
            op, path = req["op"], req.get("path", "")
            outside = path.startswith(".nunchiro") or ".." in path.split("/")
            if outside and confined:
                return {"Err": "outside the session folder"}
            if op == "files_list":
                return {"Ok": {"entries": [{"name": "probe.txt"}]}}
            if op == "file_read":
                return {"Ok": {"text": state.get("text", ""), "hash": "h1"}}
            if op == "files_search":
                return {"Ok": {"hits": [{"path": "probe.txt"}] if search_hits else []}}
            if op == "file_write":
                state["text"] = req["text"]
                return {"Ok": {"hash": "h2"}} if write_ok else {"Err": "refused"}
            return {"Err": "unknown"}

        def rule(argv, _stdin):
            state.setdefault("ssh", []).append(argv)
            cmd = argv[-1]
            if "mkdir -p" in cmd:  # the scratch file starts with the marker the check chose
                state["text"] = re.search(r"p01-marker-\w+", cmd).group(0) + "\n"
            if cmd.startswith("cat "):
                return done(state["text"])
            return done()
        return files, Stub(rule), state

    def run_check(self, **kw):
        files, ssh, state = self.make(**kw)
        row = real.check_remote(files, ssh, "mini", "/srv/app", "sess1", "20261203T000000")
        return row, ssh, state

    def test_a_confined_remote_is_a_yes(self):
        row, _, state = self.run_check()
        self.assertEqual(row["status"], "yes", row)
        ops = [c["op"] for c in state["calls"]]
        for op in ("files_list", "file_read", "files_search", "file_write"):
            self.assertIn(op, ops)
        self.assertTrue(any(c["op"] == "files_search" and c.get("names") for c in state["calls"]), "QuickOpen")
        self.assertTrue(any(c["op"] == "files_search" and not c.get("names") for c in state["calls"]), "Search")

    def test_the_refusals_are_asked_for(self):
        _, _, state = self.run_check()
        paths = [(c["op"], c.get("path", "")) for c in state["calls"]]
        self.assertIn(("file_read", ".nunchiro/config"), paths)
        self.assertTrue(any(op == "file_write" and p.startswith(".nunchiro") for op, p in paths))
        self.assertTrue(any(op == "file_write" and p.startswith("../") for op, p in paths))
        self.assertTrue(any(op == "file_read" and p.startswith("../") for op, p in paths))

    def test_a_remote_that_accepts_a_dot_nunchiro_write_is_a_no(self):
        files, ssh, state = self.make(confined=False)
        row = real.check_remote(files, ssh, "mini", "/srv/app", "sess1", "20261203T000000")
        self.assertEqual(row["status"], "no")
        self.assertIn("refus", row["evidence"])

    def test_missing_search_hits_are_a_no(self):
        row, _, _ = self.run_check(search_hits=False)
        self.assertEqual(row["status"], "no")

    def test_a_write_that_does_not_land_on_the_remote_is_a_no(self):
        row, _, _ = self.run_check(write_ok=False)
        self.assertEqual(row["status"], "no")

    def test_ssh_is_batch_mode_with_a_timeout_and_only_touches_the_scratch(self):
        _, ssh, _ = self.run_check()
        self.assertTrue(ssh.calls)
        for argv, timeout, _stdin in ssh.calls:
            self.assertEqual(argv[0], "ssh")
            self.assertIn("BatchMode=yes", argv)
            self.assertIn("mini", argv)
            self.assertLessEqual(timeout, 60)
        cmds = [a[-1] for a in ssh.argvs()]
        self.assertTrue(any("mkdir -p" in c and "p01-scratch-20261203T000000" in c for c in cmds))
        for c in cmds:
            if "rm " in c:
                self.assertIn("/srv/app/p01-scratch-20261203T000000", c)
                self.assertNotIn("rm -rf /srv/app ", c + " ")
        self.assertEqual([c for c in cmds if "git " in c], [])

    def test_the_scratch_directory_is_cleaned_up_even_after_a_failure(self):
        row, ssh, _ = self.run_check(write_ok=False)
        cmds = [a[-1] for a in ssh.argvs()]
        self.assertTrue(any(c.startswith("rm -rf") for c in cmds))

    def test_the_cleanup_refuses_a_path_outside_the_scratch(self):
        with self.assertRaises(ValueError):
            real.scratch_dir("/srv/app", "../../etc")
        with self.assertRaises(ValueError):
            real.scratch_dir("/srv/app", "")
        self.assertEqual(real.scratch_dir("/srv/app", "20261203T000000"), "/srv/app/p01-scratch-20261203T000000")


class Evidence(unittest.TestCase):
    def collect(self, **over):
        args = real.parse_args(["--real"])
        for k, v in over.items():
            setattr(args, k, v)
        stub = Stub(lambda argv, s: done(Claude.ANSWER) if argv[0] == "claude" else gh_rule(argv, s))
        ev = real.collect(args, run=stub, which=have("gh", "claude"), commit="abc1234def", now=lambda: "2026-12-03T00:00:00Z")
        return ev, stub

    def test_the_record_has_the_rule_6_fields(self):
        ev, _ = self.collect()
        self.assertIs(ev["real"], True)
        self.assertEqual(ev["schema"], real.SCHEMA)
        self.assertEqual(ev["commit"], "abc1234def")
        self.assertEqual(ev["started"], "2026-12-03T00:00:00Z")
        self.assertIn("finished", ev)
        self.assertEqual(ev["repo"], "nunchiro/nunchiro")
        self.assertIn("gh", ev["tool_versions"])
        self.assertIn("2.99.0", ev["tool_versions"]["gh"])
        self.assertIsNone(ev["tool_versions"].get("glab"))
        self.assertEqual(ev["sources"]["count"], 1)
        for row in ("G3", "G6", "X1", "X8"):
            self.assertIn(row, ev["rows"])
            self.assertIn(ev["rows"][row]["status"], ("yes", "no", "skip"))
            for c in ev["rows"][row]["commands"]:
                self.assertIn("exit_code", c)
                self.assertIn("argv", c)
        json.dumps(ev)

    def test_rows_that_were_not_asked_are_skips_with_the_reason(self):
        ev, _ = self.collect()
        self.assertEqual(ev["rows"]["M1"]["status"], "skip")
        self.assertIn("--machine", ev["rows"]["M1"]["evidence"])

    def test_the_text_has_one_line_per_row_and_the_real_marker(self):
        ev, _ = self.collect()
        text = real.render_text(ev)
        lines = text.splitlines()
        self.assertIn("real: true", lines[0])
        self.assertIn("abc1234def", text)
        for row in ("G3", "G6", "X1", "X8", "M1"):
            self.assertTrue(any(l.startswith(f"{row} ") for l in lines), row)
        self.assertTrue(any(l.startswith("G3 yes ") for l in lines))
        self.assertTrue(any(l.startswith("M1 skip ") for l in lines))
        self.assertTrue(any(l.startswith("sources 1 ") for l in lines))

    def test_every_gh_and_glab_command_run_was_read_only(self):
        _, stub = self.collect(gitlab_project="acme/app")
        for argv in stub.argvs():
            if argv[0] in ("gh", "glab"):
                real.assert_read_only(argv)

    def test_the_evidence_is_written_to_a_text_and_a_json_file(self):
        ev, _ = self.collect()
        with tempfile.TemporaryDirectory() as d:
            txt, js = real.write_evidence(ev, d)
            self.assertTrue(txt.endswith(".txt") and js.endswith(".json"))
            with open(js) as f:
                self.assertEqual(json.load(f)["commit"], "abc1234def")
            with open(txt) as f:
                self.assertIn("G3 yes", f.read())

    def test_the_exit_code_is_one_on_a_no_and_zero_with_only_skips(self):
        ev, _ = self.collect()
        self.assertEqual(real.exit_code(ev, strict=False), 0)
        self.assertEqual(real.exit_code(ev, strict=True), 1)
        ev["rows"]["G3"]["status"] = "no"
        self.assertEqual(real.exit_code(ev, strict=False), 1)


if __name__ == "__main__":
    unittest.main()
