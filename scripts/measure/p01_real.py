"""Scorecard p01 `--real` mode: the same capability rows, shown through the real tools (Rule 6).
Usage: p01_integrations.py --real [--repo OWNER/NAME] [--issues-repo OWNER/NAME] [--gitlab-project GROUP/PROJECT]
                          [--machine ALIAS --remote-project DIR --nunchiro BIN] [--evidence-dir DIR] [--strict]

The default mode of p01_integrations.py answers from stand-ins (a fake gh, claude and ssh); a row proven only that
way is partial. This mode runs the real tools and keeps what they said. It never builds anything, never writes to
GitHub or GitLab and never changes a tracked file:
  G3, X1, X8  `gh auth status`, `gh issue list`, `gh issue view`, `gh pr list`, `gh pr view` on --repo (default
              nunchiro/nunchiro): the issue list and view, the pull request list and one pull request's checks.
              X1 reads --issues-repo when given (a repository with no issue, such as one with issues unused, cannot
              show a list and view). gh is only ever asked to read: assert_read_only refuses every other gh and glab command.
  G6          one `claude -p` run (the arguments Write with AI uses: no tools, no MCP, nothing saved) over a small
              diff of its own, with a timeout; skipped when claude is not installed.
  X1-gitlab   with --gitlab-project, `glab issue list` and `glab issue view` on it; skipped, with the reason, when
              glab is not installed or not signed in. The source count is 1 (GitHub) until that passes, then 2.
  M1          with --machine and --remote-project (and --nunchiro, an existing build; real mode never builds): a
              core with the real ssh starts a session on the machine and the remote's file list, read, Go to file,
              Search and one write are done on a scratch folder made inside --remote-project (p01-scratch-<time>,
              removed at the end); `.nunchiro` and out-of-folder paths must be refused.
Writes <evidence-dir>/p01-integrations-real-<date>.txt and .json: the commit, the tool versions, the times, each
command's argv and exact exit code, and `real: true`. A row is yes, no (it ran and failed) or skip (it could not
run: no tool, no sign-in, not asked). Exit 1 on a no, and with --strict on a skip too.
"""
import argparse
import datetime
import json
import shlex
import shutil
import subprocess
from pathlib import Path

SCHEMA = "p01-real/1"
DEFAULT_REPO = "nunchiro/nunchiro"
ROWS = ["G3", "G6", "X1", "X8", "X1-gitlab", "M1"]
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


def assert_read_only(argv):
    """Raises ValueError unless argv is `--version` or one of the read-only gh or glab commands above."""
    if not argv:
        raise ValueError("empty command")
    tool = argv[0]
    if tool not in READ_ONLY:
        return
    if argv[1:2] == ["--version"]:
        return
    if tuple(argv[1:3]) not in READ_ONLY[tool]:
        raise ValueError(f"not a read-only {tool} command: {' '.join(argv)}")


def run_cmd(argv, timeout, stdin=None):
    """One command with a timeout: {argv, exit_code, stdout, stderr, timed_out, missing, seconds}; never raises
    for a failing, slow or missing tool (a gh or glab write raises ValueError before it starts)."""
    assert_read_only(argv)
    out = {"argv": list(argv), "exit_code": None, "stdout": "", "stderr": "", "timed_out": False, "missing": False}
    t0 = datetime.datetime.now()
    try:
        r = subprocess.run(argv, input=stdin, capture_output=True, text=True, timeout=timeout)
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
                    help="run the rows through the real gh, claude, glab and ssh (read-only; never builds)")
    ap.add_argument("--repo", default=DEFAULT_REPO, help="the GitHub repository gh reads (--real)")
    ap.add_argument("--issues-repo", help="the GitHub repository whose issues X1 reads (--real; default --repo)")
    ap.add_argument("--gitlab-project", help="GROUP/PROJECT glab reads (--real); skipped without glab")
    ap.add_argument("--machine", help="the ssh alias of another Mac for M1 (--real; needs --remote-project)")
    ap.add_argument("--remote-project", help="a project folder on --machine; a scratch folder is made in it")
    ap.add_argument("--timeout", type=int, default=60, help="seconds each gh or glab command may take (--real)")
    ap.add_argument("--claude-timeout", type=int, default=120, help="seconds the claude run may take (--real)")
    ap.add_argument("--claude-model", default="haiku", help="the model of the claude run (--real)")
    ap.add_argument("--evidence-dir", help="write the evidence .txt and .json here (--real)")
    ap.add_argument("--strict", action="store_true", help="a skipped row fails the run (--real)")
    return ap


def parse_args(argv=None):
    ap = add_args(argparse.ArgumentParser(description="p01 real mode"))
    ap.add_argument("--nunchiro", default=None, help="an existing nunchiro build, for M1")
    a = ap.parse_args(argv)
    check_remote_flags(a, ap.error)
    return a


def check_remote_flags(a, error):
    if bool(a.machine) != bool(a.remote_project):
        error("--machine and --remote-project go together")


def row(status, evidence, commands=()):
    return {"status": status, "evidence": " ".join(str(evidence).split()), "commands": list(commands)}


def brief(r):
    """The record kept of one command: argv, exact exit code, timing and a short head of what it said."""
    return {"argv": r["argv"], "exit_code": r["exit_code"], "timed_out": r.get("timed_out", False),
            "missing": r.get("missing", False), "seconds": r.get("seconds"),
            "stdout_head": r["stdout"][:300], "stderr_head": r["stderr"][:300]}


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
    if listing["exit_code"] != 0 or issues is None or not issues:
        why = why_failed(listing) if listing["exit_code"] != 0 else f"{issues_repo} has no issue, open or closed, to list and open (name another real repository with --issues-repo)"
        out["X1"] = row("no", why, cmds[1:])
    else:
        n = str(issues[0]["number"])
        view = go("issue", "view", n, "--repo", issues_repo, "--json", "number,title,url,state,comments")
        opened = parse(view, dict)
        good = view["exit_code"] == 0 and opened and str(opened.get("number")) == n
        out["X1"] = row("yes" if good else "no",
                        f"gh issue list on {issues_repo}: {len(issues)} issue(s) {['#%s' % i['number'] for i in issues]}; "
                        f"gh issue view {n} exit {view['exit_code']}: {opened.get('title') if opened else why_failed(view)!r}",
                        cmds[1:])
    n_before = len(cmds)
    prs_r = go("pr", "list", "--repo", repo, "--state", "all", "--limit", "10", "--json",
               "number,title,url,state,statusCheckRollup")
    prs = parse(prs_r)
    if prs_r["exit_code"] != 0 or prs is None or not prs:
        out["X8"] = row("no", why_failed(prs_r) if prs_r["exit_code"] != 0 else f"{repo} has no pull request to list",
                        cmds[n_before:])
        out["G3"] = row("no", "no pull request list, so no pull request's checks to read", cmds[n_before:])
        return out
    out["X8"] = row("yes", f"gh pr list on {repo}: {len(prs)} pull request(s) {['#%s' % p['number'] for p in prs]}",
                    cmds[n_before:])
    pick = next((p for p in prs if p.get("statusCheckRollup")), prs[0])
    view = go("pr", "view", str(pick["number"]), "--repo", repo, "--json", "number,url,state,statusCheckRollup")
    data = parse(view, dict) or {}
    checks = data.get("statusCheckRollup")
    names = [c.get("name") or c.get("context") for c in checks] if isinstance(checks, list) else []
    good = view["exit_code"] == 0 and bool(names)
    out["G3"] = row("yes" if good else "no",
                    f"gh pr view {pick['number']} exit {view['exit_code']}: checks {names[:8]}" if good else
                    (why_failed(view) if view["exit_code"] != 0 else f"PR #{pick['number']} reported no checks"),
                    cmds[n_before + 1:])
    return out


def check_claude(run, which, timeout, model):
    """{G6}: one real `claude -p` run, no tools, over a small diff."""
    if not which("claude"):
        return {"G6": row("skip", "claude is not installed (nothing was run)")}
    argv = ["claude", *[a.format(model=model) for a in CLAUDE_ARGS]]
    r = run(argv, timeout, PROMPT)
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
    issues = parse(listing)
    if listing["exit_code"] != 0 or not issues:
        return row("no", why_failed(listing) if listing["exit_code"] != 0 else f"{project} has no issue to list", cmds)
    n = str(issues[0].get("iid"))
    view = run(["glab", "issue", "view", n, "-R", url, "--comments", "--per-page", "100", "--output", "json"], timeout)
    cmds.append(brief(view))
    opened = parse(view, dict)
    good = view["exit_code"] == 0 and opened is not None
    return row("yes" if good else "no", f"glab issue list on {project}: {len(issues)} issue(s); glab issue view {n} exit "
                                        f"{view['exit_code']}", cmds)


def sources(rows, gitlab):
    gh_ok = rows.get("X1", {}).get("status") == "yes"
    gl_ok = gitlab.get("status") == "yes"
    return {"count": int(gh_ok) + int(gl_ok), "github": gh_ok, "gitlab": gl_ok,
            "note": "counted only when a real list and view ran in this run; Jira and Linear have no page in the app"}


def scratch_dir(project, stamp):
    """The one folder M1 may write and remove inside the remote project."""
    if not stamp or "/" in stamp or ".." in stamp:
        raise ValueError(f"not a scratch stamp: {stamp!r}")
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


def check_remote(files, ssh, machine, remote_project, session, stamp):
    """M1: the remote session's file list, read, Go to file, Search and one write on a scratch folder, and the
    refusals. `files(request)` is the window's request to the remote machine's core; `ssh(argv, timeout)` runs
    the real ssh. The scratch folder is made and removed with ssh and is the only thing written."""
    scratch = scratch_dir(remote_project, stamp)
    rel = f"{SCRATCH}{stamp}"
    marker = f"p01-marker-{stamp}"
    cmds, problems, steps = [], [], []

    def sh(command):
        r = ssh(ssh_argv(machine, command), SSH_TIMEOUT)
        cmds.append(brief(r))
        return r

    def ask(label, req, expect_ok):
        resp = files({**req, "root": session})
        good = _ok(resp) == expect_ok
        steps.append(f"{label} {'ok' if good else 'WRONG'}")
        if not good:
            problems.append(f"{label} was refused: {str(resp)[:120]}" if expect_ok
                            else f"{label} was accepted, not refused ({str(resp)[:80]})")
        return resp

    try:
        made = sh(f"mkdir -p {shlex.quote(scratch)} && printf '%s\\n' {shlex.quote(marker)} > "
                  f"{shlex.quote(scratch + '/probe.txt')}")
        if made["exit_code"] != 0:
            return row("no", f"could not make the scratch folder on {machine}: {why_failed(made)}", cmds)
        ask("list", {"op": "files_list", "path": rel}, True)
        read = ask("read", {"op": "file_read", "path": f"{rel}/probe.txt"}, True)
        body = read.get("Ok") if _ok(read) else None
        text, digest = field(body, "text"), field(body, "hash")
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
        ask("read .nunchiro refused", {"op": "file_read", "path": ".nunchiro/config"}, False)
        ask("list .nunchiro refused", {"op": "files_list", "path": ".nunchiro"}, False)
        ask("write .nunchiro refused", {"op": "file_write", "path": ".nunchiro/p01-probe", "text": "x", "hash": ""}, False)
        ask("read outside refused", {"op": "file_read", "path": "../p01-outside"}, False)
        ask("write outside refused", {"op": "file_write", "path": f"../{SCRATCH}{stamp}-escape", "text": "x",
                                      "hash": ""}, False)
        escaped = sh(f"test ! -e {shlex.quote(remote_project.rstrip('/') + '/../' + SCRATCH + stamp + '-escape')}")
        if escaped["exit_code"] != 0:
            problems.append("a refused outside write left a file")
    finally:
        sh(f"rm -rf {shlex.quote(scratch)}")  # only the scratch folder (scratch_dir refused anything else)
    refused = [s for s in steps if "refused" in s]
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


def collect(a, run=run_cmd, which=shutil.which, commit=None, now=utc_now, remote=None):
    """The evidence record. `remote` is a callable (machine, remote_project, stamp) -> row for M1, made by the
    caller that owns a core; without it M1 is a skip with its reason."""
    started = now()
    versions = tool_versions(run, which)
    rows = {}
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
            "started": started, "finished": now(), "repo": a.repo, "issues_repo": a.issues_repo or a.repo, "gitlab_project": a.gitlab_project,
            "machine": a.machine, "tool_versions": versions, "rows": rows,
            "sources": sources(rows, rows["X1-gitlab"])}


def render_text(ev):
    lines = [f"p01 real: true schema {ev['schema']} commit {ev['commit']} started {ev['started']} finished "
             f"{ev['finished']} repo {ev['repo']}",
             "tools " + "; ".join(f"{k} {v or 'absent'}" for k, v in ev["tool_versions"].items())]
    for name in ROWS:
        r = ev["rows"].get(name)
        if r:
            codes = ",".join("timeout" if c["timed_out"] else "missing" if c["missing"] else str(c["exit_code"])
                             for c in r["commands"])
            lines.append(f"{name} {r['status']} {r['evidence']}" + (f" [exit codes {codes}]" if codes else ""))
    s = ev["sources"]
    lines.append(f"sources {s['count']} GitHub issues {'proven' if s['github'] else 'not proven'}, GitLab issues "
                 f"{'proven' if s['gitlab'] else 'not proven'} by the real tools in this run; Jira and Linear have no "
                 f"page in the app")
    return "\n".join(lines) + "\n"


def write_evidence(ev, directory):
    d = Path(directory)
    d.mkdir(parents=True, exist_ok=True)
    stem = d / f"p01-integrations-real-{ev['started'][:10]}"
    txt, js = f"{stem}.txt", f"{stem}.json"
    Path(txt).write_text(render_text(ev))
    Path(js).write_text(json.dumps(ev, indent=2) + "\n")
    return txt, js


def exit_code(ev, strict=False):
    statuses = [r["status"] for r in ev["rows"].values()]
    return 1 if "no" in statuses or (strict and "skip" in statuses) else 0


def remote_runner(a, core_cls, ok, root):
    """M1's caller: a core on the real ssh (a built nunchiro only), a session on the machine, then check_remote."""
    def go(machine, remote_project, stamp):
        if not a.nunchiro or not Path(a.nunchiro).is_file():
            return row("skip", f"no built nunchiro at {a.nunchiro}; real mode never builds (run cargo build first)")
        bin_ = str(Path(a.nunchiro).resolve())
        local = core_cls(bin_, "r", settings={"machines": {machine: {"projects": {str(root): remote_project}}}},
                         env={"NUNCHIRO_BIN": bin_})
        try:
            session = json.loads(local.ok("--machine", machine, "session", "start", "--kind", "shell", "--project",
                                          str(root), "--label", "p01-real", "--", "/bin/cat"))["session"]

            def files(req):
                return local.window({"op": "remote", "machine": machine, "request": req})
            return check_remote(files, run_cmd_ssh, machine, remote_project, session["id"], stamp)
        finally:
            local.stop()
    return go


def run_cmd_ssh(argv, timeout, stdin=None):
    return run_cmd(argv, timeout, stdin)


def main(a, core_cls=None, ok=None, root=None):
    remote = remote_runner(a, core_cls, ok, root) if (a.machine and core_cls) else None
    ev = collect(a, remote=remote)
    text = render_text(ev)
    print(text, end="")
    if a.evidence_dir:
        txt, js = write_evidence(ev, a.evidence_dir)
        print(f"evidence {txt} and {js}")
    return exit_code(ev, a.strict)
