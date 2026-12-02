"""Scorecard p01 (Integrations, coding tools) and p22 (Extensibility): the capability rows shown on a core of this run.
Usage: p01_integrations.py [--nunchiro BIN] | --self-test | --real [...] (the real tools; see p01_real.py)

Starts `nunchiro serve` on a new home under /tmp (never ~/.nunchiro) with no network and no real account: a fake `gh`
on its PATH answers from fixed JSON and logs every argv, `origin` is a GitHub URL whose pushes go to a local bare
repository (`pushInsteadOf`), `claude` is the fake of crates/nunchiro/tests/fixtures/agent-cli (its `-p` run answers a
fixed title and body), and `ssh` is scripts/scenario/fake-ssh, which runs a second local core's relay. The window's
requests go over the window's own socket (its token from `window_auth`), as the app sends them. Then:
  G2   the Diff panel's Create PR: pushes the branch to the bare remote, then `gh pr create` with the form's text.
  G3   the PR view (`gh pr view`) and the worktree's by-branch lookup report the PR's CI checks by name.
  G6   Write with AI: one `claude -p` run over the diff fills a commit message (then the app commits) and a PR text.
  X1   the Issues tab lists the repository's open issues, opens one, and a session starts on it in a worktree.
  X1-gitlab (not a rubric row) the second issue source: a fake `glab` (signed in to gitlab.com, fixed GitLab issue
       JSON, its argv logged to glab-runs) answers a project whose origin is a GitLab URL; the Issues tab lists its
       issue and opens it.
  X8   the PR list of the repositories the core knows.
  B1   the in-app browser pane, B2 the agent drives it: need the app's web view, not a core (`no`, with the reason).
  M1   a session started on another machine over SSH (the fake ssh above stands in for the network hop).
  M2   another device pairs over the browser access port, the Mac window allows it, and its socket is answered.
  T10  an MCP server and a skill added in the app reach a new Claude session's launch flags.
  EX1-EX5 (p22): skills made, seen and switched; a hook seen and edited; MCP per project and global; a widget added
       and run; ACP (`no` here: p22 needs a real ACP agent's turn).
  sources: issue and task sources with a page that this run proved (GitHub by X1, GitLab by X1-gitlab), each named
       proven or not; Jira and Linear have no page in the app.
Prints `<row> yes|no <evidence>` per row; exits 1 when a check could not run. Stops only the cores it started.
`--real` leaves all of the above alone and runs G3, X1, X8, G6, X1-gitlab and M1 through the real gh, claude, glab and
ssh, read-only, and keeps the evidence (Rule 6): scripts/measure/p01_real.py."""
import argparse, base64, json, os, socket, subprocess, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(ROOT / "scripts/scenario"))
from lib import clean_env  # noqa: E402
sys.path.insert(0, str(HERE))
import p01_real  # noqa: E402

FAKE_AGENTS = ROOT / "crates/nunchiro/tests/fixtures/agent-cli"
FAKE_SSH = ROOT / "scripts/scenario/fake-ssh"
ORIGIN = "tauri://localhost"  # the app's own window origin (http/mod.rs DEFAULT_ORIGINS)
REPO = "example/app"
GH_URL = f"https://github.com/{REPO}.git"
PR_URL = f"https://github.com/{REPO}/pull/58"
ISSUE_URL = f"https://github.com/{REPO}/issues/41"
HEAD = "0123456789abcdef0123456789abcdef01234567"
CHECKS = [{"status": "COMPLETED", "conclusion": "FAILURE", "state": "", "name": "build",
           "url": f"https://github.com/{REPO}/actions/runs/1/job/2"},
          {"status": "COMPLETED", "conclusion": "SUCCESS", "state": "", "name": "lint", "url": ""}]
# gh answers in the `--jq` shapes the core asks for (pr/mod.rs, pr/issues.rs), as web/tests/pr-shim.ts.
GH = {
    "view": {"number": 58, "title": "Fix the lexer", "url": PR_URL, "state": "OPEN", "isDraft": False, "author": "you",
             "body": "", "createdAt": "2026-11-10T10:00:00Z", "headRefOid": HEAD, "headRefName": "fix-lexer",
             "baseRefName": "main", "reviewDecision": "REVIEW_REQUIRED", "mergeable": "MERGEABLE", "additions": 1,
             "deletions": 0, "labels": [], "requested": [], "latest": [], "checks": CHECKS, "commits": [],
             "comments": [], "reviews": [], "files": []},
    "branch": {"number": 58, "url": PR_URL, "state": "OPEN", "isDraft": False, "reviewDecision": "REVIEW_REQUIRED",
               "headRefName": "fix-lexer", "headOwner": "example", "headRepo": "app", "checks": CHECKS},
    "list": [{"number": 58, "title": "Fix the lexer", "url": PR_URL, "isDraft": False, "author": "you",
              "updatedAt": "2026-11-10T10:00:00Z", "reviewDecision": "REVIEW_REQUIRED", "mergeable": "MERGEABLE",
              "checks": CHECKS}],
    "issues": [{"number": 41, "title": "Crash when the tree is empty", "url": ISSUE_URL, "author": "amy",
                "updatedAt": "2026-11-02T10:00:00Z", "labels": ["bug"], "comments": 1}],
    "issue": {"number": 41, "title": "Crash when the tree is empty", "url": ISSUE_URL, "state": "OPEN",
              "author": "amy", "body": "Steps to reproduce", "createdAt": "2026-11-02T10:00:00Z", "labels": ["bug"],
              "comments": [{"at": "2026-11-02T11:00:00Z", "who": "bob", "text": "same here"}]},
}
GH_SHIM = """#!/bin/sh
D='{d}'
printf '%s|' "$@" >> "$D/gh-runs"; printf '\\n' >> "$D/gh-runs"
case "$1 $2" in
  'auth status') exit 0 ;;
  'pr create') /bin/cat > "$D/gh-stdin"; echo '{pr}' ;;
  'issue list') /bin/cat "$D/gh-issues" ;;
  'issue view') /bin/cat "$D/gh-issue" ;;
  'pr list') /bin/cat "$D/gh-list" ;;
  'pr diff') printf '+added line\\n' ;;
  'pr view') case "$*" in *headRepositoryOwner*) /bin/cat "$D/gh-branch" ;; *) /bin/cat "$D/gh-view" ;; esac ;;
  *) exit 1 ;;
esac
"""
# glab answers in GitLab's own issue objects (`--output json`), as web/tests/pr-shim.ts `glabShim`; only the argv the
# core sends (pr/issues.rs gitlab_list_argv, gitlab_view_argv; git_providers.rs `auth status`) gets an answer.
GL_PATH = "acme/tools/app"
GL_URL = f"https://gitlab.com/{GL_PATH}.git"
GL_ISSUE_URL = f"https://gitlab.com/{GL_PATH}/-/issues/7"
GL_ISSUE = {"id": 901, "iid": 7, "project_id": 5, "title": "GitLab login breaks", "description": "Login fails",
            "state": "opened", "created_at": "2026-11-03T09:00:00.000Z", "updated_at": "2026-11-03T10:00:00.000Z",
            "labels": ["gl-bug"], "author": {"id": 1, "username": "carol", "name": "Carol"}, "user_notes_count": 1,
            "web_url": GL_ISSUE_URL}
GL_NOTES = [{"id": 1, "body": "added ~gl-bug label", "author": {"username": "carol"},
             "created_at": "2026-11-03T09:30:00.000Z", "system": True},
            {"id": 2, "body": "seen on staging", "author": {"username": "dave"},
             "created_at": "2026-11-03T11:00:00.000Z", "system": False}]
GLAB_SHIM = """#!/bin/sh
D='{d}'
printf '%s|' "$@" >> "$D/glab-runs"; printf '\\n' >> "$D/glab-runs"
case "$*" in
  'auth status') echo '  Logged in to gitlab.com as carol' >&2 ;;
  'issue list -R https://gitlab.com/{p} --output json --per-page 30') /bin/cat "$D/glab-issues" ;;
  'issue view 7 -R https://gitlab.com/{p} --comments --per-page 100 --output json') /bin/cat "$D/glab-issue" ;;
  *) exit 1 ;;
esac
"""
# Write with AI's `claude -p` answers one title and body; every other start is the fake agent, its argv logged.
ANSWER = json.dumps({"type": "result", "is_error": False,
                     "result": json.dumps({"title": "Fix the lexer", "body": "It read past the end."})})
CLAUDE_SHIM = """#!/bin/sh
D='{d}'
if [ "$1" = -p ]; then /bin/cat > "$D/claude-stdin"; /bin/cat "$D/claude-answer"; exit; fi
printf '%s\\n' "$*" >> "$D/claude-argv"
exec '{agents}/claude' "$@"
"""


def frame(data, mask):
    """One masked client text frame (RFC 6455 5.2)."""
    n = len(data)
    size = bytes([0x80 | n]) if n < 126 else (bytes([0xFE]) + n.to_bytes(2, "big") if n < 65536
                                                else bytes([0xFF]) + n.to_bytes(8, "big"))
    return bytes([0x81]) + size + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data))


def read_frame(read):
    """(fin, opcode, payload) of one server frame; `read(n)` returns exactly n bytes."""
    b0, b1 = read(2)
    n = b1 & 0x7F
    if n >= 126:
        n = int.from_bytes(read(2 if n == 126 else 8), "big")
    mask = read(4) if b1 & 0x80 else b""
    data = read(n)
    if mask:
        data = bytes(b ^ mask[i % 4] for i, b in enumerate(data))
    return bool(b0 & 0x80), b0 & 0x0F, data


class Ws:
    """A minimal WebSocket client for the core's `/ws` (stdlib only): text frames, ping, fragments."""

    def __init__(self, port, token, origin, host=None):
        self.s = socket.create_connection(("127.0.0.1", port), timeout=60)
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall((f"GET /ws HTTP/1.1\r\nHost: {host or f'127.0.0.1:{port}'}\r\nUpgrade: websocket\r\n"
                        f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
                        f"Sec-WebSocket-Protocol: nunchiro.v1, nunchiro.token.{token}\r\nOrigin: {origin}\r\n\r\n").encode())
        self.f = self.s.makefile("rb")
        status = self.f.readline().decode().strip()
        if " 101 " not in status + " ":
            raise RuntimeError(f"websocket refused: {status}")
        while self.f.readline() not in (b"\r\n", b""):
            pass
        self.n = 0

    def _read(self, n):
        b = self.f.read(n)
        if len(b) != n:
            raise ConnectionError("websocket closed")
        return b

    def recv(self):
        buf, op0 = b"", None
        while True:
            fin, op, data = read_frame(self._read)
            if op == 8:
                raise ConnectionError("websocket closed")
            if op == 9:
                self.s.sendall(frame(data, os.urandom(4)).replace(b"\x81", b"\x8a", 1))
            if op in (9, 10):
                continue
            op0, buf = op0 or op, buf + data
            if fin:
                if op0 == 1:
                    return buf.decode()
                buf, op0 = b"", None  # a binary frame (terminal bytes): not a reply

    def call(self, body, key="request"):
        self.n += 1
        self.s.sendall(frame(json.dumps({"id": self.n, key: body}).encode(), os.urandom(4)))
        while True:
            m = json.loads(self.recv())
            if m.get("id") == self.n:
                return m.get("response")

    def close(self):
        self.s.close()


def ok(response):
    """A window reply's Ok body; raises with the core's refusal."""
    if not isinstance(response, dict) or "Ok" not in response:
        raise RuntimeError(f"refused: {str(response)[:300]}")
    return response["Ok"]


def runs(text, verb):
    """The gh argv lines (`a|b|c|`) that start with `verb` (e.g. 'pr|create')."""
    return [l for l in text.splitlines() if l.startswith(verb + "|")]


def mcp_names(argv_line):
    """The server names of a Claude argv's `--mcp-config=<json>`, sorted; [] without one."""
    for word in argv_line.split(" --"):
        if word.startswith("mcp-config=") or word.startswith("--mcp-config="):
            text = word.split("=", 1)[1]
            return sorted(json.JSONDecoder().raw_decode(text)[0]["mcpServers"])
    return []


def line(row, ok_, evidence):
    return f"{row} {'yes' if ok_ else 'no'} {' '.join(str(evidence).split())}"


def git(cwd, *args):
    return subprocess.run(["git", "-C", str(cwd), "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                           "-c", "gc.auto=0", *args], capture_output=True, text=True, check=True).stdout.strip()


class Core:
    def __init__(self, bin_, name, settings=None, env=None):
        self.bin = bin_
        self.dir = Path(tempfile.mkdtemp(prefix=f"p01{name}-", dir="/tmp")).resolve()  # short: core.sock path limit
        self.home, self.user, self.bin_dir = self.dir / "home", self.dir / "user", self.dir / "bin"
        for d in (self.user, self.bin_dir):
            d.mkdir(parents=True)
        self.home.mkdir(mode=0o700)
        base = {"script_widgets": True, "worktrees_dir": str(self.dir / "wt")}
        (self.home / "settings.json").write_text(json.dumps({**base, **(settings or {})}))
        (self.bin_dir / "claude").write_text(CLAUDE_SHIM.format(d=self.dir, agents=FAKE_AGENTS))
        (self.bin_dir / "claude").chmod(0o700)
        (self.dir / "claude-answer").write_text(ANSWER)
        self.env = clean_env({"NUNCHIRO_HOME": str(self.home), "HOME": str(self.user), "SHELL": "/bin/sh",
                              "PATH": f"{self.bin_dir}:{FAKE_AGENTS}:/usr/bin:/bin",
                              "CLAUDE_CONFIG_DIR": str(self.dir / "claude-data"), "CODEX_HOME": str(self.dir / "codex"),
                              "NUNCHIRO_STARTUP_QUIET_MS": "300", "NUNCHIRO_SHELL_SIZE_WAIT_MS": "0",
                              "NUNCHIRO_TEST_OPENER": "record", **(env or {})})
        self.env.pop("NUNCHIRO_TOKEN", None)
        self.log = open(self.dir / "core.log", "wb")
        self.proc = subprocess.Popen([self.bin, "serve"], env=self.env, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=self.log)
        until = time.time() + 30
        while True:
            try:
                self.call({"op": "snapshot"})
                break
            except (OSError, ValueError):
                if time.time() > until or self.proc.poll() is not None:
                    raise RuntimeError(f"core did not start; log {self.dir / 'core.log'}")
                time.sleep(0.1)
        self.ws = None

    def run(self, *args, stdin=""):
        return subprocess.run([self.bin, *args], env=self.env, input=stdin, capture_output=True, text=True, timeout=60)

    def ok(self, *args):
        r = self.run(*args)
        if r.returncode:
            raise RuntimeError(f"nunchiro {' '.join(args)}: {(r.stderr or r.stdout).strip()}")
        return r.stdout

    def call(self, request):
        token = (self.home / "core.token").read_text()
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(60)
            s.connect(str(self.home / "core.sock"))
            s.sendall((json.dumps({"token": token, "request": request}) + "\n").encode())
            return json.loads(s.makefile(encoding="utf-8").readline())

    def window(self, request, key="request"):
        """One request as the app's window sends it, on the window socket."""
        if self.ws is None:
            auth = ok(self.call({"op": "window_auth"}))
            self.ws = Ws(auth["port"], auth["token"], ORIGIN)
        return self.ws.call(request, key)

    def file(self, name):
        p = self.dir / name
        return p.read_text() if p.exists() else ""

    def stop(self):
        if self.ws:
            self.ws.close()
        try:
            self.run("serve", "stop", "--yes")
            self.proc.wait(timeout=15)
        except Exception:
            self.proc.kill()  # only the core this run started
        self.log.close()


def wait(pred, secs=20):
    until = time.time() + secs
    while time.time() < until:
        v = pred()
        if v:
            return v
        time.sleep(0.2)
    return None


def setup_repo(c):
    """A project on main whose origin is GitHub's URL for gh and a bare repository for pushes; a worktree on
    fix-lexer with a Claude session and one uncommitted edit."""
    for name, text in GH.items():
        (c.dir / f"gh-{name}").write_text(json.dumps(text))
    (c.bin_dir / "gh").write_text(GH_SHIM.format(d=c.dir, pr=PR_URL))
    (c.bin_dir / "gh").chmod(0o700)
    # The fake glab beside it, so no check (X1 included) can ever reach a real glab; X1-gitlab reads it.
    (c.dir / "glab-issues").write_text(json.dumps([GL_ISSUE]))
    (c.dir / "glab-issue").write_text(json.dumps({**GL_ISSUE, "Notes": GL_NOTES}))
    (c.bin_dir / "glab").write_text(GLAB_SHIM.format(d=c.dir, p=GL_PATH))
    (c.bin_dir / "glab").chmod(0o700)
    bare, project = c.user / "origin.git", c.user / "app"
    git(c.user, "init", "-q", "--bare", "-b", "main", str(bare))
    project.mkdir()
    git(project, "init", "-q", "-b", "main")
    (project / "lex.rs").write_text("fn a() {}\n")
    git(project, "add", "-A")
    git(project, "commit", "-q", "-m", "init")
    git(project, "remote", "add", "origin", GH_URL)
    git(project, "config", f"url.{bare}.pushInsteadOf", GH_URL)
    git(project, "push", "-q", "-u", "origin", "main")
    git(project, "remote", "set-head", "origin", "main")
    wts = json.loads(c.ok("worktree", "create", "--project", str(project), "--branch", "fix-lexer", "--no-focus"))
    wt = next(w for w in wts["worktrees"] if w["branch"] == "fix-lexer")
    s = json.loads(c.ok("session", "start", "--kind", "claude", "--project", wt["path"], "--label", "lexer"))["session"]
    for k, v in (("user.name", "t"), ("user.email", "t@example.invalid")):
        git(s["cwd"], "config", k, v)
    (Path(s["cwd"]) / "lex.rs").write_text("fn a() { b() }\n")
    return bare, project, s


def g6(c, ctx):
    _, _, s = ctx
    w = ok(c.window({"op": "pr_write", "session": s["id"], "commit": True}))
    draft = ok(c.window({"op": "commit_draft", "session": s["id"]}))
    done = ok(c.window({"op": "git_commit", "session": s["id"], "message": w["message"], "head": draft["head"],
                        "changes": w["changes"]}))
    pr = ok(c.window({"op": "pr_write", "session": s["id"]}))
    asked = c.file("claude-stdin")
    good = (done["subject"] == "Fix the lexer" and git(s["cwd"], "log", "-1", "--format=%s") == "Fix the lexer"
            and pr["title"] == "Fix the lexer" and "+fn a() { b() }" in asked)
    return good, (f"Write with AI: one `claude -p` run (fake claude, fixed answer) read the diff and filled the commit "
                  f"message {w['message'].splitlines()[0]!r} (agent {w['agent']}); the app committed "
                  f"{done['commit'][:7]} with it; the PR form's run gave title {pr['title']!r}")


def g2(c, ctx):
    bare, _, s = ctx
    d = ok(c.window({"op": "pr_draft", "session": s["id"]}))["draft"]
    push = d["push"]
    made = ok(c.window({"op": "pr_create", "session": s["id"], "head": d["head"], "remote": push["remote"],
                        "branch": push["branch"], "ahead": push["ahead"], "key": push["key"], "title": d["title"],
                        "body": "Body from the form", "base": d["bases"][0], "draft": False}))
    on_remote = git(bare, "rev-parse", "refs/heads/fix-lexer")
    create = runs(c.file("gh-runs"), "pr|create")
    good = made["url"] == PR_URL and on_remote == d["head"] and create and c.file("gh-stdin") == "Body from the form"
    return good, (f"Create PR: pushed {made['pushed']} commit(s) to the bare remote (fix-lexer = {on_remote[:7]}), "
                  f"then gh {create[-1][:-1] if create else 'never asked'}; PR #{made['number']}")


def g3(c, ctx):
    _, _, s = ctx
    view = ok(c.window({"op": "pr_view", "url": PR_URL}))["view"]
    branch = ok(c.window({"op": "pr_branch", "path": s["cwd"]}))["pr"] or {}
    failed = [x.get("name") for x in view.get("failed", [])] if isinstance(view.get("failed"), list) else []
    row_failed = [x.get("name") for x in branch.get("failed", [])]
    good = view.get("checks") == "fail" and failed == ["build"] and row_failed == ["build"]
    return good, (f"PR view of #{view.get('number')}: checks {view.get('checks')!r}, failing {failed}; the worktree's "
                  f"by-branch lookup: PR #{branch.get('number')} {branch.get('state')!r}, failing {row_failed} "
                  f"(gh fixture)")


def x8(c, ctx):
    prs = ok(c.window({"op": "pr_list"}))["prs"]
    good = any(p["url"] == PR_URL for p in prs)
    return good, f"PR list: {['%s#%s checks %s' % (p['repo'], p['number'], p['checks']) for p in prs]} (gh pr list fixture)"


def x1(c, ctx):
    _, project, _ = ctx
    issues = ok(c.window({"op": "pr_list", "issues": True}))["issues"]
    issue = ok(c.window({"op": "pr_view", "url": ISSUE_URL}))["issue"]
    wt = ok(c.window({"op": "worktree", "operation": "create", "project": str(project), "branch": None, "base": "",
                      "label": "", "from": ISSUE_URL}))["worktrees"][-1]
    s = ok(c.window({"op": "start", "folder": wt["path"], "session": {"kind": "claude", "project": str(project)}}))
    s = s["session"]
    good = any(i["url"] == ISSUE_URL for i in issues) and issue.get("number") == 41 and s["cwd"] == wt["path"]
    return good, (f"Issues tab: {['%s#%s' % (i['repo'], i['number']) for i in issues]}; issue #{issue.get('number')} opened "
                  f"with {len(issue.get('comments', []))} comment(s), its project {issue.get('project')}; worktree "
                  f"branch {wt['branch']!r} made from the issue link and Claude session {s['id']} started in it")


def x1_gitlab(c, _ctx):
    """The second issue source: a project whose origin is GitLab lists and opens its issues through the fake glab
    (written by setup_repo)."""
    project = c.user / "gl-app"
    project.mkdir()
    git(project, "init", "-q", "-b", "main")
    git(project, "remote", "add", "origin", GL_URL)
    # A session there makes it a known project, whose GitLab origin the Issues view reads.
    c.ok("session", "start", "--kind", "shell", "--project", str(project), "--label", "gitlab", "--", "/bin/cat")
    issues = ok(c.window({"op": "pr_list", "issues": True}))["issues"]
    viewed = c.window({"op": "pr_view", "url": GL_ISSUE_URL})
    issue = viewed.get("Ok", {}).get("issue", {}) if isinstance(viewed, dict) else {}
    log = c.file("glab-runs")
    listed, opened = runs(log, "issue|list"), runs(log, "issue|view")
    mine = [i for i in issues if i.get("source") == "gitlab"]
    # Only the user notes, oldest first: the system note must be filtered out by the core.
    notes = [{"at": n["created_at"], "who": n["author"]["username"], "text": n["body"]}
             for n in GL_NOTES if not n["system"]]
    gh_asked = [l for l in c.file("gh-runs").splitlines() if GL_PATH in l]
    good = (any(i["url"] == GL_ISSUE_URL and i["title"] == GL_ISSUE["title"] for i in mine) and listed and opened
            and issue.get("number") == 7 and issue.get("title") == GL_ISSUE["title"]
            and issue.get("comments") == notes and issue.get("project") == str(project) and not gh_asked)
    shown = issue and (f"issue #{issue.get('number')} {issue.get('title')!r} opened with comments "
                       f"{[(n.get('who'), n.get('text')) for n in issue.get('comments', [])]}, its project "
                       f"{issue.get('project')}")
    return good, (f"not a rubric row; feeds sources: Issues tab: GitLab "
                  f"{['%s#%s %r' % (i['repo'], i['number'], i['title']) for i in mine]} beside "
                  f"{len(issues) - len(mine)} GitHub; {shown or 'pr_view refused: %s' % str(viewed)[:200]}; glab ran "
                  f"{(listed or ['no issue list'])[-1].rstrip('|')} and "
                  f"{(opened or ['no issue view'])[-1].rstrip('|')}; gh lines naming {GL_PATH}: {len(gh_asked)}. "
                  f"Limits: a fake glab (fixed GitLab issue JSON, signed in to gitlab.com in its auth status), no "
                  f"network, no real GitLab account: it proves Nunchiro drives glab and shows its answers")


def m2(c, _ctx):
    with socket.socket() as so:
        so.bind(("127.0.0.1", 0))
        port = so.getsockname()[1]
    st = ok(c.window({"op": "set", "enabled": True, "port": port}, key="browser"))
    try:
        body = json.dumps({"name": "Phone"}).encode()
        with socket.create_connection(("127.0.0.1", port), timeout=10) as s:
            s.sendall((f"POST /pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n"
                       f"Content-Type: application/json\r\nContent-Length: {len(body)}\r\n\r\n").encode() + body)
            ask = json.loads(s.makefile("rb").read().split(b"\r\n\r\n", 1)[1])
        ok(c.window({"op": "answer", "id": ask["id"], "allow": True}, key="browser"))
        with socket.create_connection(("127.0.0.1", port), timeout=10) as s:
            s.sendall(f"GET /pair/{ask['id']} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n".encode())
            got = json.loads(s.makefile("rb").read().split(b"\r\n\r\n", 1)[1])
        phone = Ws(port, got["token"], f"http://127.0.0.1:{port}")
        sessions = ok(phone.call({"op": "list"}))
        phone.close()
        n = len(sessions.get("sessions", sessions) if isinstance(sessions, dict) else sessions)
    finally:
        c.window({"op": "set", "enabled": False, "port": port}, key="browser")
    return got.get("state") == "allowed", (f"browser access on {st.get('status', st).get('addresses')}; a device "
                                           f"asked to pair, the Mac window allowed it, its socket listed {n} session(s) "
                                           f"(loopback stands in for the phone's network)")


def t10_ex(c, ctx):
    """T10 and EX1-EX4 on one Claude start: returns {row: (ok, evidence)}."""
    _, project, _ = ctx
    out = {}
    c.ok("extensions", "mcp", "add", "docs", "--", "/bin/echo", "docs")
    c.ok("extensions", "mcp", "add", "lint", "--project", str(project), "--", "/bin/echo", "lint")
    ok(c.window({"op": "extensions_mcp_add", "name": "notes", "command": ["/bin/echo", "notes"]}))
    c.ok("extensions", "new", "tidy", "--about", "Tidy the notes")
    c.ok("extensions", "on", "custom:tidy", "--yes")
    made = ok(c.window({"op": "extensions_skill_new", "name": "guard", "description": "Check each command",
                        "hook": True}))
    listed = {i["id"]: i for i in made["items"]}
    hook = ok(c.window({"op": "extensions_item_read", "id": "custom:guard", "path": "hooks/hooks.json"}))
    text = hook.get("text", "")
    saved = json.loads(text) if text else {}
    saved["description"] = "edited by p01"
    ok(c.window({"op": "extensions_item_save", "id": "custom:guard", "path": "hooks/hooks.json",
                 "text": json.dumps(saved), "base": text}))
    edited = "edited by p01" in (c.home / "extensions/guard/hooks/hooks.json").read_text()
    before = c.file("claude-argv").count("\n")
    c.ok("session", "start", "--kind", "claude", "--project", str(project), "--label", "ext")
    argv = wait(lambda: c.file("claude-argv").splitlines()[before:] or None) or [""]
    names = mcp_names(argv[-1])
    plugin = f"{c.home}/extensions/tidy" in argv[-1]
    cli_list = c.ok("extensions", "list")
    ok(c.window({"op": "quit_settings", "patch": {"features": {"extensions.enabled": []}}}))
    off = "custom:tidy\tskill\toff" in c.ok("extensions", "list")
    other = json.loads(c.ok("session", "start", "--kind", "claude", "--project", str(c.user), "--label", "elsewhere"))
    argv2 = wait(lambda: c.file("claude-argv").splitlines()[before + 1:] or None) or [""]
    out["T10"] = (names == ["docs", "lint", "notes"] and plugin,
                  f"MCP server `notes` added from the window and `docs` from the CLI, skill custom:tidy made and "
                  f"switched on; the next Claude start got --mcp-config with {names} and --plugin-dir for tidy: {plugin}")
    out["EX1"] = ("custom:tidy" in cli_list and "custom:tidy" in listed and off and plugin,
                  f"skill made with `extensions new`, listed by the CLI and the window, switched on from the CLI "
                  f"(reached the launch) and off from the window (`extensions list` then shows off: {off})")
    out["EX2"] = ("custom:guard" in listed and edited,
                  f"hook item custom:guard made from the window ({listed.get('custom:guard', {}).get('kind')}), its "
                  f"hooks/hooks.json read and saved from the window: edit on disk {edited}")
    proj_only = mcp_names(argv2[-1]) if other.get("session") else []
    out["EX3"] = (names == ["docs", "lint", "notes"] and "lint" not in proj_only and "docs" in proj_only,
                  f"global servers docs and notes reach a session in any folder ({proj_only}); `lint` (added with "
                  f"--project) only sessions of that project ({names})")
    c.ok("widget", "new", "hello")
    c.ok("widget", "allow", "hello", "--read")
    ran = c.window({"op": "widget_run", "name": "hello"})
    out["EX4"] = ("Ok" in ran, f"`widget new hello` + `widget allow hello --read`; the window's run of it: "
                               f"{str(ran.get('Ok', ran))[:160]}")
    return out


def m1(bin_, project_map):
    """A session on another machine: the local core's ssh is the fake (a second local core's relay)."""
    remote = Core(bin_, "r")
    try:
        rproj = remote.user / "remote-app"
        rproj.mkdir()
        shim = remote.dir / "ssh"
        shim.write_text(f"#!/bin/sh\nexec '{FAKE_SSH}' \"$@\"\n")
        shim.chmod(0o700)
        local = Core(bin_, "m", settings={"machines": {"other": {"projects": {project_map: str(rproj)}}}},
                     env={"NUNCHIRO_SSH": str(shim), "NUNCHIRO_FAKE_REMOTE_HOME": str(remote.home),
                          "NUNCHIRO_BIN": str(bin_)})
        try:
            s = json.loads(local.ok("--machine", "other", "session", "start", "--kind", "shell", "--project",
                                    str(rproj), "--label", "remote", "--", "/bin/cat"))["session"]
            status = json.loads(local.ok("machine", "status", "other"))["machines"][0]["status"]
            there = [x["id"] for x in remote.call({"op": "snapshot"})["Ok"]["sessions"]]
        finally:
            local.stop()
    finally:
        remote.stop()
    return s.get("machine") == "other" and status == "reachable", (
        f"`--machine other session start` made session {s.get('id')} on machine {s.get('machine')!r}, status "
        f"{status!r}; the other core lists {len(there)} session(s) (scripts/scenario/fake-ssh stands in for SSH)")


NOT_HERE = {
    "B1": "not provable on a core: the browser pane is the app's WKWebView (tests/scenario/browser_tasks.py drives "
          "the debug app)",
    "B2": "not provable on a core: `nunchiro browser` verbs wait for the app's web view to take them "
          "(tests/scenario/browser_tasks.py)",
    "EX5": "not provable here: p22 needs a real ACP agent's turn in this run (scripts/scenario/acp-real-agent.sh)",
}
ORDER = ["G2", "G3", "G6", "X1", "X1-gitlab", "X8", "B1", "B2", "M1", "M2", "T10", "EX1", "EX2", "EX3", "EX4", "EX5"]


def self_test():
    data = b'{"id":1}'
    mask = b"\x01\x02\x03\x04"
    f = frame(data, mask)
    assert f[:2] == b"\x81\x88" and f[2:6] == mask
    buf = iter([f[:2], f[2:6], f[6:]])
    assert read_frame(lambda n: next(buf)) == (True, 1, data)
    big = frame(b"x" * 300, mask)
    assert big[1] == 0xFE and int.from_bytes(big[2:4], "big") == 300
    server = b"\x81\x05hello"
    pos = [0]

    def rd(n):
        pos[0] += n
        return server[pos[0] - n:pos[0]]
    assert read_frame(rd) == (True, 1, b"hello")
    log = "pr|create|--repo=example/app|--head=fix-lexer|\nissue|list|--repo|example/app|\n"
    assert runs(log, "pr|create") == ["pr|create|--repo=example/app|--head=fix-lexer|"] and runs(log, "pr|view") == []
    cfg = json.dumps({"mcpServers": {"b": {}, "a": {"command": "x"}}})
    assert mcp_names(f"--session-id 1 --mcp-config={cfg} --plugin-dir /p") == ["a", "b"]
    assert mcp_names("--session-id 1") == []
    assert line("G2", True, "a\n b") == "G2 yes a b" and line("B1", False, "x").startswith("B1 no")
    try:
        ok({"Err": "nope"})
        raise AssertionError("ok() accepted a refusal")
    except RuntimeError:
        pass
    print("p01_integrations.py self-test ok")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--nunchiro", default=str(ROOT / "target/debug/nunchiro"))
    ap.add_argument("--self-test", action="store_true", help="the parsing only; no core")
    p01_real.add_args(ap)
    a = ap.parse_args()
    p01_real.check_remote_flags(a, ap.error)
    if a.real:  # the real tools; the default mode below is untouched
        return p01_real.main(a, Core, ok, ROOT)
    if a.self_test:
        return self_test()
    if not Path(a.nunchiro).is_file():
        subprocess.run(["cargo", "build", "-j", "2", "-p", "nunchiro"], cwd=ROOT, check=True)
    bin_ = str(Path(a.nunchiro).resolve())
    out, could_not = {r: line(r, False, why) for r, why in NOT_HERE.items()}, False
    c = Core(bin_, "")
    try:
        ok(c.window({"op": "pr_live_set", "on": True}))  # the PR view's opt-in (Settings), as the person turns it on
        ctx = setup_repo(c)
        # G6 commits the edit that G2 then pushes; G2's PR makes its repository one the lists read (X8, X1).
        for row, check in (("G6", g6), ("G2", g2), ("G3", g3), ("X8", x8), ("X1", x1), ("X1-gitlab", x1_gitlab),
                           ("M2", m2)):
            try:
                out[row] = line(row, *check(c, ctx))
            except Exception as e:  # noqa: BLE001 - a check that could not run is a no with its reason
                out[row], could_not = line(row, False, f"could not run: {e}"), True
        try:
            for row, r in t10_ex(c, ctx).items():
                out[row] = line(row, *r)
        except Exception as e:  # noqa: BLE001
            for row in ("T10", "EX1", "EX2", "EX3", "EX4"):
                out.setdefault(row, line(row, False, f"could not run: {e}"))
            could_not = True
        x1_ok = out.get("X1", "").startswith("X1 yes")
        gl_ok = out.get("X1-gitlab", "").startswith("X1-gitlab yes")
    finally:
        c.stop()
    try:
        out["M1"] = line("M1", *m1(bin_, str(ROOT)))
    except Exception as e:  # noqa: BLE001
        out["M1"], could_not = line("M1", False, f"could not run: {e}"), True
    print("\n".join(out[r] for r in ORDER))
    proven = {True: "proven", False: "not proven"}
    print(f"sources {x1_ok + gl_ok} GitHub issues (gh issue list and view) {proven[x1_ok]}, GitLab issues (glab issue "
          f"list and view) {proven[gl_ok]} in this run; Jira and Linear have no page in the app")
    print(f"home {c.home} (core log {c.dir / 'core.log'})")
    return 1 if could_not else 0


if __name__ == "__main__":
    sys.exit(main())
