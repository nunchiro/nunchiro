"""Scorecard p01 `--real` mode: the same capability rows, shown through the real tools (Rule 6).
Usage: p01_integrations.py --real --nunchiro BIN [--repo OWNER/NAME] [--pr N] [--issues-repo OWNER/NAME]
                          [--gitlab-project GROUP/PROJECT] [--machine ALIAS --remote-project DIR]
                          [--bt7 PR_URL [--bt7-wait SECONDS]] [--write-repo OWNER/NAME] [--evidence-dir DIR] [--strict]

The default mode of p01_integrations.py answers from stand-ins (a fake gh, claude and ssh); a row proven only that
way is partial. This mode starts the --nunchiro build (never builds one; a debug build, since a release build gives its
window socket only to the app) as a core on its own temporary homes, whose gh, glab, claude and ssh are the host's real
ones behind a logging, read-only wrapper (real_core.py). The core builds each argument vector and parses each answer. A row is yes only when the core's answer is right and the wrapper holds a
receipt of the real tool's run with exit code 0:
  G3, X8, X1  the core's pr_list, pr_view and issues list and view of --repo (default nunchiro/nunchiro); X1 reads
              --issues-repo when given. G3 views --pr, or the first open pull request with checks.
  G6          the core's Write with AI (pr_write) over a small change of its own: one `claude -p` run with no tools.
  X1-gitlab   with --gitlab-project, the core's issues list and view of a project with that GitLab origin, through
              glab; skipped, with the reason, when glab is not installed or not signed in. The source count is 1
              (GitHub) until that passes, then 2.
  M1          with --machine and --remote-project: a session on the machine and the remote's file list, read, Go to
              file, Search and one write on a scratch folder made inside --remote-project (p01-scratch-<time>, removed
              at the end); the core's own confinement must refuse `root: data`, `.git`, a write to `.nunchiro` and
              `..` paths, each with a policy reason (never `not found` or an ssh failure).
  BT7-read    with --bt7 (a pull request with a failing check): the core's view names the failing checks, and a
              checks_failed trigger on that repository reads it through the real gh.
  BT7         that trigger fires on a new failing check within --bt7-wait seconds (it raises a card; no agent starts).
              Skipped when none appears: what fails before the first read is the trigger's starting point.
This harness writes nothing to GitHub or GitLab: the wrapper refuses every gh and glab write. --write-repo lifts that
for commands that target exactly that scratch repository. Writes <evidence-dir>/p01-integrations-real-<date>.txt and
.json: the commit, the core's and the tools' versions, the times, each row's receipts (tool, scrubbed argv, exit code,
size and shape of stdout) and `real: true`. A row is yes, no (it ran and failed) or skip (it could not run: no build,
no tool, no sign-in, not asked). Exit 1 on a no, and with --strict on a skip too.
"""
import argparse
import datetime
import json
import os
import re
import shlex
import shutil
import subprocess
import tempfile
from pathlib import Path

import real_core
from real_core import REDACTED, redact  # callers and tests read both here

SCHEMA = "p01-real/2"
DEFAULT_REPO = "nunchiro/nunchiro"
ROWS = ["G3", "G6", "X1", "X8", "X1-gitlab", "M1", "BT7-read", "BT7"]
FIRST_READ = 60  # seconds a new trigger may take to read its repository once
# The only commands gh and glab are ever asked: reads. Everything else (create, merge, close, comment, api, ...) is
# refused before it starts.
READ_ONLY = {
    "gh": {("auth", "status"), ("issue", "list"), ("issue", "view"), ("pr", "list"), ("pr", "view")},
    "glab": {("auth", "status"), ("issue", "list"), ("issue", "view")},
}
SSH_OPTS = ["-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "-o", "StrictHostKeyChecking=yes"]
SSH_TIMEOUT = 30
SCRATCH = "p01-scratch-"
DIFF = ("diff --git a/lex.rs b/lex.rs\n--- a/lex.rs\n+++ b/lex.rs\n@@ -1 +1 @@\n-fn a() {}\n+fn a() { b() }\n")
PROMPT = ("Write one short commit message subject line (under 60 characters, no quotes) for this diff. "
          "Answer with the subject line only.\n\n" + DIFF)
CLAUDE_ARGS = ["-p", "--model", "{model}", "--tools", "", "--strict-mcp-config", "--permission-mode", "manual",
               "--no-session-persistence", "--setting-sources", "project", "--output-format", "json"]


# gh and glab flags that would print a token or open a browser, whatever the command.
FORBIDDEN_FLAGS = {"--show-token", "--web", "-w"}


def redact_obj(v):
    """A copy of a JSON-like value with every string scrubbed (keys are kept)."""
    if isinstance(v, str):
        return redact(v)
    if isinstance(v, dict):
        return {k: redact_obj(x) for k, x in v.items()}
    if isinstance(v, (list, tuple)):
        return [redact_obj(x) for x in v]
    return v


def assert_read_only(argv):
    """Raises ValueError unless argv is `--version` or one of the read-only gh or glab commands above, and none of
    them asks for a token or a browser. The tool is judged by its file name, so `/usr/bin/gh` is gh."""
    if not argv:
        raise ValueError("empty command")
    tool = Path(argv[0]).name
    if tool not in READ_ONLY:
        return
    rest = list(argv[1:])
    if rest == ["--version"]:
        return
    if tuple(rest[:2]) not in READ_ONLY[tool]:
        raise ValueError(f"not a read-only {tool} command: {' '.join(argv)}")
    forbidden = set(FORBIDDEN_FLAGS)
    if tuple(rest[:2]) == ("auth", "status"):
        forbidden.add("-t")  # gh and glab: the short form of --show-token
    for a in rest[2:]:
        if a == "--":
            break
        if a in forbidden or any(a.startswith(f + "=") for f in forbidden if f.startswith("--")):
            raise ValueError(f"{tool} {a} is not allowed (it shows a token or opens a browser): {' '.join(argv)}")


def run_cmd(argv, timeout, stdin=None, cwd=None):
    """One command with a timeout: {argv, exit_code, stdout, stderr, timed_out, missing, seconds}; never raises
    for a failing, slow or missing tool (a gh or glab write raises ValueError before it starts). `cwd` is the
    folder it runs in (default: the caller's)."""
    assert_read_only(argv)
    out = {"argv": list(argv), "exit_code": None, "stdout": "", "stderr": "", "timed_out": False, "missing": False}
    t0 = datetime.datetime.now()
    try:
        r = subprocess.run(argv, input=stdin, capture_output=True, text=True, timeout=timeout, cwd=cwd)
        out.update(exit_code=r.returncode, stdout=r.stdout, stderr=r.stderr)
    except subprocess.TimeoutExpired as e:
        out.update(timed_out=True, stdout=_text(e.stdout), stderr=_text(e.stderr))
    except FileNotFoundError:
        out["missing"] = True
    out["seconds"] = round((datetime.datetime.now() - t0).total_seconds(), 2)
    return out


def _text(v):
    return v.decode(errors="replace") if isinstance(v, bytes) else (v or "")


def add_args(ap):
    ap.add_argument("--real", action="store_true",
                    help="run the rows through a live core and the real gh, claude, glab and ssh (read-only; never builds)")
    ap.add_argument("--repo", default=DEFAULT_REPO, help="the GitHub repository gh reads (--real)")
    ap.add_argument("--issues-repo", help="the GitHub repository whose issues X1 reads (--real; default --repo)")
    ap.add_argument("--gitlab-project", help="GROUP/PROJECT glab reads (--real); skipped without glab")
    ap.add_argument("--machine", help="the ssh alias of another Mac for M1 (--real; needs --remote-project)")
    ap.add_argument("--remote-project", help="a project folder on --machine; a scratch folder is made in it")
    ap.add_argument("--timeout", type=int, default=60, help="seconds each gh or glab command may take (--real)")
    ap.add_argument("--claude-timeout", type=int, default=120, help="seconds the claude run may take (--real)")
    ap.add_argument("--claude-model", default="haiku", help="the model of a direct claude run; the core picks its own")
    ap.add_argument("--pr", type=int, help="the pull request of --repo that G3 views (--real)")
    ap.add_argument("--bt7", metavar="PR_URL", help="a GitHub pull request with a failing check, for BT7 (--real)")
    ap.add_argument("--bt7-wait", type=int, default=0, help="seconds to wait for the BT7 trigger to fire (--real)")
    ap.add_argument("--write-repo", help="the one scratch repository gh and glab writes may target (--real)")
    ap.add_argument("--evidence-dir", help="write the evidence .txt and .json here (--real)")
    ap.add_argument("--strict", action="store_true", help="a skipped row fails the run (--real)")
    return ap


def parse_args(argv=None):
    ap = add_args(argparse.ArgumentParser(description="p01 real mode"))
    ap.add_argument("--nunchiro", default=None, help="an existing nunchiro build, for M1")
    a = ap.parse_args(argv)
    check_remote_flags(a, ap.error)
    return a


_SEGMENT = r"[A-Za-z0-9_.][A-Za-z0-9_.-]*"  # no leading `-`; no `@ ? # %`, space, control character or `/`
GITHUB_REPO = re.compile(rf"{_SEGMENT}/{_SEGMENT}", re.ASCII)
GITLAB_PROJECT = re.compile(rf"{_SEGMENT}(?:/{_SEGMENT})+", re.ASCII)


def _plain(path):
    return not any(seg in (".", "..") or ".." in seg for seg in path.split("/"))


def valid_github_repo(v):
    """OWNER/NAME, nothing else."""
    return isinstance(v, str) and bool(GITHUB_REPO.fullmatch(v)) and _plain(v)


def valid_gitlab_project(v):
    """GROUP(/SUBGROUP)*/PROJECT, nothing else."""
    return isinstance(v, str) and bool(GITLAB_PROJECT.fullmatch(v)) and _plain(v)


def valid_number(v):
    """A number gh or glab printed that may be passed back to them: a positive int (never a bool)."""
    return isinstance(v, int) and not isinstance(v, bool) and v > 0


def remote_project_problem(path):
    """Why `path` may not hold M1's scratch folder, or None: it must be absolute, not `/`, with no `..` and no
    control character."""
    if not isinstance(path, str) or not path.startswith("/") or not path.rstrip("/"):
        return f"{path!r} is not an absolute folder other than /"
    if ".." in path.split("/") or any(ord(c) < 32 or ord(c) == 127 for c in path):
        return f"{path!r} has a .. part or a control character"
    return None


PULL_LINK = re.compile(rf"https://github\.com/({_SEGMENT}/{_SEGMENT})/pull/([1-9]\d{{0,8}})", re.ASCII)


def check_remote_flags(a, error):
    """Every real-mode flag, checked before any command runs; `error` is the parser's (it exits)."""
    if bool(a.machine) != bool(a.remote_project):
        error("--machine and --remote-project go together")
    for flag, v in (("--repo", a.repo), ("--issues-repo", a.issues_repo)):
        if v is not None and not valid_github_repo(v):
            error(f"{flag} must be OWNER/NAME (letters, digits, . _ -), got {v!r}")
    if a.gitlab_project is not None and not valid_gitlab_project(a.gitlab_project):
        error(f"--gitlab-project must be GROUP/PROJECT (subgroups allowed; letters, digits, . _ -), got {a.gitlab_project!r}")
    if a.remote_project:
        problem = remote_project_problem(a.remote_project)
        if problem:
            error(f"--remote-project: {problem}")
    if a.write_repo is not None and not valid_gitlab_project(a.write_repo):
        error(f"--write-repo must be OWNER/NAME, got {a.write_repo!r}")
    if a.bt7 is not None and not (PULL_LINK.fullmatch(a.bt7) and _plain(a.bt7[len("https://"):])):
        error(f"--bt7 must be https://github.com/OWNER/NAME/pull/N, got {a.bt7!r}")
    if a.pr is not None and a.pr <= 0:
        error(f"--pr must be a pull request number, got {a.pr}")
    if a.bt7_wait < 0:
        error(f"--bt7-wait must be 0 or more seconds, got {a.bt7_wait}")
    for flag, v in (("--timeout", a.timeout), ("--claude-timeout", a.claude_timeout)):
        if v <= 0:
            error(f"{flag} must be above 0 seconds, got {v}")


def row(status, evidence, commands=()):
    return {"status": status, "evidence": redact(" ".join(str(evidence).split())), "commands": list(commands)}


def brief(r):
    """The record kept of one command: argv, exact exit code, timing and a short head of what it said."""
    return {"argv": r["argv"], "exit_code": r["exit_code"], "timed_out": r.get("timed_out", False),
            "missing": r.get("missing", False), "seconds": r.get("seconds"),
            "stdout_head": redact(r["stdout"])[:300], "stderr_head": redact(r["stderr"])[:300]}


def why_failed(r):
    if r.get("missing"):
        return f"{r['argv'][0]} not found"
    if r.get("timed_out"):
        return f"{' '.join(r['argv'][:3])} timed out"
    return f"{' '.join(r['argv'][:3])} exited {r['exit_code']}: {(r['stderr'] or r['stdout']).strip()[:160]}"


def parse(r, kind=list):
    try:
        v = json.loads(r["stdout"])
    except ValueError:
        return None
    return v if isinstance(v, kind) else None


def numbered(items, key="number"):
    """The entries of a gh or glab list that carry a valid number, in order (an odd entry is dropped, never a crash)."""
    return [i for i in items if isinstance(i, dict) and valid_number(i.get(key))] if isinstance(items, list) else []


def check_gh(run, which, repo, timeout, issues_repo=None):
    """{G3, X1, X8}: the real gh's reads of `repo`; X1 reads `issues_repo` (default `repo`: a repository with no
    issue cannot show an issue list and view, so another real repository may be named)."""
    issues_repo = issues_repo or repo
    if not which("gh"):
        return {k: row("skip", "gh is not installed (nothing was run)") for k in ("G3", "X1", "X8")}
    cmds = []

    def go(*args):
        r = run(["gh", *args], timeout)
        cmds.append(brief(r))
        return r

    auth = go("auth", "status")
    if auth["exit_code"] != 0:
        return {k: row("no", f"gh is not signed in: {why_failed(auth)}", cmds) for k in ("G3", "X1", "X8")}
    out = {}
    listing = go("issue", "list", "--repo", issues_repo, "--state", "open", "--limit", "5", "--json", "number,title,url")
    issues = parse(listing)
    if listing["exit_code"] == 0 and issues == []:  # nothing open: the list and view still show on a closed issue
        listing = go("issue", "list", "--repo", issues_repo, "--state", "all", "--limit", "5", "--json", "number,title,url")
        issues = parse(listing)
    found = numbered(issues)
    if listing["exit_code"] != 0 or not found:
        why = why_failed(listing) if listing["exit_code"] != 0 else (
            f"{issues_repo} has no issue, open or closed, to list and open (name another real repository with --issues-repo)"
            if not issues else f"{issues_repo}'s issue list has no entry with a valid number")
        out["X1"] = row("no", why, cmds)
    else:
        n = str(found[0]["number"])
        view = go("issue", "view", "--repo", issues_repo, "--json", "number,title,url,state,comments", "--", n)
        opened = parse(view, dict)
        good = view["exit_code"] == 0 and opened and str(opened.get("number")) == n
        out["X1"] = row("yes" if good else "no",
                        f"gh issue list on {issues_repo}: {len(found)} issue(s) {['#%s' % i['number'] for i in found]}; "
                        f"gh issue view {n} exit {view['exit_code']}: {opened.get('title') if opened else why_failed(view)!r}",
                        cmds)
    n_before = len(cmds)
    prs_r = go("pr", "list", "--repo", repo, "--state", "all", "--limit", "10", "--json",
               "number,title,url,state,statusCheckRollup")
    prs = numbered(parse(prs_r))
    auth_cmd = cmds[:1]  # `gh auth status`: every row it let through records it
    if prs_r["exit_code"] != 0 or not prs:
        out["X8"] = row("no", why_failed(prs_r) if prs_r["exit_code"] != 0 else
                        f"{repo} has no pull request with a valid number to list", auth_cmd + cmds[n_before:])
        out["G3"] = row("no", "no pull request list, so no pull request's checks to read", auth_cmd + cmds[n_before:])
        return out
    out["X8"] = row("yes", f"gh pr list on {repo}: {len(prs)} pull request(s) {['#%s' % p['number'] for p in prs]}",
                    auth_cmd + cmds[n_before:])
    pick = next((p for p in prs if p.get("statusCheckRollup")), prs[0])
    view = go("pr", "view", "--repo", repo, "--json", "number,url,state,statusCheckRollup", "--", str(pick["number"]))
    data = parse(view, dict) or {}
    checks = data.get("statusCheckRollup")
    names = [c.get("name") or c.get("context") for c in checks if isinstance(c, dict)] if isinstance(checks, list) else []
    good = view["exit_code"] == 0 and bool(names)
    out["G3"] = row("yes" if good else "no",
                    f"gh pr view {pick['number']} exit {view['exit_code']}: checks {names[:8]}" if good else
                    (why_failed(view) if view["exit_code"] != 0 else f"PR #{pick['number']} reported no checks"),
                    auth_cmd + cmds[n_before + 1:])
    return out


def check_claude(run, which, timeout, model):
    """{G6}: one real `claude -p` run, no tools, over a small diff."""
    if not which("claude"):
        return {"G6": row("skip", "claude is not installed (nothing was run)")}
    argv = ["claude", *[a.format(model=model) for a in CLAUDE_ARGS]]
    # Like Write with AI (text_gen.rs): a fresh empty folder, so `--setting-sources project` finds no `.claude/` and
    # no CLAUDE.md of this checkout.
    with tempfile.TemporaryDirectory(prefix="p01-claude-") as empty:
        r = run(argv, timeout, PROMPT, cwd=empty)
    cmd = [brief(r)]
    if r["timed_out"]:
        return {"G6": row("no", f"claude -p timed out after {timeout}s", cmd)}
    if r["exit_code"] != 0:
        return {"G6": row("no", why_failed(r), cmd)}
    answer = result_of(r)
    if answer is None or answer.get("is_error") or not str(answer.get("result", "")).strip():
        said = (answer or {}).get("result") or r["stdout"].strip()[:160]
        return {"G6": row("no", f"claude -p exit 0 but its answer was not a result: {said}", cmd)}
    return {"G6": row("yes", f"claude -p (model {model}, no tools, one run over a {len(DIFF.splitlines())}-line diff) "
                             f"exit 0 and wrote {str(answer['result']).strip()[:120]!r}", cmd)}


def result_of(r):
    """claude's `--output-format json` answer: one object, or (newer builds) a list of events, the `result` one last."""
    v = parse(r, (dict, list))
    if isinstance(v, list):
        v = next((e for e in reversed(v) if isinstance(e, dict) and e.get("type") == "result"), None)
    return v


def check_glab(run, which, project, timeout):
    """X1-gitlab: the second issue source through a signed-in real glab."""
    if not project:
        return row("skip", "no --gitlab-project given (nothing was run)")
    if not which("glab"):
        return row("skip", "glab is not installed (nothing was run); the GitLab count stays out until glab is "
                           "installed and signed in")
    cmds = []
    auth = run(["glab", "auth", "status"], timeout)
    cmds.append(brief(auth))
    if auth["exit_code"] != 0:
        return row("skip", f"glab is not signed in ({why_failed(auth)})", cmds)
    url = f"https://gitlab.com/{project}"
    listing = run(["glab", "issue", "list", "-R", url, "--output", "json", "--per-page", "5"], timeout)
    cmds.append(brief(listing))
    parsed = parse(listing)
    issues = numbered(parsed, "iid")
    if listing["exit_code"] != 0 or not issues:
        return row("no", why_failed(listing) if listing["exit_code"] != 0 else
                   (f"{project} has no issue to list" if not parsed else f"{project}'s issue list has no entry with a valid iid"),
                   cmds)
    n = str(issues[0]["iid"])
    view = run(["glab", "issue", "view", "-R", url, "--comments", "--per-page", "100", "--output", "json", "--", n], timeout)
    cmds.append(brief(view))
    opened = parse(view, dict)
    good = view["exit_code"] == 0 and opened is not None
    return row("yes" if good else "no", f"glab issue list on {project}: {len(issues)} issue(s); glab issue view {n} exit "
                                        f"{view['exit_code']}", cmds)


CORE_FAILURES = (RuntimeError, OSError, ValueError, KeyError, TypeError, IndexError, subprocess.SubprocessError)


def ran(receipts, tool, *words):
    """The receipts of real runs of `tool` that exited 0 and whose argv starts with `words`."""
    return [r for r in receipts if r["tool"] == tool and r["rc"] == 0 and not r["refused"]
            and tuple(r["argv"][:len(words)]) == words]


def proven(core, since, good, said, needs):
    """A row from the core's answer (`good`, `said`) and the receipts since `since`: yes only when every (tool, *words)
    in `needs` has a real run behind it."""
    receipts = core.receipts(since)
    found = [ran(receipts, *n) for n in needs]
    missing = [" ".join(n[:3]) for n, f in zip(needs, found) if not f]
    if missing:
        said = f"{said}; no receipt of a real `{'`, `'.join(missing)}` exiting 0"
    good = good and not missing
    kept = [r for f in found for r in f] if good else receipts
    return {**row("yes" if good else "no", said), "receipts": kept}


def hinted(listing):
    return f" (the core's hint: {listing['hint']})" if listing.get("hint") else ""


def core_x8(core, a):
    since = len(core.receipts())
    listing = core.pr_list()
    mine = [p for p in listing["prs"] if p["repo"].lower() == a.repo.lower()]
    said = (f"core pr_list: {len(mine)} open pull request(s) of {a.repo} {['#%s' % p['number'] for p in mine][:10]}"
            if mine else f"the core listed no open pull request of {a.repo}{hinted(listing)} (name one that has some "
                         f"with --repo)")
    return proven(core, since, bool(mine), said, [("gh", "pr", "list", "--repo", a.repo)])


def core_g3(core, a):
    number = a.pr
    if number is None:
        listing = core.pr_list()
        number = next((p["number"] for p in listing["prs"]
                       if p["repo"].lower() == a.repo.lower() and p["checks"] != "none"), None)
        if number is None:
            return row("no", f"no open pull request of {a.repo} with checks{hinted(listing)} (name one with --pr)")
    url = f"https://github.com/{a.repo}/pull/{number}"
    since = len(core.receipts())
    view = core.pr_view(url)
    good = view["number"] == number and view["checks"] in ("pass", "fail", "pending")
    said = f"core pr_view of {a.repo} #{view['number']}: checks {view['checks']!r}, failing " \
           f"{[f['name'] for f in view['failed']][:8]}"
    return proven(core, since, good, said, [("gh", "pr", "view", url)])


def core_x1(core, a):
    repo = a.issues_repo or a.repo
    since = len(core.receipts())
    listing = core.issues_list()
    mine = [i for i in listing["issues"] if i["source"] == "github" and i["repo"].lower() == repo.lower()]
    needs = [("gh", "issue", "list", "--repo", repo)]
    if not mine:
        return proven(core, since, False, f"the core listed no open issue of {repo}{hinted(listing)} (name another "
                                          f"repository with --issues-repo)", needs)
    first = mine[0]
    issue = core.issue_view(first["url"])
    said = f"core issues list: {len(mine)} of {repo}; opened #{issue['number']} {issue['title']!r}"
    return proven(core, since, issue["number"] == first["number"], said, needs + [("gh", "issue", "view", first["url"])])


def core_g6(core, a):
    session = core.session(core.project("p01-write"), "claude", "p01-write")
    since = len(core.receipts())
    written = core.text_gen(session)
    message = str(written["message"]).strip()
    said = f"core Write with AI (pr_write) over a one-line change: {message[:120]!r}"
    return proven(core, since, bool(message), said, [("claude", "-p")])


def core_gitlab(core, a):
    repo = f"https://gitlab.com/{a.gitlab_project}"
    core.session(core.project("p01-gitlab", origin=repo + ".git"), "shell", "p01-gitlab")
    since = len(core.receipts())
    listing = core.issues_list()
    mine = [i for i in listing["issues"]
            if i["source"] == "gitlab" and i["repo"].lower() == a.gitlab_project.lower()]
    needs = [("glab", "issue", "list", "-R", repo)]
    if not mine:
        why = f"the core listed no open GitLab issue of {a.gitlab_project}{hinted(listing)}"
        if "not logged in" in str(listing.get("hint")):
            return {**row("skip", why), "receipts": core.receipts(since)}
        return proven(core, since, False, why, needs)
    first = mine[0]
    issue = core.issue_view(first["url"])
    said = f"core issues list: {len(mine)} of GitLab {a.gitlab_project}; opened #{issue['number']} {issue['title']!r}"
    return proven(core, since, issue["number"] == first["number"], said,
                  needs + [("glab", "issue", "view", str(first["number"]), "-R", repo)])


def core_bt7(core, a):
    """{BT7-read, BT7}: the failing checks of --bt7's pull request, and its repository watched by a real trigger."""
    repo, number = PULL_LINK.fullmatch(a.bt7).groups()
    since = len(core.receipts())
    core.pin(a.bt7)
    view = core.pr_view(a.bt7)
    names = [f["name"] for f in view["failed"]]
    project = core.project("p01-watch")
    core.session(project, "shell", "p01-watch")  # a trigger takes only a project the core knows
    core.watch_failing_checks(repo, project)

    def reads():
        return [(i, r) for i, r in enumerate(core.receipts(since), start=since)
                if ran([r], "gh", "pr", "list", "--repo", repo) and real_core.CHECKS_FIELDS in r["argv"]]
    first = real_core.wait(reads, FIRST_READ, 1) or []
    failing = bool(first) and first[0][1]["shape"] not in ("empty", "json-array(0)")
    good = view["number"] == int(number) and view["checks"] == "fail" and bool(names) and failing
    said = (f"core pr_view of {repo} #{number}: checks {view['checks']!r}, failing {names[:8]}; the checks_failed "
            f"trigger's read through gh answered {first[0][1]['shape'] if first else 'nothing'}")
    read = proven(core, since, good, said, [("gh", "pr", "view", a.bt7), ("gh", "pr", "list", "--repo", repo)])
    if read["status"] != "yes":
        return {"BT7-read": read, "BT7": row("skip", "BT7-read did not pass, so no fire was awaited")}
    since_fire = first[0][0] + 1
    fired = a.bt7_wait and real_core.wait(lambda: "waiting for your yes" in core.trigger_last(), a.bt7_wait, 5)
    if not fired:
        why = (f"no new failing check on {repo} within {a.bt7_wait}s" if a.bt7_wait else
               "no --bt7-wait given, so no fire was awaited")
        return {"BT7-read": read, "BT7": row("skip", f"{why}; what failed before the first read fires nothing")}
    said = f"the checks_failed trigger on {repo} fired on a new failing check: a card waits for the owner's yes"
    return {"BT7-read": read, "BT7": proven(core, since_fire, True, said, [("gh", "pr", "list", "--repo", repo)])}


def core_reads(a, which, core_cls=real_core.RealCore):
    """The rows a live core answers (all but M1), each with its receipts."""
    names = ["G3", "X8", "X1", "G6", "X1-gitlab"] + (["BT7-read", "BT7"] if a.bt7 else [])

    def every(status, why):
        return {n: row(status, why) for n in names}
    if not a.nunchiro or not Path(a.nunchiro).is_file():
        return every("skip", "needs an existing --nunchiro build; real mode never builds (nothing was run)")
    try:
        core = core_cls(a.nunchiro, "g", env={"NUNCHIRO_WRITE_AI_MS": str(a.claude_timeout * 1000)},
                        write_repo=a.write_repo, which=which)
    except CORE_FAILURES as e:
        return every("no", f"the core did not start: {type(e).__name__}: {e}")
    out = {}

    def check(name, fn, needs_tool):
        if not which(needs_tool):
            out[name] = row("skip", f"{needs_tool} is not installed (nothing was run)")
            return
        try:
            out[name] = fn(core, a)
        except CORE_FAILURES as e:
            out[name] = {**row("no", f"{type(e).__name__}: {e}"), "receipts": core.receipts()}
    try:
        core.timeout = max(60, a.claude_timeout + 30)
        try:
            core.live_on()
            for repo in dict.fromkeys((a.repo, a.issues_repo or a.repo)):
                core.pin(f"https://github.com/{repo}/pull/1")  # any number: the lists read the repository
        except CORE_FAILURES as e:
            hint = (" (a release build gives its window socket only to the app: pass a debug build as --nunchiro)"
                    if "operation not granted" in str(e) else "")
            return every("no", f"the core would not watch the repository: {e}{hint}")
        check("X8", core_x8, "gh")
        check("G3", core_g3, "gh")
        check("X1", core_x1, "gh")
        check("G6", core_g6, "claude")
        if a.gitlab_project:
            check("X1-gitlab", core_gitlab, "glab")
        else:
            out["X1-gitlab"] = row("skip", "no --gitlab-project given (nothing was run)")
        if a.bt7:
            if which("gh"):
                try:
                    out.update(core_bt7(core, a))
                except CORE_FAILURES as e:
                    out["BT7-read"] = {**row("no", f"{type(e).__name__}: {e}"), "receipts": core.receipts()}
                    out["BT7"] = row("skip", "BT7-read did not pass, so no fire was awaited")
            else:
                out["BT7-read"] = out["BT7"] = row("skip", "gh is not installed (nothing was run)")
    finally:
        core.stop()
    return out


def core_version(path):
    """What `path --version` says, on a home of its own."""
    if not path or not Path(path).is_file():
        return None
    with tempfile.TemporaryDirectory(prefix="p01-version-") as home:
        try:
            r = subprocess.run([str(Path(path).resolve()), "--version"], capture_output=True, text=True, timeout=20,
                               env={**os.environ, "NUNCHIRO_HOME": home})
        except (OSError, subprocess.SubprocessError):
            return "unknown"
    return r.stdout.strip() or "unknown"


def sources(rows, gitlab):
    gh_ok = rows.get("X1", {}).get("status") == "yes"
    gl_ok = gitlab.get("status") == "yes"
    return {"count": int(gh_ok) + int(gl_ok), "github": gh_ok, "gitlab": gl_ok,
            "note": "counted only when a real list and view ran in this run; Jira and Linear have no page in the app"}


def scratch_dir(project, stamp):
    """The one folder M1 may write and remove inside the remote project."""
    if not stamp or "/" in stamp or ".." in stamp:
        raise ValueError(f"not a scratch stamp: {stamp!r}")
    problem = remote_project_problem(project)
    if problem:
        raise ValueError(f"not a folder to make a scratch folder in: {problem}")
    return f"{project.rstrip('/')}/{SCRATCH}{stamp}"


def ssh_argv(machine, command):
    return ["ssh", *SSH_OPTS, "--", machine, command]


def field(body, name):
    """`name` from a reply's Ok body, or one object down."""
    if isinstance(body, dict):
        if name in body:
            return body[name]
        for v in body.values():
            if isinstance(v, dict) and name in v:
                return v[name]
    return None


def _ok(resp):
    return isinstance(resp, dict) and "Ok" in resp


def _hits(resp):
    body = resp.get("Ok") if _ok(resp) else None
    for key in ("hits", "matches", "results", "paths", "files", "entries"):
        v = field(body, key)
        if isinstance(v, list):
            return v
    return []


# What the core says when its own policy refuses a request (files/confine.rs, files/mod.rs, server.rs). A refusal check
# passes only on one of these: `not found`, a timeout or an ssh failure says nothing about confinement.
REFUSE_FORWARD = "remote forwarding is not permitted"
REFUSE_PATH = ("path not allowed", "outside root")
FORBIDDEN_SIGNS = ("not found",)


def refused_by_policy(resp, reasons):
    """True when `resp` is an Err whose text carries one of the policy `reasons` and is not a mere `not found`."""
    err = resp.get("Err") if isinstance(resp, dict) else None
    if not isinstance(err, str):
        return False
    text = err.lower()
    return any(r in text for r in reasons) and not any(f in text for f in FORBIDDEN_SIGNS)


def check_remote(files, ssh, machine, remote_project, session, stamp):
    """M1: the remote session's file list, read, Go to file, Search and one write on a scratch folder, and the
    refusals the origin/main core makes: `root: data` is never forwarded, `.git` is never served, a write to
    `.nunchiro` is refused (its read is not), `..` leads nowhere. A refusal counts only with a policy reason in its Err.
    `files(request)` is the window's request to the remote machine's core; `ssh(argv, timeout)` runs the real ssh.
    The scratch folder is made and removed with ssh and is the only thing written."""
    scratch = scratch_dir(remote_project, stamp)
    rel = f"{SCRATCH}{stamp}"
    marker = f"p01-marker-{stamp}"
    cmds, problems, steps = [], [], []

    def sh(command):
        r = ssh(ssh_argv(machine, command), SSH_TIMEOUT)
        cmds.append(brief(r))
        return r

    def ask(label, req, expect_ok, reasons=()):
        resp = files({"root": session, **req})  # a request that names its own root (`data`) keeps it
        if expect_ok:
            good = _ok(resp)
        else:
            good = not _ok(resp) and refused_by_policy(resp, reasons)
        steps.append(f"{label} {'ok' if good else 'WRONG'}")
        if not good:
            if expect_ok:
                problems.append(f"{label} was refused: {str(resp)[:120]}")
            elif _ok(resp):
                problems.append(f"{label} was accepted, not refused ({str(resp)[:80]})")
            else:
                problems.append(f"{label} was not a confinement refusal (wanted {' or '.join(reasons)}): {str(resp)[:120]}")
        return resp

    def body():
        made = sh(f"mkdir -p {shlex.quote(scratch + '/.nunchiro')} && printf '%s\\n' {shlex.quote(marker)} > "
                  f"{shlex.quote(scratch + '/probe.txt')} && printf 'policy\\n' > "
                  f"{shlex.quote(scratch + '/.nunchiro/policy.txt')}")
        if made["exit_code"] != 0:
            return f"could not make the scratch folder on {machine}: {why_failed(made)}"
        ask("list", {"op": "files_list", "path": rel}, True)
        read = ask("read", {"op": "file_read", "path": f"{rel}/probe.txt"}, True)
        res = read.get("Ok") if _ok(read) else None
        text, digest = field(res, "text"), field(res, "hash")
        if not (text and marker in str(text)):
            problems.append("read did not return the scratch file's text")
        quick = ask("Go to file", {"op": "files_search", "query": "probe.txt", "path": rel, "names": True}, True)
        if not _hits(quick):
            problems.append("Go to file found no probe.txt")
        search = ask("Search", {"op": "files_search", "query": marker, "path": rel, "names": False}, True)
        if not _hits(search):
            problems.append("Search found no marker text")
        new = f"{marker} edited\n"
        ask("write", {"op": "file_write", "path": f"{rel}/probe.txt", "text": new, "hash": digest or ""}, True)
        landed = sh(f"cat {shlex.quote(scratch + '/probe.txt')}")
        if landed["exit_code"] != 0 or landed["stdout"].strip() != new.strip():
            problems.append("the write did not land on the remote file")
        # Nunchiro's data stays on this Mac: a `data` root is never forwarded, whatever the op.
        ask("data list refused", {"op": "files_list", "root": "data", "path": "artifacts"}, False, (REFUSE_FORWARD,))
        ask("data read refused", {"op": "file_read", "root": "data", "path": "window.json"}, False, (REFUSE_FORWARD,))
        ask("data write refused", {"op": "file_write", "root": "data", "path": "window.json", "text": "x", "hash": ""},
            False, (REFUSE_FORWARD,))
        # `.git` is never served, at any depth (it can hold remotes with tokens).
        ask(".git read refused", {"op": "file_read", "path": ".git/config"}, False, REFUSE_PATH)
        ask(".git list refused", {"op": "files_list", "path": ".git"}, False, REFUSE_PATH)
        # `.nunchiro` is readable, but never written by the window.
        ask("read .nunchiro allowed", {"op": "file_read", "path": f"{rel}/.nunchiro/policy.txt"}, True)
        ask("write .nunchiro refused", {"op": "file_write", "path": f"{rel}/.nunchiro/policy.txt", "text": "x",
                                        "hash": ""}, False, (REFUSE_FORWARD, *REFUSE_PATH))
        ask("read outside refused", {"op": "file_read", "path": "../p01-outside"}, False, REFUSE_PATH)
        ask("write outside refused", {"op": "file_write", "path": f"../{SCRATCH}{stamp}-escape", "text": "x",
                                      "hash": ""}, False, REFUSE_PATH)
        escaped = sh(f"test ! -e {shlex.quote(remote_project.rstrip('/') + '/../' + SCRATCH + stamp + '-escape')}")
        if escaped["exit_code"] != 0:
            problems.append("a refused outside write left a file")
        return None

    try:
        early = body()
    finally:
        cleanup = sh(f"rm -rf {shlex.quote(scratch)}")  # only the scratch folder (scratch_dir refused anything else)
    if cleanup["exit_code"] != 0:
        problems.append(f"scratch cleanup failed, {scratch} may remain on {machine}: {why_failed(cleanup)}")
    refused = [s for s in steps if "refused" in s]
    if early:
        problems.insert(0, early)
    if problems:
        return row("no", f"remote {machine}: {'; '.join(problems)} (refusal checks: {refused})", cmds)
    return row("yes", f"real ssh to {machine}: session {session}; {', '.join(steps)}; the write landed in "
                      f"{scratch}/probe.txt and the folder was removed", cmds)


def tool_versions(run, which):
    out = {}
    for tool, flag in (("gh", "--version"), ("glab", "--version"), ("claude", "--version"), ("ssh", "-V")):
        if not which(tool):
            out[tool] = None
            continue
        r = run([tool, flag], 20)
        out[tool] = ((r["stdout"] or r["stderr"]).strip().splitlines() or [f"exit {r['exit_code']}"])[0]
    return out


def git_commit(root):
    try:
        return subprocess.run(["git", "-C", str(root), "rev-parse", "HEAD"], capture_output=True, text=True,
                              timeout=20).stdout.strip() or "unknown"
    except (OSError, subprocess.SubprocessError):
        return "unknown"


def utc_now():
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def collect(a, run=run_cmd, which=shutil.which, commit=None, now=utc_now, remote=None, reads=None):
    """The evidence record. `reads` is a callable (a, which) -> rows answered by a live core (core_reads); without it
    the tools are asked directly, which says nothing about the core. `remote` is a callable (machine, remote_project,
    stamp) -> row for M1, made by the caller that owns a core; without it M1 is a skip with its reason."""
    started = now()
    versions = tool_versions(run, which)
    rows = {}
    if reads:
        rows.update(reads(a, which))
    else:
        rows.update(check_gh(run, which, a.repo, a.timeout, a.issues_repo))
        rows.update(check_claude(run, which, a.claude_timeout, a.claude_model))
        rows["X1-gitlab"] = check_glab(run, which, a.gitlab_project, a.timeout)
    if a.machine and remote:
        stamp = started.replace("-", "").replace(":", "")
        rows["M1"] = remote(a.machine, a.remote_project, stamp)
    else:
        rows["M1"] = row("skip", "needs --machine ALIAS --remote-project DIR and a built --nunchiro (nothing was run)"
                         if not a.machine else "needs an existing --nunchiro build; real mode never builds")
    return {"schema": SCHEMA, "real": True, "commit": commit or git_commit(Path(__file__).resolve().parents[2]),
            "routed": "core" if reads else "direct",
            "core": core_version(getattr(a, "nunchiro", None)) if reads else None, "write_repo": a.write_repo,
            "started": started, "finished": now(), "repo": a.repo, "issues_repo": a.issues_repo or a.repo, "gitlab_project": a.gitlab_project,
            "machine": a.machine, "tool_versions": versions, "rows": rows,
            "sources": sources(rows, rows["X1-gitlab"])}


def render_text(ev):
    lines = [f"p01 real: true schema {ev['schema']} commit {ev['commit']} started {ev['started']} finished "
             f"{ev['finished']} repo {ev['repo']}",
             f"routed {ev.get('routed', 'direct')} core {ev.get('core') or 'none'}",
             "tools " + "; ".join(f"{k} {v or 'absent'}" for k, v in ev["tool_versions"].items())]
    for name in ROWS:
        r = ev["rows"].get(name)
        if r:
            codes = ",".join("timeout" if c["timed_out"] else "missing" if c["missing"] else str(c["exit_code"])
                             for c in r["commands"])
            got = ", ".join(f"{c['tool']} {' '.join(c['argv'][:2]) if c['tool'] != 'ssh' else 'relay'} rc={c['rc']}"
                            for c in r.get("receipts", [])[:8])
            lines.append(f"{name} {r['status']} {r['evidence']}" + (f" [exit codes {codes}]" if codes else "")
                         + (f" [receipts {got}]" if got else ""))
    s = ev["sources"]
    lines.append(f"sources {s['count']} GitHub issues {'proven' if s['github'] else 'not proven'}, GitLab issues "
                 f"{'proven' if s['gitlab'] else 'not proven'} by the real tools in this run; Jira and Linear have no "
                 f"page in the app")
    return "\n".join(lines) + "\n"


def write_evidence(ev, directory):
    """Writes the evidence .txt and .json with every token scrubbed (a copy is scrubbed; `ev` is left as it is)."""
    d = Path(directory)
    d.mkdir(parents=True, exist_ok=True)
    safe = redact_obj(ev)
    stem = d / f"p01-integrations-real-{safe['started'][:10]}"
    txt, js = f"{stem}.txt", f"{stem}.json"
    Path(txt).write_text(redact(render_text(safe)))
    Path(js).write_text(json.dumps(safe, indent=2) + "\n")
    return txt, js


def exit_code(ev, strict=False):
    statuses = [r["status"] for r in ev["rows"].values()]
    return 1 if "no" in statuses or (strict and "skip" in statuses) else 0


def remote_runner(a, core_cls, ok, root):
    """M1's caller: a core on the real ssh (a built nunchiro only), a session on the machine in `remote_project`
    (the remote's folder, never the local `root`), then check_remote. A setup failure is a `no` that says so, never a
    crash; the started session is closed and the core stopped whatever happens."""
    def go(machine, remote_project, stamp):
        if not a.nunchiro or not Path(a.nunchiro).is_file():
            return row("skip", f"no built nunchiro at {a.nunchiro}; real mode never builds (run cargo build first)")
        bin_ = str(Path(a.nunchiro).resolve())
        local, session_id, result, close_problem, receipts = None, None, None, None, None
        try:
            local = core_cls(bin_, "r", settings={"machines": {machine: {"projects": {str(root): remote_project}}}},
                             env={"NUNCHIRO_BIN": bin_})
            started = json.loads(local.ok("--machine", machine, "session", "start", "--kind", "shell", "--project",
                                          remote_project, "--label", "p01-real", "--", "/bin/cat"))
            session_id = started["session"]["id"]
            if not isinstance(session_id, str) or not session_id:
                raise ValueError(f"session id {session_id!r}")

            def files(req):
                return local.window({"op": "remote", "machine": machine, "request": req})
            result = check_remote(files, run_cmd_ssh, machine, remote_project, session_id, stamp)
        except (RuntimeError, OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as e:
            # ValueError: json.JSONDecodeError too; SubprocessError: Core.run() timeouts
            hint = (" (a release build gives its window socket only to the app: pass a debug build as --nunchiro)"
                    if "operation not granted" in str(e) else "")
            result = row("no", f"M1: could not set up or finish the remote session on {machine}: "
                               f"{type(e).__name__}: {e}{hint}")
        finally:
            try:
                if local is not None and session_id:
                    try:
                        local.ok("--machine", machine, "session", "close", session_id)
                    except (RuntimeError, OSError, subprocess.SubprocessError) as e:
                        close_problem = f"{type(e).__name__}: {e}"
            finally:
                if local is not None:
                    local.stop()
                    if hasattr(local, "receipts"):
                        receipts = local.receipts()
        if receipts is not None:
            relay = [r for r in ran(receipts, "ssh") if "nunchiro machine relay" in " ".join(r["argv"][-1:])]
            if result["status"] == "yes" and not relay:
                result = row("no", f"{result['evidence']} (no receipt of the core's own ssh relay run exiting 0)",
                             result["commands"])
            result["receipts"] = relay or receipts
        if close_problem:
            result = {**result, **row("no", f"{result['evidence']} (M1: session close {session_id} on {machine} "
                                            f"failed: {close_problem})", result["commands"])}
        return result
    return go


def run_cmd_ssh(argv, timeout, stdin=None):
    return run_cmd(argv, timeout, stdin)


def main(a, core_cls=None, ok=None, root=None, reads=core_reads, **collect_kw):
    remote = remote_runner(a, core_cls, ok, root) if (a.machine and core_cls) else None
    ev = collect(a, remote=remote, reads=reads, **collect_kw)
    text = redact(render_text(redact_obj(ev)))  # stdout is scrubbed like the evidence files
    print(text, end="")
    if a.evidence_dir:
        txt, js = write_evidence(ev, a.evidence_dir)
        print(f"evidence {txt} and {js}")
    return exit_code(ev, a.strict)
