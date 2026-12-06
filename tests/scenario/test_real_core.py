"""scripts/measure/real_core.py: p01 `--real` through a live core with a pass-through wrapper on PATH.

Offline: the "real" tools here are small scripts in a temp folder and the core is a stand-in object, so these tests check
the wrapper's policy and log, the core's isolated environment, how p01_real judges a row from the core's answer plus the
wrapper's receipt, and browser_tasks.py's PNG check. The run against the real tools is p01_integrations.py --real.
"""
import json
import os
import struct
import subprocess
import sys
import tempfile
import unittest
import zlib
from pathlib import Path
from unittest import mock

HERE = os.path.dirname(os.path.abspath(__file__))
MEASURE = os.path.join(HERE, "..", "..", "scripts", "measure")
sys.path.insert(0, MEASURE)
sys.path.insert(0, HERE)

import browser_tasks  # noqa: E402
import p01_real  # noqa: E402
import real_core  # noqa: E402

REPO = "acme/app"
SCRATCH = "scratch/repo"
PR_URL = f"https://github.com/{REPO}/pull/9"
ISSUE_URL = f"https://github.com/{REPO}/issues/41"
GL_PROJECT = "acme/tools/app"
GL_ISSUE_URL = f"https://gitlab.com/{GL_PROJECT}/-/issues/7"

# A stand-in for the host's real tool: it says what it got, and leaves a mark so a refused call can be seen not to run.
TOOL = """#!/bin/sh
echo ran >> "$0.ran"
printf 'args:%s\\n' "$*"
printf 'home:%s\\n' "$HOME"
printf 'path:%s\\n' "$PATH"
printf 'claude-config:%s\\n' "${CLAUDE_CONFIG_DIR-unset}"
printf 'gh-repo:%s\\n' "${GH_REPO-unset}"
for n in GH_HOST GITLAB_REPO GITLAB_HOST GL_HOST GITLAB_URI GITLAB_API_HOST GITLAB_GROUP; do
  eval "printf '%s:%s\\n' $n \"\${$n-unset}\""
done
printf 'echoed:%s\\n' "${GH_TOKEN-}"
case "$*" in *stdin-please*) /bin/cat ;; esac
echo 'on stderr' >&2
exit ${FAKE_RC:-0}
"""


class Wrapped(unittest.TestCase):
    """Wrappers made for stand-in tools in a temp folder, run as the core would run them."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.host_home = self.root / "host-home"
        self.rig = self.root / "rig"
        real = self.root / "real"
        for d in (self.host_home, self.rig, real):
            d.mkdir()
        self.tools = {}
        for name in ("gh", "glab", "claude", "ssh"):
            p = real / name
            p.write_text(TOOL)
            p.chmod(0o700)
            self.tools[name] = str(p)
        self.log = self.rig / "invocations.jsonl"

    def wrappers(self, write_repo=None, host=None):
        host = {"HOME": str(self.host_home), "PATH": "/usr/bin:/bin", **(host or {})}
        return real_core.make_wrappers(self.rig, self.log, self.tools, host, write_repo)

    def run_tool(self, tool, *args, write_repo=None, env=None, stdin="", host=None):
        bin_dir = self.wrappers(write_repo, host)
        base = {"PATH": f"{bin_dir}:/usr/bin:/bin", "HOME": str(self.rig / "user")}
        return subprocess.run([str(bin_dir / tool), *args], env={**base, **(env or {})}, input=stdin,
                              capture_output=True, text=True, timeout=60)

    def ran(self, tool):
        return Path(self.tools[tool] + ".ran").exists()


class PassThrough(Wrapped):
    def test_a_read_runs_the_real_tool_and_logs_command_argv_and_exit_code(self):
        r = self.run_tool("gh", "pr", "view", PR_URL, "--json", "number", env={"FAKE_RC": "3"})
        self.assertEqual(r.returncode, 3)
        self.assertIn(f"args:pr view {PR_URL} --json number\n", r.stdout)
        self.assertIn("on stderr", r.stderr)
        [seen] = real_core.invocations(self.log)
        self.assertEqual((seen["tool"], seen["argv"], seen["rc"], seen["refused"]),
                         ("gh", ["pr", "view", PR_URL, "--json", "number"], 3, False))
        self.assertEqual(seen["stdout_bytes"], len(r.stdout.encode()))
        self.assertEqual(seen["shape"], "text")

    def test_stdin_reaches_the_real_tool(self):
        r = self.run_tool("ssh", "--", "box", "stdin-please", stdin="the request\n")
        self.assertTrue(r.stdout.endswith("the request\n"), r.stdout)

    def test_the_real_tool_gets_the_host_home_and_path_not_the_cores(self):
        r = self.run_tool("claude", "--version", env={"CLAUDE_CONFIG_DIR": str(self.rig / "claude-data")})
        self.assertIn(f"home:{self.host_home}\n", r.stdout)
        self.assertIn("path:/usr/bin:/bin\n", r.stdout)
        self.assertIn("claude-config:unset\n", r.stdout)
        r = self.run_tool("claude", "--version", env={"CLAUDE_CONFIG_DIR": str(self.rig / "claude-data")},
                          host={"CLAUDE_CONFIG_DIR": "/srv/claude-two"})
        self.assertIn("claude-config:/srv/claude-two\n", r.stdout)

    def test_the_shape_of_a_json_answer_is_recorded_not_its_text(self):
        self.assertEqual(real_core.shape(b'[{"a":1},{"a":2}]'), "json-array(2)")
        self.assertEqual(real_core.shape(b'{"a":1}'), "json-object")
        self.assertEqual(real_core.shape(b""), "empty")
        self.assertEqual(real_core.shape(b"Logged in"), "text")

    def test_concurrent_receipt_appends_never_corrupt_jsonl(self):
        import concurrent.futures
        payload = "x" * 6000  # larger than PIPE_BUF to exercise flock serialization
        def write_one(i):
            real_core._append(self.log, {"id": f"c{i}", "event": "start", "tool": "gh", "argv": [payload]})
            real_core._append(self.log, {"id": f"c{i}", "event": "exit", "rc": 0, "stdout_bytes": 1, "shape": "text"})
        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
            list(pool.map(write_one, range(24)))
        seen = real_core.invocations(self.log)
        self.assertEqual(len(seen), 24)
        self.assertTrue(all(s["rc"] == 0 and s["argv"] == [payload] for s in seen))

    def test_a_started_call_with_no_exit_is_kept_with_no_exit_code(self):
        self.log.write_text(json.dumps({"id": "a", "event": "start", "tool": "ssh", "argv": ["box"]}) + "\n")
        [seen] = real_core.invocations(self.log)
        self.assertIsNone(seen["rc"])


class WritePolicy(Wrapped):
    WRITES = (("gh", "pr", "create", "--repo", REPO), ("gh", "pr", "close", PR_URL), ("gh", "pr", "merge", PR_URL),
              ("gh", "issue", "create", "--repo", REPO), ("gh", "issue", "comment", ISSUE_URL),
              ("gh", "api", "-X", "POST", f"repos/{REPO}/issues"), ("gh", "api", "-XPATCH", f"repos/{REPO}"),
              ("gh", "api", "--method=DELETE", f"repos/{REPO}"), ("gh", "api", f"repos/{REPO}/issues", "-f", "title=x"),
              ("gh", "api", "graphql", "-f", "query=mutation{x}"), ("gh", "repo", "delete", REPO),
              ("gh", "auth", "login"), ("gh", "auth", "status", "--show-token"), ("gh", "auth", "status", "-t"),
              ("gh", "pr", "view", PR_URL, "--web"), ("gh", "--version", "pr", "create"), ("gh",),
              ("glab", "mr", "create", "-R", REPO), ("glab", "issue", "close", "3"), ("glab", "api", "x"),
              ("glab", "issue", "note", "3"))

    def test_every_write_is_refused_by_default_and_the_real_tool_never_runs(self):
        for tool, *args in self.WRITES:
            r = self.run_tool(tool, *args)
            self.assertEqual(r.returncode, real_core.REFUSED, (tool, args, r.stderr))
            self.assertIn("refused", r.stderr)
            self.assertFalse(self.ran(tool), (tool, args))
        seen = real_core.invocations(self.log)
        self.assertEqual(len(seen), len(self.WRITES))
        self.assertTrue(all(s["refused"] and s["rc"] == real_core.REFUSED for s in seen))

    def test_a_write_to_exactly_the_write_repo_is_allowed(self):
        for tool, *args in (("gh", "pr", "create", "--repo", SCRATCH), ("gh", "pr", "create", f"--repo={SCRATCH}"),
                            ("gh", "issue", "create", "-R", SCRATCH),
                            ("gh", "pr", "close", f"https://github.com/{SCRATCH}/pull/2"),
                            ("gh", "api", "-X", "POST", f"repos/{SCRATCH}/issues"),
                            ("gh", "api", "--method", "DELETE", f"/repos/{SCRATCH}/git/refs/heads/x"),
                            ("glab", "mr", "create", "-R", f"https://gitlab.com/{SCRATCH}")):
            self.assertIsNone(real_core.refusal(tool, args, SCRATCH), (tool, args))
        r = self.run_tool("gh", "pr", "create", "--repo", SCRATCH, write_repo=SCRATCH)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(self.ran("gh"))
        self.assertIn(f"gh-repo:{SCRATCH}\n", r.stdout, "a repository gh would infer is the write repo too")

    def test_a_write_elsewhere_or_with_no_target_is_refused_with_a_write_repo(self):
        for tool, *args in (("gh", "pr", "create"), ("gh", "pr", "create", "--repo", REPO),
                            ("gh", "pr", "create", "--repo", SCRATCH + "-two"),
                            ("gh", "pr", "create", "--repo", SCRATCH, "--repo", REPO),
                            ("gh", "pr", "close", "--repo", SCRATCH, PR_URL),
                            ("gh", "pr", "create", "--repo", SCRATCH, "-dR" + REPO),
                            ("gh", "pr", "close", "5"), ("gh", "pr", "close", "--", "--repo", SCRATCH),
                            ("gh", "api", "-X", "POST", f"repos/{REPO}/issues"),
                            ("gh", "api", "-X", "POST", f"repos/{SCRATCH}/../../{REPO}/issues"),
                            ("gh", "api", "--hostname", "evil.example", "-X", "POST", f"repos/{SCRATCH}"),
                            ("gh", "api", "graphql", "-f", "query=mutation{x}"),
                            ("gh", "repo", "delete", SCRATCH, "--repo", SCRATCH),
                            ("gh", "auth", "logout", "--repo", SCRATCH),
                            ("glab", "mr", "create", "-R", f"https://gitlab.example.org/{SCRATCH}")):
            self.assertIsNotNone(real_core.refusal(tool, args, SCRATCH), (tool, args))

    def test_the_reads_the_core_builds_are_allowed(self):
        for tool, *args in (("gh", "--version"), ("gh", "auth", "status"),
                            ("gh", "pr", "view", PR_URL, "--json", "number", "--jq", "{number}"),
                            ("gh", "pr", "diff", PR_URL, "--color", "never"),
                            ("gh", "pr", "list", "--repo", REPO, "--state", "open", "--limit", "30", "--json", "url"),
                            ("gh", "issue", "list", "--repo", REPO, "--state", "open"),
                            ("gh", "issue", "view", ISSUE_URL, "--json", "number"),
                            ("glab", "--version"), ("glab", "auth", "status"),
                            ("glab", "issue", "list", "-R", f"https://gitlab.com/{GL_PROJECT}", "--output", "json"),
                            ("glab", "issue", "view", "7", "-R", f"https://gitlab.com/{GL_PROJECT}", "--comments")):
            self.assertIsNone(real_core.refusal(tool, args), (tool, args))

    def test_claude_may_only_run_print_mode_with_no_tools(self):
        core = [a.format(model="haiku") for a in p01_real.CLAUDE_ARGS]
        self.assertIsNone(real_core.refusal("claude", core))
        self.assertIsNone(real_core.refusal("claude", ["--version"]))
        self.assertIsNone(real_core.refusal("claude", ["auth", "status", "--json"]))
        tools = list(core)
        tools[tools.index("--tools") + 1] = "Bash"
        for args in ([], ["--session-id", "x"], tools, [*core, "--dangerously-skip-permissions"],
                     [a for a in core if a != "--strict-mcp-config"], ["mcp", "add", "x"], ["update"]):
            self.assertIsNotNone(real_core.refusal("claude", args), args)

    def test_a_tool_without_a_policy_is_refused(self):
        self.assertIsNotNone(real_core.refusal("curl", ["x"]))


class Secrets(Wrapped):
    def test_tokens_in_the_environment_arguments_and_output_never_reach_the_log(self):
        env_token = "ghp_" + "e" * 20
        plain = "plain-secret-value-123"
        header = "opaque-header-value-456"
        r = self.run_tool("gh", "pr", "view", PR_URL, "-H", f"X-Auth: {header}", f"--header=Authorization: {header}",
                          f"https://user:{plain}@github.com/a/b", env={"GH_TOKEN": env_token, "ANTHROPIC_API_KEY": plain})
        self.assertIn(env_token, r.stdout, "the stand-in printed it, so the log had a chance to keep it")
        text = self.log.read_text()
        for secret in (env_token, plain, header):
            self.assertNotIn(secret, text)
        self.assertIn(real_core.REDACTED, text)

    def test_the_wrapper_config_holds_no_environment_secret(self):
        token = "ghp_" + "f" * 20
        self.wrappers(host={"GH_TOKEN": token, "ANTHROPIC_API_KEY": token})
        for path in self.rig.rglob("*"):
            if path.is_file():
                self.assertNotIn(token, path.read_text(), path)

    def test_a_refused_claude_start_logs_flag_names_only(self):
        self.run_tool("claude", "--settings", '{"env":{"T":"opaque-settings-value"}}', "--session-id", "abc")
        [seen] = real_core.invocations(self.log)
        self.assertEqual(seen["argv"], ["--settings", "--session-id"])

    def test_the_host_home_is_written_as_a_tilde(self):
        self.run_tool("ssh", "-i", f"{self.host_home}/.ssh/id", "box")
        [seen] = real_core.invocations(self.log)
        self.assertEqual(seen["argv"], ["-i", "~/.ssh/id", "box"])


MINE = "me/scratch"
OTHER = "nunchiro/nunchiro"


class Bypasses(Wrapped):
    """Argument vectors that once passed the policy and would have reached another repository or run claude's tools."""

    def refused(self, tool, write_repo, *vectors):
        for args in vectors:
            self.assertIsNotNone(real_core.refusal(tool, args, write_repo), (tool, args))

    def allowed(self, tool, write_repo, *vectors):
        for args in vectors:
            self.assertIsNone(real_core.refusal(tool, args, write_repo), (tool, args))

    def test_a_link_with_capitals_in_its_scheme_or_host_is_still_a_link(self):
        for link in (f"HTTPS://github.com/{OTHER}/pull/1", f"Https://GitHub.com/{OTHER}/pull/1",
                     f"HTTP://github.com/{OTHER}/pull/1", f" https://github.com/{OTHER}/pull/1",
                     f"ssh://git@github.com/{OTHER}"):
            self.refused("gh", MINE, ["pr", "close", link], ["pr", "close", link, "-R", MINE],
                         ["pr", "close", "-R", MINE, link], ["pr", "close", "-R", MINE, "--", link])
        self.allowed("gh", MINE, ["pr", "close", f"HTTPS://GitHub.com/{MINE}/pull/1"])
        r = self.run_tool("gh", "pr", "close", f"HTTPS://github.com/{OTHER}/pull/1", write_repo=MINE)
        self.assertEqual(r.returncode, real_core.REFUSED, r.stderr)
        self.assertFalse(self.ran("gh"))

    def test_an_encoded_or_odd_api_path_cannot_leave_the_write_repo(self):
        root = f"repos/{MINE}"
        for path in (f"{root}/%2e%2e/%2e%2e/{OTHER}/issues", f"{root}/%2E%2E/%2E%2E/{OTHER}/issues",
                     f"{root}/.%2e/.%2e/{OTHER}/issues", f"{root}/%252e%252e/%252e%252e/{OTHER}/issues",
                     f"{root}/..%2f..%2f{OTHER}/issues", f"{root}/..\\..\\{OTHER}/issues", f"{root}/./issues",
                     f"{root}//issues", f"{root}/..#x", f"{root}/..?x=1", f"{root}-two/issues",
                     f"https://api.github.com/{root}/issues"):
            self.refused("gh", MINE, ["api", "-X", "POST", path])
        self.allowed("gh", MINE, ["api", "-X", "POST", root], ["api", "-X", "POST", f"{root}/issues"],
                     ["api", f"{root}/issues?q=a%20b#top"])

    def test_a_flags_value_never_counts_as_the_target(self):
        for tool, verb, host in (("glab", ["mr", "note", "1"], "gitlab.com"),
                                 ("gh", ["pr", "comment", "1"], "github.com")):
            self.refused(tool, MINE, [*verb, "-m", f"-R{MINE}"], [*verb, "-m", "-R", MINE],
                         [*verb, "-m", f"https://{host}/{MINE}"], [*verb, "-b", f"-R{MINE}"],
                         [*verb, "-b", "-R", MINE], [*verb, "--body", f"https://{host}/{MINE}/pull/1"],
                         [*verb, "--title", f"--repo={MINE}"], [*verb, "-R", MINE])
            self.refused(tool, MINE, [*verb[:2], "-R", MINE, "1", "-m", f"https://{host}/{OTHER}"],
                         [*verb[:2], "-R", MINE, "1", f"--body=HTTPS://{host}/{OTHER}"])
        self.allowed("glab", MINE, ["mr", "note", "-R", MINE, "1", "-m", "see https://gitlab.com/a/b"],
                     ["issue", "close", f"https://gitlab.com/{MINE}/-/issues/3"])
        self.allowed("gh", MINE, ["pr", "comment", "-R", MINE, "1", "-b", "done"],
                     ["pr", "create", "--repo", MINE, "--title", "t", "--body=b", "--head", "me:x", "--draft"])

    def test_a_flag_that_names_another_project_is_refused(self):
        create = ["mr", "create", "-R", MINE]
        self.refused("glab", MINE, [*create, "--target-project", OTHER], [*create, f"--target-project={OTHER}"],
                     [*create, "--source-project", OTHER], [*create, "--project", OTHER], [*create, "--group", "x"],
                     [*create, "-g", "x"], [*create, "--head", OTHER], [*create, "-H", OTHER], [*create, "-R", OTHER],
                     [*create, f"-R{OTHER}"], [*create, f"--repo={OTHER}"], [*create, "--not-yet-known"])
        self.refused("gh", MINE, ["issue", "create", "-R", MINE, "--project", "Roadmap"],
                     ["issue", "create", "-R", MINE, "-p", "Roadmap"],
                     ["issue", "edit", "-R", MINE, "1", "--add-project", "Roadmap"])
        r = self.run_tool("glab", *create, "--target-project", OTHER, write_repo=MINE)
        self.assertEqual(r.returncode, real_core.REFUSED, r.stderr)
        self.assertFalse(self.ran("glab"))

    def test_the_callers_hosts_and_repositories_are_scrubbed_and_a_write_is_pinned(self):
        hostile = {n: "evil.example/x" for n in ("GH_HOST", "GH_REPO", "GITLAB_REPO", "GITLAB_HOST", "GL_HOST",
                                                 "GITLAB_URI", "GITLAB_API_HOST", "GITLAB_GROUP")}
        for tool, verb, pinned in (("glab", ["mr", "create"], "GITLAB_REPO:"), ("gh", ["pr", "create"], "gh-repo:")):
            r = self.run_tool(tool, *verb, "-R", MINE, write_repo=MINE, env=hostile)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertIn(f"{pinned}{MINE}\n", r.stdout)
            self.assertNotIn("evil.example", r.stdout)
            host = "GH_HOST:github.com" if tool == "gh" else "GITLAB_HOST:gitlab.com"
            self.assertIn(f"{host}\n", r.stdout)
            r = self.run_tool(tool, "issue", "list", "-R", MINE, env=hostile)
            self.assertNotIn("evil.example", r.stdout)

    def test_claude_takes_each_flag_once_and_no_flag_as_a_value(self):
        quiet = ["--strict-mcp-config", "--no-session-persistence"]
        self.refused("claude", None, ["-p", "--tools", "Bash", "--tools", "", *quiet],
                     ["-p", "--tools", "", "--tools", "Bash", *quiet],
                     ["-p", "--tools", "", "--permission-mode", "bypassPermissions", "--permission-mode", "manual",
                      *quiet],
                     ["-p", "--tools", "", "--setting-sources", "user", "--setting-sources", "project", *quiet],
                     ["-p", "-p", "--tools", "", *quiet],
                     ["-p", "--model", "--dangerously-skip-permissions", "--tools", "", *quiet])
        r = self.run_tool("claude", "-p", "--tools", "Bash", "--tools", "", *quiet)
        self.assertEqual(r.returncode, real_core.REFUSED, r.stderr)
        self.assertFalse(self.ran("claude"))


class CoreWrites(Wrapped):
    """The gh writes the core itself builds run for the write repository, and a body comes from stdin only."""

    def create(self, repo=MINE, *tail, title="t"):
        """git_write.rs `create_argv`, which sends the body on stdin."""
        return ["pr", "create", f"--repo={repo}", "--head=feature/x", "--base=main", f"--title={title}",
                "--body-file=-", *tail]

    def test_the_argv_the_core_opens_a_pull_request_with_runs(self):
        for args in (self.create(), self.create(MINE, "--draft")):
            self.assertIsNone(real_core.refusal("gh", args, MINE), args)
            self.assertIsNotNone(real_core.refusal("gh", args, None), args)
            self.assertIsNotNone(real_core.refusal("gh", args, SCRATCH), args)
        self.assertIsNotNone(real_core.refusal("gh", self.create(OTHER), MINE))
        r = self.run_tool("gh", *self.create(title="stdin-please"), write_repo=MINE, stdin="the body\n")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("the body\n", r.stdout)

    def test_the_argv_the_core_merges_with_runs(self):
        """pr/mod.rs `merge_argv_with`."""
        merge = ["pr", "merge", f"https://github.com/{MINE}/pull/1", "--squash", "--match-head-commit", "b" * 40]
        for args in (merge, [*merge, "--body=--admin"]):
            self.assertIsNone(real_core.refusal("gh", args, MINE), args)
            self.assertIsNotNone(real_core.refusal("gh", args, None), args)

    def test_a_body_file_may_only_be_stdin(self):
        start = ["pr", "create", f"--repo={MINE}", "--title=t"]
        self.assertIsNone(real_core.refusal("gh", [*start, "--body-file", "-"], MINE))
        self.assertIsNone(real_core.refusal("gh", [*start, "--body-file", "-", "--draft"], MINE))
        for tail in (["--body-file=/etc/passwd"], ["--body-file", "/etc/passwd"], ["--body-file=/tmp/secret"],
                     ["--body-file", "/tmp/secret"], ["--body-file="], ["--body-file"], ["--body-file=./-"],
                     ["--body-file=-x"], ["--body-file=-", "--body-file=/etc/passwd"],
                     ["--body-file", "-", "--body-file", "/etc/passwd"], ["--body-file", "--draft"],
                     ["-F", "/etc/passwd"], ["-F/etc/passwd"], ["-F", "-"], ["-"]):
            self.assertIsNotNone(real_core.refusal("gh", [*start, *tail], MINE), tail)
        for tool, args in (("gh", ["pr", "comment", "-R", MINE, "1", "--body-file=-"]),
                           ("glab", ["mr", "create", "-R", MINE, "--body-file=-"])):
            self.assertIsNotNone(real_core.refusal(tool, args, MINE), (tool, args))
        r = self.run_tool("gh", *start, "--body-file", "/etc/passwd", write_repo=MINE)
        self.assertEqual(r.returncode, real_core.REFUSED, r.stderr)
        self.assertFalse(self.ran("gh"))

    def test_a_read_takes_no_body_file(self):
        vectors = (("gh", ["pr", "view", "--body-file=-"]), ("gh", ["pr", "list", "--body-file=/etc/passwd"]),
                   ("gh", ["pr", "view", "-F", "/etc/passwd"]), ("gh", ["pr", "diff", "--body-file", "/etc/passwd"]),
                   ("gh", ["issue", "list", "-F/etc/passwd"]), ("gh", ["issue", "view", "1", "-F=/etc/passwd"]),
                   ("gh", ["auth", "status", "--body-file"]), ("gh", ["pr", "list", "--", "--body-file=-"]),
                   ("glab", ["mr", "view", "--body-file=/etc/passwd"]),
                   ("glab", ["issue", "view", "1", "--body-file=/etc/passwd"]),
                   ("glab", ["issue", "list", "-F", "/etc/passwd"]))
        for write_repo in (REPO, None):
            for tool, args in vectors:
                self.assertIsNotNone(real_core.refusal(tool, args, write_repo), (tool, args, write_repo))
        # pr/issues.rs `gitlab_view_argv` carries none of them and stays a read
        view = ["issue", "view", "7", "-R", f"https://gitlab.com/{GL_PROJECT}", "--comments", "--per-page", "100",
                "--output", "json"]
        self.assertIsNone(real_core.refusal("glab", view, None))
        r = self.run_tool("gh", "pr", "view", "-F", "/etc/passwd")
        self.assertEqual(r.returncode, real_core.REFUSED, r.stderr)
        self.assertFalse(self.ran("gh"))


class Start(unittest.TestCase):
    """A core that does not come up leaves no open log file and no unreaped process."""

    def core(self, script):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        core = real_core.CoreProcess()
        core.dir = core.home = Path(tmp.name)
        core.bin, core.env = str(core.dir / "nunchiro"), {"PATH": "/usr/bin:/bin"}
        if script:
            Path(core.bin).write_text(script)
            os.chmod(core.bin, 0o700)
        return core

    def test_a_binary_that_cannot_run_closes_the_log(self):
        core = self.core(None)
        with self.assertRaises(OSError):
            core.start()
        self.assertTrue(core.log.closed)

    def test_a_core_that_exits_at_once_closes_the_log(self):
        core = self.core("#!/bin/sh\nexit 3\n")
        with self.assertRaises(RuntimeError):
            core.start()
        self.assertTrue(core.log.closed)
        self.assertIsNotNone(core.proc.returncode)

    def test_a_core_that_never_answers_is_ended_reaped_and_its_log_closed(self):
        core = self.core("#!/bin/sh\nexec /bin/sleep 60\n")
        clock = iter([0.0])
        with mock.patch.object(real_core.time, "time", lambda: next(clock, 100.0)):
            with self.assertRaises(RuntimeError):
                core.start()
        self.addCleanup(core.proc.wait)
        self.addCleanup(core.proc.kill)
        self.assertTrue(core.log.closed)
        self.assertIsNotNone(core.proc.returncode)


class Isolation(unittest.TestCase):
    def test_the_core_gets_its_own_home_and_the_wrappers_first_on_path(self):
        host = {"HOME": "/srv/me", "NUNCHIRO_HOME": "/srv/me/.nunchiro", "NUNCHIRO_TOKEN": "t", "NUNCHIRO_SESSION": "s",
                "NUNCHIRO_MACHINE": "m", "CLAUDE_CONFIG_DIR": "/srv/me/.claude", "PATH": "/opt/x/bin:/usr/bin"}
        root = Path("/tmp/p01rig")
        env = real_core.core_env(root, root / "bin", "/srv/nunchiro", host)
        self.assertEqual(env["NUNCHIRO_HOME"], str(root / "home"))
        self.assertEqual(env["HOME"], str(root / "user"))
        self.assertEqual(env["CLAUDE_CONFIG_DIR"], str(root / "claude-data"))
        self.assertEqual(env["PATH"], f"{root / 'bin'}:/usr/bin:/bin")
        self.assertEqual(env["NUNCHIRO_LOGIN_PATH"], "off")
        for name in ("NUNCHIRO_TOKEN", "NUNCHIRO_SESSION", "NUNCHIRO_MACHINE"):
            self.assertNotIn(name, env)
        self.assertNotIn("/srv/me/.nunchiro", env.values())

    def test_only_tools_the_host_has_get_a_wrapper(self):
        which = lambda name, path=None: "/usr/bin/ssh" if name == "ssh" else None
        self.assertEqual(real_core.host_tools(which), {"ssh": "/usr/bin/ssh"})


def receipt(tool, *argv, rc=0, shape="json-array(1)"):
    return {"tool": tool, "argv": list(argv), "rc": rc, "refused": False, "stdout_bytes": 10, "shape": shape}


class FakeLive(real_core.Drivers):
    """A stand-in for the live core: answers the window's requests in the core's reply shapes and appends the receipts
    its tools would leave. The drivers in front of it are the real ones."""
    quiet = ()  # window ops that answer but leave no receipt
    answers = {}  # window ops answered with this instead
    fires = True
    fire_poll = True
    made = []

    def __init__(self, bin_, name, settings=None, env=None, write_repo=None, which=None):
        self.tmp = tempfile.TemporaryDirectory()
        self.user = Path(self.tmp.name)
        self.log, self.asked, self.settings, self.write_repo, self.stopped = [], [], settings, write_repo, False
        self.cli = []
        type(self).made.append(self)

    def receipts(self, since=0):
        return self.log[since:]

    def ok(self, *args):
        self.cli.append(args)
        if args[:2] == ("session", "start"):
            return json.dumps({"session": {"id": "s1"}})
        if args[:2] == ("trigger", "add"):
            self.log.append(receipt("gh", "pr", "list", "--repo", REPO, "--state", "open", "--limit", "50", "--json",
                                    "url,headRefOid,statusCheckRollup", "--jq", "x"))
            return ""
        if args[:2] == ("trigger", "list"):
            if self.fires and self.fire_poll:
                self.log.append(receipt("gh", "pr", "list", "--repo", REPO, "--state", "open", "--limit", "50",
                                        "--json", "url,headRefOid,statusCheckRollup", "--jq", "x"))
            last = {"reason": "waiting for your yes in Decisions"} if self.fires else None
            return json.dumps([{"name": "p01-bt7", "last": last}])
        return ""

    def window(self, request, key="request"):
        op = request["op"]
        self.asked.append(request)
        if op in self.answers:
            return self.answers[op]
        made, reply = [], {}
        if op in ("pr_live_set", "pr_watch"):
            reply = {}
        elif op == "pr_list" and request.get("issues"):
            made = [receipt("gh", "issue", "list", "--repo", REPO)]
            issues = [{"source": "github", "repo": REPO, "number": 41, "url": ISSUE_URL, "title": "Crash"}]
            if any(c[:2] == ("session", "start") and "p01-gitlab" in c for c in self.cli):
                made.append(receipt("glab", "issue", "list", "-R", f"https://gitlab.com/{GL_PROJECT}"))
                issues.append({"source": "gitlab", "repo": GL_PROJECT, "number": 7, "url": GL_ISSUE_URL, "title": "L"})
            reply = {"issues": issues}
        elif op == "pr_list":
            made = [receipt("gh", "pr", "list", "--repo", REPO)]
            reply = {"prs": [{"repo": REPO, "number": 7, "url": f"https://github.com/{REPO}/pull/7", "checks": "none"},
                             {"repo": REPO, "number": 9, "url": PR_URL, "checks": "fail"}]}
        elif op == "pr_view" and request["url"] == PR_URL:
            made = [receipt("gh", "pr", "view", PR_URL, shape="json-object")]
            reply = {"view": {"number": 9, "checks": "fail", "failed": [{"name": "build", "url": ""}]}}
        elif op == "pr_view" and request["url"] == ISSUE_URL:
            made = [receipt("gh", "issue", "view", ISSUE_URL, shape="json-object")]
            reply = {"issue": {"number": 41, "title": "Crash", "comments": []}}
        elif op == "pr_view" and request["url"] == GL_ISSUE_URL:
            made = [receipt("glab", "issue", "view", "7", "-R", f"https://gitlab.com/{GL_PROJECT}")]
            reply = {"issue": {"number": 7, "title": "L", "comments": []}}
        elif op == "pr_write":
            made = [receipt("claude", *[a.format(model="haiku") for a in p01_real.CLAUDE_ARGS], shape="json-object")]
            reply = {"message": "Call b() from a()"}
        else:
            return {"Err": f"unknown {op}"}
        if op not in self.quiet:
            self.log.extend(made)
        return {"Ok": reply}

    def stop(self):
        self.stopped = True
        self.tmp.cleanup()


def versions_only(argv, timeout, stdin=None, cwd=None):
    """The runner p01_real keeps for tool versions: anything else would be a read that went around the core."""
    if argv[1:] not in (["--version"], ["-V"]):
        raise AssertionError(f"p01_real ran {argv} itself instead of asking the core")
    return {"argv": argv, "exit_code": 0, "stdout": f"{argv[0]} 1.0", "stderr": "", "timed_out": False,
            "missing": False, "seconds": 0}


def have(*names):
    return lambda name, path=None: f"/usr/bin/{name}" if name in names else None


class Routed(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.bin = os.path.join(self.tmp.name, "nunchiro")
        Path(self.bin).write_text("#!/bin/sh\necho 'nunchiro 9.9.9 (abc)'\n")
        os.chmod(self.bin, 0o700)

    def live(self, **attrs):
        return type("Live", (FakeLive,), {"made": [], **attrs})

    def run_main(self, *flags, core=None, which=have("gh", "claude", "glab")):
        core = core or self.live()
        out = os.path.join(self.tmp.name, "evidence")
        a = p01_real.parse_args(["--real", "--repo", REPO, "--nunchiro", self.bin, "--evidence-dir", out, *flags])
        with mock.patch("builtins.print"):
            code = p01_real.main(a, reads=lambda a, which: p01_real.core_reads(a, which, core_cls=core),
                                 run=versions_only, which=which, commit="abc1234def",
                                 now=lambda: "2026-01-01T00:00:00Z")
        ev = json.loads(Path(out, "p01-integrations-real-2026-01-01.json").read_text())
        return code, ev, core

    def test_the_rows_come_from_the_core_with_the_real_tool_receipts(self):
        code, ev, core = self.run_main("--strict", "--gitlab-project", GL_PROJECT)
        self.assertEqual(ev["schema"], p01_real.SCHEMA)
        self.assertIs(ev["real"], True)
        self.assertEqual(ev["routed"], "core")
        self.assertEqual(ev["core"], "nunchiro 9.9.9 (abc)")
        for row, tool in (("G3", "gh"), ("X8", "gh"), ("X1", "gh"), ("G6", "claude"), ("X1-gitlab", "glab")):
            got = ev["rows"][row]
            self.assertEqual(got["status"], "yes", (row, got))
            self.assertTrue(got["receipts"], row)
            self.assertTrue(all(r["tool"] == tool and r["rc"] == 0 for r in got["receipts"]), (row, got["receipts"]))
        self.assertIn("build", ev["rows"]["G3"]["evidence"])
        self.assertEqual(ev["rows"]["M1"]["status"], "skip")
        self.assertEqual(code, 1, "strict: M1 was skipped")
        self.assertEqual(ev["sources"]["count"], 2)
        [live] = core.made
        self.assertTrue(live.stopped)
        ops = [r["op"] for r in live.asked]
        for op in ("pr_live_set", "pr_watch", "pr_list", "pr_view", "pr_write"):
            self.assertIn(op, ops)

    def test_without_strict_a_skip_passes(self):
        code, ev, _ = self.run_main()
        self.assertEqual(code, 0, ev["rows"])
        self.assertEqual(ev["rows"]["X1-gitlab"]["status"], "skip")

    def test_an_answer_with_no_real_tool_receipt_is_a_no(self):
        code, ev, _ = self.run_main(core=self.live(quiet=("pr_view", "pr_write")))
        for row in ("G3", "X1", "G6"):
            self.assertEqual(ev["rows"][row]["status"], "no", ev["rows"][row])
            self.assertIn("receipt", ev["rows"][row]["evidence"])
        self.assertEqual(ev["rows"]["X8"]["status"], "yes")
        self.assertEqual(code, 1)

    def test_a_core_refusal_is_a_no_with_its_words_and_the_core_stops(self):
        _, ev, core = self.run_main(core=self.live(answers={"pr_list": {"Err": "gh is not logged in"}}))
        for row in ("X8", "X1", "G3"):
            self.assertEqual(ev["rows"][row]["status"], "no", ev["rows"][row])
        self.assertIn("not logged in", ev["rows"]["X8"]["evidence"])
        self.assertTrue(core.made[0].stopped)

    def test_missing_tools_are_skips(self):
        _, ev, _ = self.run_main("--gitlab-project", GL_PROJECT, which=have())
        for row in ("G3", "X8", "X1", "G6", "X1-gitlab"):
            self.assertEqual(ev["rows"][row]["status"], "skip", ev["rows"][row])

    def test_without_a_build_the_rows_are_skips_and_nothing_reads_around_the_core(self):
        self.bin = os.path.join(self.tmp.name, "absent")
        core = self.live()
        _, ev, _ = self.run_main(core=core)
        for row in ("G3", "X8", "X1", "G6"):
            self.assertEqual(ev["rows"][row]["status"], "skip", ev["rows"][row])
            self.assertIn("--nunchiro", ev["rows"][row]["evidence"])
        self.assertEqual(core.made, [])

    def test_a_core_that_will_not_start_is_a_no(self):
        def broken(*_a, **_k):
            raise RuntimeError("core did not start")
        _, ev, _ = self.run_main(core=broken)
        self.assertEqual(ev["rows"]["G3"]["status"], "no")
        self.assertIn("did not start", ev["rows"]["G3"]["evidence"])

    def test_a_build_that_keeps_its_window_socket_for_the_app_says_what_to_pass(self):
        refused = {"pr_live_set": {"Err": "operation not granted"}}
        _, ev, _ = self.run_main(core=self.live(answers=refused))
        self.assertEqual(ev["rows"]["G3"]["status"], "no")
        self.assertIn("debug build", ev["rows"]["G3"]["evidence"])

    def test_bt7_trigger_gets_a_project_the_core_knows(self):
        _, _, core = self.run_main("--bt7", PR_URL)
        calls = core.made[0].cli
        add = next(i for i, c in enumerate(calls) if c[:2] == ("trigger", "add"))
        project = calls[add][calls[add].index("--project") + 1]
        self.assertTrue(any(c[:2] == ("session", "start") and project in c for c in calls[:add]), calls)

    def test_bt7_reads_the_failing_checks_and_the_trigger_fires(self):
        code, ev, core = self.run_main("--bt7", PR_URL, "--bt7-wait", "5")
        self.assertEqual(ev["rows"]["BT7-read"]["status"], "yes", ev["rows"]["BT7-read"])
        self.assertIn("build", ev["rows"]["BT7-read"]["evidence"])
        self.assertEqual(ev["rows"]["BT7"]["status"], "yes", ev["rows"]["BT7"])
        self.assertEqual(code, 0)
        add = next(c for c in core.made[0].cli if c[:2] == ("trigger", "add"))
        self.assertNotIn("--auto", add, "a fire raises a card and starts no agent")
        self.assertEqual(add[add.index("--event") + 1], "checks_failed")

    def test_bt7_fire_requires_a_fresh_poll_receipt_after_bt7_read(self):
        # A fire with no second poll receipt after BT7-read must not reuse BT7-read's baseline receipt.
        _, ev, _ = self.run_main("--bt7", PR_URL, "--bt7-wait", "5", core=self.live(fires=True, fire_poll=False))
        self.assertEqual(ev["rows"]["BT7-read"]["status"], "yes", ev["rows"]["BT7-read"])
        self.assertEqual(ev["rows"]["BT7"]["status"], "no", ev["rows"]["BT7"])
        self.assertIn("no receipt of a real", ev["rows"]["BT7"]["evidence"])

    def test_bt7_with_no_new_failure_proves_the_read_but_not_the_fire(self):
        _, ev, _ = self.run_main("--bt7", PR_URL, core=self.live(fires=False))
        self.assertEqual(ev["rows"]["BT7-read"]["status"], "yes", ev["rows"]["BT7-read"])
        self.assertEqual(ev["rows"]["BT7"]["status"], "skip")

    def test_bad_flags_are_refused(self):
        for flags in (("--bt7", "https://github.com/a/b/issues/1"), ("--write-repo", "-x/y"), ("--pr", "0"),
                      ("--bt7-wait", "-1")):
            with mock.patch("sys.stderr"), self.assertRaises(SystemExit):
                p01_real.parse_args(["--real", *flags])

    def test_the_script_routes_real_mode_to_the_real_core(self):
        import p01_integrations
        argv = ["p01_integrations.py", "--real"]
        with mock.patch.object(sys, "argv", argv), mock.patch.object(p01_real, "main", return_value=0) as main:
            p01_integrations.main()
        self.assertIs(main.call_args.args[1], real_core.RealCore)


class RemoteReceipts(unittest.TestCase):
    def run_m1(self, log):
        class Core:
            def __init__(self, *a, **k):
                pass

            def ok(self, *args):
                return json.dumps({"session": {"id": "s1"}})

            def window(self, request):
                return {}

            def receipts(self, since=0):
                return log

            def stop(self):
                pass
        with tempfile.NamedTemporaryFile() as bin_:
            a = p01_real.parse_args(["--real", "--machine", "box", "--remote-project", "/srv/app", "--nunchiro",
                                     bin_.name])
            with mock.patch.object(p01_real, "check_remote", return_value=p01_real.row("yes", "fine")):
                return p01_real.remote_runner(a, Core, None, Path("/srv/local"))("box", "/srv/app", "x1")

    def test_m1_needs_the_cores_own_ssh_run_in_the_receipt(self):
        relay = receipt("ssh", "--", "box", "exec sh -c 'exec nunchiro machine relay'", shape="json-object")
        got = self.run_m1([relay])
        self.assertEqual((got["status"], got["receipts"]), ("yes", [relay]))
        for log in ([], [receipt("ssh", "box", "true")], [{**relay, "rc": 255}]):
            got = self.run_m1(log)
            self.assertEqual(got["status"], "no", log)
            self.assertIn("receipt", got["evidence"])


def png(width=2, height=2):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    raw = (b"\x00" + b"\x10\x20\x30" * width) * height
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


class Png(unittest.TestCase):
    def test_a_whole_png_with_pixels_is_accepted(self):
        self.assertIsNone(browser_tasks.png_problem(png()))

    def test_empty_and_corrupt_bytes_are_rejected(self):
        good = png()
        flipped = bytearray(good)
        flipped[20] ^= 1
        for bad in (b"", b"\x89PNG\r\n\x1a\n", b"GIF89a" + good[6:], good[:-12], good[:40], bytes(flipped),
                    png(width=0), good[:33] + good[-12:]):
            self.assertIsNotNone(browser_tasks.png_problem(bad), bad[:16])


if __name__ == "__main__":
    unittest.main()
