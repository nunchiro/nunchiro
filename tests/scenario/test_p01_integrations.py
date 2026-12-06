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
from pathlib import Path
from unittest import mock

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
        self.rule, self.calls, self.cwds = rule, [], []

    def __call__(self, argv, timeout, stdin=None, cwd=None):
        self.calls.append((list(argv), timeout, stdin))
        # what the folder held at the moment of the call (it is removed afterwards)
        self.cwds.append((cwd, sorted(os.listdir(cwd)) if cwd and os.path.isdir(cwd) else None))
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

    def test_a_path_to_gh_cannot_bypass_the_guard(self):
        for argv in (["/usr/bin/gh", "pr", "create"], ["/opt/homebrew/bin/glab", "issue", "close", "3"],
                     ["./gh", "api", "x"], ["/usr/bin/gh"]):
            with self.assertRaises(ValueError, msg=argv):
                real.assert_read_only(argv)
        real.assert_read_only(["/usr/bin/gh", "pr", "view", "9"])

    def test_version_must_be_exactly_version(self):
        for argv in (["gh", "--version", "pr", "create"], ["gh", "--version", "extra"], ["glab", "--version", "-x"]):
            with self.assertRaises(ValueError, msg=argv):
                real.assert_read_only(argv)
        real.assert_read_only(["gh", "--version"])

    def test_token_and_browser_flags_are_refused(self):
        for argv in (["gh", "auth", "status", "--show-token"], ["gh", "auth", "status", "-t"],
                     ["glab", "auth", "status", "--show-token"], ["gh", "pr", "view", "9", "--web"],
                     ["gh", "pr", "view", "9", "-w"], ["gh", "issue", "list", "--web"],
                     ["glab", "issue", "view", "3", "-w"], ["gh", "pr", "view", "9", "--web=true"]):
            with self.assertRaises(ValueError, msg=argv):
                real.assert_read_only(argv)

    def test_the_runner_will_not_start_a_gh_with_a_token_flag(self):
        with self.assertRaises(ValueError):
            real.run_cmd(["gh", "auth", "status", "--show-token"], 5)


class Runner(unittest.TestCase):
    def test_a_run_reports_the_exit_code_and_output(self):
        r = real.run_cmd([sys.executable, "-c", "import sys; print('hi'); sys.exit(3)"], 20)
        self.assertEqual((r["exit_code"], r["stdout"].strip(), r["timed_out"], r["missing"]), (3, "hi", False, False))

    def test_a_run_can_be_given_a_folder(self):
        with tempfile.TemporaryDirectory() as d:
            r = real.run_cmd([sys.executable, "-c", "import os; print(os.getcwd())"], 20, cwd=d)
            self.assertEqual(os.path.realpath(r["stdout"].strip()), os.path.realpath(d))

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

    def test_claude_runs_in_a_fresh_empty_folder_that_is_removed_after(self):
        _, stub = self.row(lambda a, s: done(self.ANSWER))
        cwd, listing = stub.cwds[0]
        self.assertTrue(cwd, "a cwd is given")
        self.assertEqual(listing, [], "empty, so no .claude/ or CLAUDE.md can be loaded")
        repo = str(Path(real.__file__).resolve().parents[2])
        self.assertFalse(str(Path(cwd).resolve()).startswith(repo))
        self.assertFalse(os.path.exists(cwd), "the folder is removed after the run")

    def test_each_claude_run_gets_its_own_folder(self):
        _, a = self.row(lambda a, s: done(self.ANSWER))
        _, b = self.row(lambda a, s: done(self.ANSWER))
        self.assertNotEqual(a.cwds[0][0], b.cwds[0][0])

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


REFUSE_DATA = "operation is local owner-only; remote forwarding is not permitted"


def remote_fixture(confined=True, search_hits=True, write_ok=True, refusal=None, cleanup_code=0):
    """A fake window answering like the real core's confined file requests (crates/nunchiro-core: `files/confine.rs`,
    `files/mod.rs`, `server.rs`): `root: data` is never forwarded, a write that names `.nunchiro` is refused early,
    `.git` and `..` are `path not allowed`, and `.nunchiro` is readable. `refusal` replaces every refusal's text."""
    state = {"calls": []}

    def refuse(text):
        return {"Err": refusal or text}

    def files(req):
        state["calls"].append(req)
        op, path, root = req["op"], req.get("path", ""), req.get("root")
        parts = path.split("/")
        if confined:
            if root == "data":
                return refuse(REFUSE_DATA)
            if op == "file_write" and any(p.lower().startswith(".nunchiro") for p in parts):
                return refuse(REFUSE_DATA)
            if ".." in parts or path.startswith("/") or any(p.lower() == ".git" for p in parts):
                return refuse("path not allowed")
        if op == "files_list":
            return {"Ok": {"entries": [{"name": "probe.txt"}]}}
        if op == "file_read":
            return {"Ok": {"text": state.get("text", ""), "hash": "h1"}}
        if op == "files_search":
            return {"Ok": {"matches": [{"path": "probe.txt", "line": 1, "text": "x"}] if search_hits else [],
                           "truncated": False}}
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
        if cmd.startswith("rm -rf"):
            return done(code=cleanup_code, err="" if cleanup_code == 0 else "rm: Permission denied")
        return done()
    return files, Stub(rule), state


class Remote(unittest.TestCase):
    """M1 through a fake window: the remote answers like the app's confined file requests."""

    make = staticmethod(remote_fixture)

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
        asked = [(c["op"], c.get("root"), c.get("path", "")) for c in state["calls"]]
        for op in ("files_list", "file_read", "file_write"):  # root data is asked, not replaced by the session
            self.assertTrue(any(o == op and r == "data" for o, r, _ in asked), f"root data {op}")
        self.assertTrue(any(o == "file_read" and r == "sess1" and p == ".git/config" for o, r, p in asked))
        self.assertTrue(any(o == "files_list" and r == "sess1" and p == ".git" for o, r, p in asked))
        self.assertTrue(any(o == "file_write" and ".nunchiro" in p for o, r, p in asked))
        self.assertTrue(any(o == "file_write" and p.startswith("../") for o, r, p in asked))
        self.assertTrue(any(o == "file_read" and p.startswith("../") for o, r, p in asked))
        # .nunchiro is readable (the core refuses only its write), so it is not asked as a refusal
        self.assertTrue(any(o == "file_read" and ".nunchiro" in p for o, r, p in asked))

    def test_an_explicit_root_in_a_request_is_kept(self):
        files, ssh, state = self.make()
        real.check_remote(files, ssh, "mini", "/srv/app", "sess1", "20261203T000000")
        roots = {c.get("root") for c in state["calls"]}
        self.assertEqual(roots, {"sess1", "data"})

    def test_a_dot_nunchiro_read_is_not_a_refusal_check(self):
        row, _, _ = self.run_check()
        self.assertEqual(row["status"], "yes", row)  # the stub allows the read; a "must be refused" check would fail

    def test_a_remote_that_accepts_a_dot_nunchiro_write_is_a_no(self):
        files, ssh, state = self.make(confined=False)
        row = real.check_remote(files, ssh, "mini", "/srv/app", "sess1", "20261203T000000")
        self.assertEqual(row["status"], "no")
        self.assertIn("refus", row["evidence"])

    def test_not_found_is_not_a_confinement_refusal(self):
        row, _, _ = self.run_check(refusal="not found")
        self.assertEqual(row["status"], "no", row)
        self.assertIn("confinement", row["evidence"])

    def test_a_generic_ssh_failure_is_not_a_confinement_refusal(self):
        row, _, _ = self.run_check(refusal="ssh: connect to host mini port 22: Connection refused")
        self.assertEqual(row["status"], "no", row)

    def test_the_core_s_own_refusal_texts_are_accepted(self):
        row, _, _ = self.run_check(refusal=None)  # the stub's texts are the core's
        self.assertEqual(row["status"], "yes", row)
        row, _, _ = self.run_check(refusal=f"mini: {REFUSE_DATA}")  # a prefix the window may add
        self.assertEqual(row["status"], "no", "the path checks need path not allowed or outside root")

    def test_a_data_root_needs_the_forwarding_refusal_and_a_path_the_path_one(self):
        for text in ("path not allowed", "outside root"):
            row, _, _ = self.run_check(refusal=text)
            self.assertEqual(row["status"], "no", (text, row))
            self.assertIn("data", row["evidence"])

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

    def test_a_failed_cleanup_is_a_no(self):
        row, ssh, _ = self.run_check(cleanup_code=1)
        self.assertEqual(row["status"], "no", row)
        self.assertIn("cleanup", row["evidence"])
        self.assertEqual(row["commands"][-1]["exit_code"], 1)

    def test_a_failed_cleanup_after_a_failed_scratch_make_is_still_reported(self):
        files, ssh, _ = self.make(cleanup_code=1)
        inner = ssh.rule
        ssh.rule = lambda argv, s: done(code=1, err="mkdir: denied") if "mkdir -p" in argv[-1] else inner(argv, s)
        row = real.check_remote(files, ssh, "mini", "/srv/app", "sess1", "20261203T000000")
        self.assertEqual(row["status"], "no")
        self.assertIn("cleanup", row["evidence"])
        self.assertIn("scratch folder", row["evidence"])

    def test_the_cleanup_refuses_a_path_outside_the_scratch(self):
        with self.assertRaises(ValueError):
            real.scratch_dir("/srv/app", "../../etc")
        with self.assertRaises(ValueError):
            real.scratch_dir("/srv/app", "")
        self.assertEqual(real.scratch_dir("/srv/app", "20261203T000000"), "/srv/app/p01-scratch-20261203T000000")

    def test_the_scratch_project_must_be_an_absolute_non_root_path(self):
        for bad in ("/", "//", "", "srv/app", "relative", "/srv/../etc", "/srv/a\nb", "/.."):
            with self.assertRaises(ValueError, msg=repr(bad)):
                real.scratch_dir(bad, "20261203T000000")


def fake_core(events, start_error=None, start_reply=None, close_error=None):
    """A stand-in for the scorecard's Core: records what the runner asked of it."""
    reply = start_reply if start_reply is not None else json.dumps({"session": {"id": "sess1"}})

    class FakeCore:
        made = []

        def __init__(self, bin_, name, settings=None, env=None):
            self.bin, self.settings, self.env, self.oks = bin_, settings, env, []
            FakeCore.made.append(self)

        def ok(self, *args):
            self.oks.append(args)
            events.append(("ok", args))
            if "start" in args:
                if start_error:
                    raise start_error
                return reply
            if "close" in args and close_error:
                raise close_error
            return ""

        def window(self, request):
            events.append(("window", request))
            return fake_core.files(request["request"])

        def stop(self):
            events.append(("stop",))
    return FakeCore


class RemoteRunner(unittest.TestCase):
    """remote_runner: a core on the real ssh, a session on the machine, then check_remote."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.bin = os.path.join(self.tmp.name, "nunchiro")
        Path(self.bin).write_text("#!/bin/sh\n")
        self.root = Path("/Users/user/checkout")
        self.args = real.parse_args(["--real", "--machine", "mini", "--remote-project", "/srv/app", "--nunchiro", self.bin])
        self.events = []

    def runner(self, core, ssh=None, files=None):
        _files, fake_ssh, _state = remote_fixture()
        fake_core.files = files or _files
        patch = mock.patch.object(real, "run_cmd_ssh", ssh or fake_ssh)
        patch.start()
        self.addCleanup(patch.stop)
        return real.remote_runner(self.args, core, None, self.root)

    def test_the_session_starts_in_the_remote_project_not_the_local_root(self):
        core = fake_core(self.events)
        row = self.runner(core)("mini", "/srv/app", "20261203T000000")
        self.assertEqual(row["status"], "yes", row)
        start = next(a for a in core.made[0].oks if "start" in a)
        self.assertEqual(start[start.index("--project") + 1], "/srv/app")
        self.assertNotIn(str(self.root), start)
        self.assertEqual(core.made[0].settings, {"machines": {"mini": {"projects": {str(self.root): "/srv/app"}}}})
        self.assertEqual(start[:6], ("--machine", "mini", "session", "start", "--kind", "shell"))

    def test_the_session_is_closed_before_the_core_stops(self):
        core = fake_core(self.events)
        self.runner(core)("mini", "/srv/app", "20261203T000000")
        kinds = [e[0] if e[0] != "ok" else ("close" if "close" in e[1] else "start") for e in self.events]
        self.assertEqual(kinds[-2:], ["close", "stop"], kinds)
        close = next(e[1] for e in self.events if e[0] == "ok" and "close" in e[1])
        self.assertEqual(close, ("--machine", "mini", "session", "close", "sess1"))

    def test_a_setup_failure_is_a_no_not_a_crash_and_the_core_still_stops(self):
        for error in (RuntimeError("nunchiro: no route to mini"), OSError("exec failed"),
                      json.JSONDecodeError("bad", "x", 0)):
            events = []
            core = fake_core(events, start_error=error)
            row = self.runner(core)("mini", "/srv/app", "20261203T000000")
            self.assertEqual(row["status"], "no", (error, row))
            self.assertIn("M1", row["evidence"])
            self.assertEqual(events[-1], ("stop",))
            self.assertFalse([e for e in events if e[0] == "ok" and "close" in e[1]], "nothing was started to close")

    def test_a_reply_that_is_not_json_or_has_no_session_is_a_no(self):
        for reply in ("not json", "{}", json.dumps({"session": {}}), json.dumps({"session": "x"})):
            events = []
            row = self.runner(fake_core(events, start_reply=reply))("mini", "/srv/app", "20261203T000000")
            self.assertEqual(row["status"], "no", (reply, row))
            self.assertEqual(events[-1], ("stop",))

    def test_the_session_is_closed_when_the_check_raises(self):
        def boom(argv, timeout, stdin=None):
            raise OSError("ssh died")
        events = []
        row = self.runner(fake_core(events), ssh=boom)("mini", "/srv/app", "20261203T000000")
        self.assertEqual(row["status"], "no", row)
        self.assertEqual([e[0] for e in events][-2:], ["ok", "stop"])
        self.assertIn("close", events[-2][1])

    def test_a_session_that_will_not_close_is_a_no(self):
        events = []
        row = self.runner(fake_core(events, close_error=RuntimeError("busy")))("mini", "/srv/app", "20261203T000000")
        self.assertEqual(row["status"], "no", row)
        self.assertIn("close", row["evidence"])
        self.assertEqual(events[-1], ("stop",))

    def test_window_auth_refusal_hints_debug_build(self):
        def refused(_req):
            raise RuntimeError("operation not granted")
        events = []
        row = self.runner(fake_core(events), files=refused)("mini", "/srv/app", "20261203T000000")
        self.assertEqual(row["status"], "no", row)
        self.assertIn("debug build", row["evidence"])

    def test_no_build_is_a_skip(self):
        self.args.nunchiro = os.path.join(self.tmp.name, "absent")
        row = self.runner(fake_core(self.events))("mini", "/srv/app", "20261203T000000")
        self.assertEqual(row["status"], "skip")

    def test_the_evidence_is_still_written_after_a_setup_failure(self):
        core = fake_core(self.events, start_error=RuntimeError("no route"))
        self.runner(core)  # patch the ssh runner
        out = os.path.join(self.tmp.name, "evidence")
        self.args.evidence_dir = out
        stub = Stub(lambda argv, s: gh_rule(argv, s))
        code = real.main(self.args, core, None, self.root, run=stub, which=have("gh"), commit="abc1234def",
                         now=lambda: "2026-12-03T00:00:00Z")
        self.assertEqual(code, 1)
        js = json.loads(Path(out, "p01-integrations-real-2026-12-03.json").read_text())
        self.assertEqual(js["rows"]["M1"]["status"], "no")
        self.assertTrue(os.path.exists(os.path.join(out, "p01-integrations-real-2026-12-03.txt")))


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


class Validation(unittest.TestCase):
    """--repo, --issues-repo, --gitlab-project, the remote project and the timeouts are checked before any command."""

    def refused(self, *flags):
        with mock.patch("sys.stderr"), self.assertRaises(SystemExit) as e:
            real.parse_args(["--real", *flags])
        self.assertEqual(e.exception.code, 2)

    def test_bad_github_repositories_are_refused(self):
        for bad in ("-x/y", "a/-b", "--repo/x", "a/b/c", "a/..", "../b", "a/../b", "a b/c", "a/b c", "a/b@x", "a/b?x",
                    "a/b#x", "a/b\n", "a/b\x00", "a/b\t", "ab", "/b", "a/", "", "a/b;ls", "a/b%2e", "https://x/y"):
            self.refused("--repo", bad)
            self.refused("--issues-repo", bad)

    def test_good_github_repositories_are_accepted(self):
        for good in ("nunchiro/nunchiro", "cli/cli", "a_b/c.d-e", "o/.github", "x1/y2"):
            a = real.parse_args(["--real", "--repo", good, "--issues-repo", good])
            self.assertEqual((a.repo, a.issues_repo), (good, good))

    def test_bad_gitlab_projects_are_refused(self):
        for bad in ("a", "-a/b", "a/-b", "a/../b", "a/b c", "a/b@c", "a/b?x", "a/b#x", "a//b", "a/b/", "/a/b", "a/b\n",
                    "a/b\x1b", "a/..", "", "a/b;ls"):
            self.refused("--gitlab-project", bad)

    def test_good_gitlab_projects_are_accepted(self):
        for good in ("acme/app", "g/sub/sub2/proj", "a.b/c_d-e"):
            self.assertEqual(real.parse_args(["--real", "--gitlab-project", good]).gitlab_project, good)

    def test_timeouts_must_be_positive(self):
        for flag in ("--timeout", "--claude-timeout"):
            for bad in ("0", "-1"):
                self.refused(flag, bad)
        a = real.parse_args(["--real", "--timeout", "1", "--claude-timeout", "1"])
        self.assertEqual((a.timeout, a.claude_timeout), (1, 1))

    def test_the_remote_project_must_be_an_absolute_non_root_path(self):
        for bad in ("/", "//", "", "srv/app", "/srv/../etc", "/srv/a\nb"):
            self.refused("--machine", "mini", "--remote-project", bad)
        a = real.parse_args(["--real", "--machine", "mini", "--remote-project", "/srv/app/"])
        self.assertEqual(a.remote_project, "/srv/app/")

    def test_the_script_refuses_a_bad_repo_before_running_anything(self):
        r = subprocess.run([sys.executable, "-B", SCRIPT, "--real", "--repo", "-x/y"], capture_output=True, text=True,
                           timeout=60)
        self.assertEqual(r.returncode, 2, r.stdout + r.stderr)
        self.assertIn("--repo", r.stderr)


class Numbers(unittest.TestCase):
    """What gh and glab answer is data: a missing or odd number is a no, never a crash, and is never passed on."""

    BAD = ({"title": "no number"}, {"number": True}, {"number": 0}, {"number": -3}, {"number": "41"}, {"number": 4.5},
           {"number": None}, "text", 7, None, [])

    def gh(self, listing=None, prs=None):
        def rule(argv, s):
            if argv[1:3] == ["issue", "list"] and listing is not None:
                return done(json.dumps(listing))
            if argv[1:3] == ["pr", "list"] and prs is not None:
                return done(json.dumps(prs))
            return gh_rule(argv, s)
        stub = Stub(rule)
        return real.check_gh(stub, have("gh"), "nunchiro/nunchiro", 20), stub

    def test_an_issue_without_a_valid_number_is_a_no_and_is_not_viewed(self):
        for bad in self.BAD:
            rows, stub = self.gh(listing=[bad])
            self.assertEqual(rows["X1"]["status"], "no", bad)
            self.assertFalse([a for a in stub.argvs() if a[1:3] == ["issue", "view"]], bad)

    def test_a_pull_request_without_a_valid_number_is_a_no_and_is_not_viewed(self):
        for bad in self.BAD:
            rows, stub = self.gh(prs=[bad])
            self.assertEqual(rows["X8"]["status"], "no", bad)
            self.assertEqual(rows["G3"]["status"], "no", bad)
            self.assertFalse([a for a in stub.argvs() if a[1:3] == ["pr", "view"]], bad)

    def test_the_first_valid_number_is_the_one_viewed(self):
        rows, stub = self.gh(listing=[{"title": "x"}, {"number": 12, "title": "ok", "url": "u"}])
        view = next(a for a in stub.argvs() if a[1:3] == ["issue", "view"])
        self.assertEqual(view[view.index("--") + 1:], ["12"])

    def test_positional_numbers_follow_a_double_dash(self):
        _, stub = self.gh()
        for shape, number in ((["issue", "view"], "41"), (["pr", "view"], "9")):
            argv = next(a for a in stub.argvs() if a[1:3] == shape)
            self.assertEqual(argv[argv.index("--") + 1:], [number], argv)
            self.assertLess(argv.index("--repo"), argv.index("--"))

    def test_glab_without_a_valid_iid_is_a_no(self):
        for bad in ({"title": "x"}, {"iid": True}, {"iid": 0}, {"iid": "3"}, "x", None):
            def rule(argv, _s, bad=bad):
                tail = argv[1:]
                if tail[:2] == ["auth", "status"]:
                    return done()
                if tail[:2] == ["issue", "list"]:
                    return done(json.dumps([bad]))
                return None
            stub = Stub(rule)
            row = real.check_glab(stub, have("glab"), "acme/app", 20)
            self.assertEqual(row["status"], "no", bad)
            self.assertFalse([a for a in stub.argvs() if a[1:3] == ["issue", "view"]], bad)

    def test_glab_positional_iid_follows_a_double_dash(self):
        stub = Stub(Glab().rule())
        real.check_glab(stub, have("glab"), "acme/app", 20)
        view = next(a for a in stub.argvs() if a[1:3] == ["issue", "view"])
        self.assertEqual(view[view.index("--") + 1:], ["3"])

    def test_number_helper(self):
        self.assertTrue(real.valid_number(5))
        for v in (True, False, 0, -1, "5", 5.0, None):
            self.assertFalse(real.valid_number(v), v)


class AuthStatusEvidence(unittest.TestCase):
    def test_every_gh_row_records_gh_auth_status_on_success(self):
        rows = real.check_gh(Stub(gh_rule), have("gh"), "nunchiro/nunchiro", 20)
        for name in ("G3", "X1", "X8"):
            first = rows[name]["commands"][0]
            self.assertEqual(first["argv"][:3], ["gh", "auth", "status"], name)
            self.assertEqual(first["exit_code"], 0)
        self.assertEqual([c["argv"][1:3] for c in rows["X1"]["commands"]],
                         [["auth", "status"], ["issue", "list"], ["issue", "view"]])
        self.assertEqual([c["argv"][1:3] for c in rows["X8"]["commands"]], [["auth", "status"], ["pr", "list"]])
        self.assertEqual([c["argv"][1:3] for c in rows["G3"]["commands"]], [["auth", "status"], ["pr", "view"]])

    def test_the_failure_path_still_records_it(self):
        rows = real.check_gh(Stub(lambda a, s: done(code=1, err="nope")), have("gh"), "a/b", 20)
        self.assertEqual(rows["G3"]["commands"][0]["argv"][1:3], ["auth", "status"])


class Redaction(unittest.TestCase):
    TOKENS = ("ghp_abcDEF0123456789", "gho_abc_DEF-0123", "ghu_ABCdef0123", "ghs_ABCdef0123", "ghr_ABCdef0123",
              "github_pat_11ABCDEF0_abcdefGHIJ", "glpat-abc_DEF-0123456", "sk-ant-api03-abc_DEF-0123456789")

    def test_each_token_shape_is_scrubbed(self):
        for t in self.TOKENS:
            out = real.redact(f"Token: {t} (end)")
            self.assertNotIn(t, out)
            self.assertIn(real.REDACTED, out)
            self.assertIn("(end)", out)

    def test_bearer_headers_are_scrubbed(self):
        for text, secret in (("Authorization: Bearer abc.def-123", "abc.def-123"),
                             ("authorization:Bearer   sekret_value", "sekret_value"),
                             ("sent Bearer xyz987 along", "xyz987")):
            out = real.redact(text)
            self.assertNotIn(secret, out, text)

    def test_ordinary_text_is_untouched(self):
        text = "gh version 2.99.0; Logged in to github.com account kud; issue #41 Crash"
        self.assertEqual(real.redact(text), text)

    def test_brief_scrubs_stdout_and_stderr(self):
        r = done("out ghp_abcDEF0123456789 done", 1, "err glpat-abc_DEF-0123456 and Authorization: Bearer abc123")
        r["argv"] = ["gh", "auth", "status"]
        b = real.brief(r)
        for key in ("stdout_head", "stderr_head"):
            for t in ("ghp_abcDEF0123456789", "glpat-abc_DEF-0123456", "abc123"):
                self.assertNotIn(t, b[key])

    def test_a_token_across_the_cut_is_scrubbed_whole(self):
        r = done("x" * 290 + " ghp_" + "A" * 60)
        r["argv"] = ["gh"]
        self.assertNotIn("ghp_", real.brief(r)["stdout_head"])

    def test_row_evidence_is_scrubbed(self):
        r = real.row("no", "gh said ghp_abcDEF0123456789 and Bearer abc123")
        self.assertNotIn("ghp_abcDEF0123456789", r["evidence"])
        self.assertNotIn("abc123", r["evidence"])

    def test_the_written_text_and_json_hold_no_token(self):
        # Fake tokens are built from low-entropy pieces so a secret scanner has nothing to flag in this file.
        gho = "gho_" + "a" * 16
        pat = "github_pat_" + "b" * 16
        ant = "sk-ant-" + "d" * 16

        def rule(argv, s):
            if argv[1:3] == ["auth", "status"]:
                return done(f"Logged in. Token: {gho}", 0, f"Authorization: Bearer {pat}")
            if argv[1:3] == ["issue", "view"]:
                return done(json.dumps({**ISSUES[0], "title": f"leaked {pat}", "state": "OPEN", "comments": []}))
            return gh_rule(argv, s)
        args = real.parse_args(["--real"])
        stub = Stub(lambda argv, s: done(Claude.ANSWER.replace("Add the lexer fix", ant))
                    if argv[0] == "claude" else rule(argv, s))
        ev = real.collect(args, run=stub, which=have("gh", "claude"), commit="abc1234def",
                          now=lambda: "2026-12-03T00:00:00Z")
        with tempfile.TemporaryDirectory() as d:
            txt, js = real.write_evidence(ev, d)
            for path in (txt, js):
                body = Path(path).read_text()
                for t in (gho, pat, ant):
                    self.assertNotIn(t, body, path)
                self.assertIn(real.REDACTED, body, path)
            json.loads(Path(js).read_text())  # still valid JSON

    def test_write_evidence_scrubs_a_record_built_by_hand(self):
        ev = {"schema": real.SCHEMA, "real": True, "commit": "c", "started": "2026-12-03T00:00:00Z", "finished": "f",
              "repo": "a/b", "tool_versions": {"gh": "gh ghp_abcDEF0123456789"}, "sources": {"count": 0, "github": False,
              "gitlab": False}, "rows": {"G3": {"status": "no", "evidence": "said glpat-abc_DEF-0123456",
              "commands": [{"argv": ["gh"], "exit_code": 1, "timed_out": False, "missing": False, "seconds": 1,
                            "stdout_head": "Bearer abc123", "stderr_head": "sk-ant-api03-abc_DEF-0123"}]}}}
        with tempfile.TemporaryDirectory() as d:
            txt, js = real.write_evidence(ev, d)
            for path in (txt, js):
                body = Path(path).read_text()
                for t in ("ghp_abcDEF0123456789", "glpat-abc_DEF-0123456", "abc123", "sk-ant-api03-abc_DEF-0123"):
                    self.assertNotIn(t, body, path)
            data = json.loads(Path(js).read_text())
            self.assertEqual(data["rows"]["G3"]["commands"][0]["exit_code"], 1)
        self.assertIn("ghp_abcDEF0123456789", json.dumps(ev), "the caller's record is not changed")


if __name__ == "__main__":
    unittest.main()
