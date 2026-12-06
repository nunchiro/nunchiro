"""A live nunchiro core whose gh, glab, claude and ssh are the host's real ones, for p01 `--real` (p01_real.py).

The core starts on a new NUNCHIRO_HOME and a new HOME under /tmp. Its PATH holds one wrapper per real tool found on the
host. A wrapper checks the argument vector against a read-only list, runs the real tool with the host's HOME and PATH
(so the tool finds its own sign-in), passes stdin, stdout, stderr and the exit code through, and appends one receipt to
a log: tool, scrubbed argv, exit code, and the size and shape of stdout. No environment variable, header value or
output text is logged. gh and glab writes are refused unless a write repository is named, the command names exactly it
first (-R, --repo or a link into it), and no later flag or link can name another one. The wrapper runs this file with
`--wrap`, under `python -I`: keep the module-level imports standard."""
import base64
import fcntl
import json
import os
import re
import shlex
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import uuid
from pathlib import Path

TOOLS = ("gh", "glab", "claude", "ssh")
ORIGIN = "tauri://localhost"  # the app's own window origin (http/mod.rs DEFAULT_ORIGINS)
REFUSED = 126  # not 4: the core reads gh's exit 4 as "not logged in"
SHAPE_CAP = 1 << 20
ARG_CAP = 2000
REDACTED = "[REDACTED]"
# Token shapes gh, glab and claude can print, and bearer headers.
SECRET_PATTERNS = [
    (re.compile(r"Authorization:\s*Bearer\s+\S+", re.IGNORECASE), f"Authorization: {REDACTED}"),
    (re.compile(r"Bearer\s+\S+"), f"Bearer {REDACTED}"),
    (re.compile(r"gh[pousr]_[A-Za-z0-9_]+"), REDACTED),
    (re.compile(r"github_pat_[A-Za-z0-9_]+"), REDACTED),
    (re.compile(r"glpat-[A-Za-z0-9_-]+"), REDACTED),
    (re.compile(r"sk-ant-[A-Za-z0-9_-]+"), REDACTED),
]
URL_USER = re.compile(r"([a-z+]+://)[^/\s@]+@", re.IGNORECASE)
SECRET_FIELD = re.compile(r"^([\w.\[\]-]*(?:token|secret|password)[\w.\[\]-]*=).+", re.IGNORECASE | re.DOTALL)

READS = {
    "gh": {("auth", "status"), ("issue", "list"), ("issue", "view"), ("pr", "list"), ("pr", "view"), ("pr", "diff")},
    "glab": {("auth", "status"), ("issue", "list"), ("issue", "view")},
}
WRITES = {
    "gh": {("pr", v) for v in ("create", "close", "comment", "edit", "merge", "ready", "reopen", "review")}
          | {("issue", v) for v in ("create", "close", "comment", "edit", "reopen")},
    "glab": {(n, v) for n in ("mr", "issue") for v in ("create", "close", "note", "update", "reopen")}
            | {("mr", "merge")},
}
HOSTS = {"gh": "github.com", "glab": "gitlab.com"}
# The flags a write may carry after its target. A flag outside this list is refused, because gh and glab also have flags
# that name a second repository or project (--target-project, --project, glab's -H), and new ones can appear.
WRITE_FLAGS = {
    "gh": set("--title -t --body -b --comment -c --reason -r --base -B --head -H --draft -d --label -l --assignee -a "
              "--add-label --remove-label --add-assignee --remove-assignee --reviewer --add-reviewer --remove-reviewer "
              "--milestone -m --squash -s --merge --rebase --match-head-commit --approve --request-changes --fill "
              "--yes".split()),
    "glab": set("--title -t --description -d --message -m --label -l --assignee -a --reviewer --draft --yes -y "
                "--target-branch -b --source-branch -s --unlabel -u --squash --milestone".split()),
}
LINK = re.compile(r"\s*[a-z][a-z0-9+.-]*://", re.IGNORECASE)
ENV_PREFIX = {"gh": "GH", "glab": "GITLAB"}
# The caller's variables that pick a host, repository or group for gh or glab.
TARGET_ENV = ("GH_HOST", "GH_REPO", "GITLAB_HOST", "GL_HOST", "GITLAB_URI", "GITLAB_API_HOST", "GITLAB_REPO",
              "GITLAB_GROUP")
# The flags of Write with AI's run (text_gen.rs `argv`), each with whether a value follows. Any other flag is refused:
# an interactive start, or a run with tools, could change files or repositories.
CLAUDE_FLAGS = {"-p": False, "--model": True, "--tools": True, "--strict-mcp-config": False, "--permission-mode": True,
                "--no-session-persistence": False, "--setting-sources": True, "--output-format": True}
CLAUDE_FIXED = {"--tools": "", "--permission-mode": "manual", "--setting-sources": "project"}
API_VALUE_FLAGS = {"-X": "method", "--method": "method", "-f": "field", "--raw-field": "field", "-F": "field",
                   "--field": "field", "-H": "other", "--header": "other", "-q": "other", "--jq": "other",
                   "--hostname": "host"}
# What the core never inherits from the caller: a Nunchiro session's own variables and agent session variables.
SCRUB = re.compile(r"^(NUNCHIRO_|HERDR_|CLAUDE|CODEX_|AI_AGENT|AGENT_BACKEND|ANTHROPIC_)")
CHECKS_FIELDS = "url,headRefOid,statusCheckRollup"  # schedule/github.rs: the read of a checks_failed trigger
TRIGGER = "p01-bt7"


def redact(text):
    """`text` with every token and bearer header replaced by [REDACTED]."""
    text = text if isinstance(text, str) else str(text)
    for pattern, replacement in SECRET_PATTERNS:
        text = pattern.sub(replacement, text)
    return text


# --- the wrapper's policy ---

def _bundled(args):
    """A short flag with more text in it (`-dRowner/name`) can hide a flag, so only `-R...` may be one."""
    return any(a.startswith("-") and not a.startswith(("--", "-R")) and len(a) > 2 for a in args)


def _names(tool, value, write_repo):
    """Whether `value` is `write_repo`, or a link to it or to one of its pull requests or issues."""
    host = re.escape(HOSTS[tool])
    link = rf"(?i:https://{host})/{re.escape(write_repo)}(?:(?:/-)?/(?:pull|issues|merge_requests)/\d+)?"
    return value == write_repo or re.fullmatch(link, value) is not None


def _write_refusal(tool, args, write_repo, stdin_body=False):
    """The target must come first, where it cannot be the value of another flag such as -m or --body."""
    if args[:1] in (["-R"], ["--repo"]):
        target, after = "".join(args[1:2]), args[2:]
    elif args and args[0].startswith("--repo="):
        target, after = args[0][len("--repo="):], args[1:]
    elif args and LINK.match(args[0]):
        target, after = args[0], args[1:]
    else:
        return f"the first argument must be -R {write_repo}, --repo {write_repo} or a link into it"
    if not _names(tool, target, write_repo):
        return f"does not target exactly {write_repo}"
    words = iter(after)
    for a in words:
        long = a.startswith("--")
        name, eq, value = a.partition("=") if long else (a, "", "")
        if stdin_body and name == "--body-file":  # a path here would publish a local file as the body
            if (value if eq else next(words, "")) != "-":
                return "--body-file may only be - (stdin)"
            continue
        if a.startswith("-") and a != "--" and name not in WRITE_FLAGS[tool]:
            return f"{name if long else a[:2]} is not allowed in a write"
        word = value if eq else a
        if LINK.match(word) and not _names(tool, word, write_repo):
            return f"a link leaves {write_repo}"
    return None


def _api_refusal(args, write_repo):
    seen, endpoints, i = [], [], 0
    while i < len(args):
        a = args[i]
        flag, eq, value = a.partition("=") if a.startswith("--") else (a[:2], a[2:], a[2:])
        if not a.startswith("-"):
            endpoints.append(a)
        elif flag not in API_VALUE_FLAGS:
            return f"gh api {flag} is not allowed"
        else:
            if not eq:
                value, i = (args[i + 1] if i + 1 < len(args) else ""), i + 1
            seen.append((API_VALUE_FLAGS[flag], value))
        i += 1
    if not write_repo:
        return "gh api is not allowed without --write-repo"
    if any(kind == "host" and v != HOSTS["gh"] for kind, v in seen):
        return "gh api on another host"
    if any(kind == "field" and v.partition("=")[2].startswith("@") for kind, v in seen):
        return "gh api may not read a file into a field"
    path = endpoints[0].split("#")[0].split("?")[0].removeprefix("/") if len(endpoints) == 1 else ""
    root = f"repos/{write_repo}"
    # An encoded path is refused, not decoded: a server may decode it once or twice, so decoding here proves nothing.
    odd = "%" in path or "\\" in path or {"", ".", ".."} & set(path.split("/"))
    if odd or not (path == root or path.startswith(root + "/")):
        return f"gh api may only touch {root}"
    return None


def _claude_refusal(args):
    if args in (["--version"], ["auth", "status"], ["auth", "status", "--json"]):
        return None
    if args[:1] != ["-p"]:
        return "claude may only run in print mode with no tools"
    seen, i = {}, 0
    while i < len(args):
        flag = args[i]
        if flag not in CLAUDE_FLAGS:
            return f"claude {flag.split('=')[0] if flag.startswith('-') else 'argument'} is not allowed"
        if flag in seen:  # claude may take either occurrence, so a later harmless one proves nothing
            return f"claude {flag} may be given only once"
        if CLAUDE_FLAGS[flag]:
            seen[flag], i = (args[i + 1] if i + 1 < len(args) else None), i + 1
            if (seen[flag] or "").startswith("-"):
                return f"claude {flag} may not take a flag as its value"
        else:
            seen[flag] = True
        i += 1
    missing = [f for f in ("--tools", "--strict-mcp-config", "--no-session-persistence") if f not in seen]
    wrong = [f for f, want in CLAUDE_FIXED.items() if f in seen and seen[f] != want]
    return f"claude -p without the no-tools flags: {', '.join(missing + wrong)}" if missing or wrong else None


def refusal(tool, args, write_repo=None):
    """Why the wrapper does not run `tool` with `args`, or None."""
    args = list(args)
    if tool == "ssh":
        return None  # the transport of the core's remote requests; it names no repository
    if tool == "claude":
        return _claude_refusal(args)
    if tool not in READS:
        return f"{tool} has no policy here"
    if args == ["--version"]:
        return None
    if tool == "gh" and args[:1] == ["api"]:
        return _api_refusal(args[1:], write_repo)
    pair, rest = tuple(args[:2]), args[2:]
    if _bundled(rest):
        return f"{tool}: bundled short flags are not allowed"
    if pair in READS[tool]:
        if any(a.startswith(("--body-file", "-F")) for a in rest):  # no read sends a body, so none may name a file
            return f"{tool}: --body-file and -F are not allowed in a read"
        flags = {"--show-token", "--web", "-w"} | ({"-t"} if pair == ("auth", "status") else set())
        bad = next((a for a in rest if a.split("=")[0] in flags), None)
        return f"{tool} {bad} shows a token or opens a browser" if bad else None
    if not write_repo or pair not in WRITES[tool]:
        return f"not a read-only {tool} command"
    why = _write_refusal(tool, rest, write_repo, (tool, pair) == ("gh", ("pr", "create")))  # how the core sends it
    return f"{tool} {' '.join(pair)}: {why}" if why else None


# --- the wrapper and its receipts ---

def sanitize(tool, args, refused=False, home=None):
    """The argv as a receipt keeps it: no header value, token, URL password or home folder."""
    if refused and tool == "claude":  # an interactive start carries settings and ids; its flag names say enough
        return [a.split("=")[0] for a in args if a.startswith("-")]
    out, hide = [], False
    for a in args:
        if hide:
            out.append(REDACTED)
            hide = False
            continue
        if a in ("-H", "--header"):
            hide = True
        elif a.startswith("--header="):
            a = "--header=" + REDACTED
        elif a.startswith("-H") and len(a) > 2:
            a = "-H" + REDACTED
        a = SECRET_FIELD.sub(rf"\1{REDACTED}", URL_USER.sub(rf"\1{REDACTED}@", redact(a)))
        out.append((a.replace(home, "~") if home and home != "/" else a)[:ARG_CAP])
    return out


def shape(data):
    """What stdout looked like, without its text."""
    if not data.strip():
        return "empty"
    try:
        value = json.loads(data)
    except ValueError:
        return "text"
    if isinstance(value, list):
        return f"json-array({len(value)})"
    return "json-object" if isinstance(value, dict) else "text"


def _append(log, record):
    with open(log, "a", encoding="utf-8") as f:
        fcntl.flock(f.fileno(), fcntl.LOCK_EX)
        try:
            f.write(json.dumps(record) + "\n")
            f.flush()
        finally:
            fcntl.flock(f.fileno(), fcntl.LOCK_UN)


def invocations(log):
    """The receipts in `log`, in start order. A call that never reported an exit (killed, or still up) has rc None."""
    calls = {}
    try:
        lines = Path(log).read_text(encoding="utf-8").splitlines()
    except FileNotFoundError:
        return []
    for line in lines:
        record = json.loads(line)
        call = calls.setdefault(record.pop("id"), {"tool": None, "argv": [], "refused": False, "rc": None,
                                                   "stdout_bytes": None, "shape": None})
        record.pop("event")
        call.update(record)
    return list(calls.values())


def wrap(config, tool, args):
    """One wrapped call, in the wrapper's own process; the exit code to leave with."""
    cfg = json.loads(Path(config).read_text())
    write_repo = cfg["write_repo"]
    why = refusal(tool, args, write_repo)
    call, log = uuid.uuid4().hex, cfg["log"]

    def done(rc, size=0, seen="empty"):
        _append(log, {"id": call, "event": "exit", "rc": rc, "stdout_bytes": size, "shape": seen})

    _append(log, {"id": call, "event": "start", "tool": tool, "refused": bool(why),
                  "argv": sanitize(tool, args, bool(why), cfg["home"])})
    if why:
        print(f"p01 pass-through: refused: {why}", file=sys.stderr)
        done(REFUSED)
        return REFUSED
    env = {**os.environ, "HOME": cfg["home"], "PATH": cfg["path"]}
    for name, value in cfg["restore"].items():
        # a folder the rig gave the core is swapped back for the host's own (or none)
        if env.get(name) is None or env[name].startswith(cfg["root"] + os.sep):
            env.pop(name, None)
            if value:
                env[name] = value
    for name in TARGET_ENV:
        env.pop(name, None)
    if write_repo and tool in WRITES and (tuple(args[:2]) in WRITES[tool] or args[:1] == ["api"]):
        # what the tool would otherwise take from its settings or the folder it runs in
        env[f"{ENV_PREFIX[tool]}_HOST"] = HOSTS[tool]
        env[f"{ENV_PREFIX[tool]}_REPO"] = write_repo
    try:
        child = subprocess.Popen([cfg["tools"][tool], *args], env=env, stdout=subprocess.PIPE)
    except OSError as e:
        print(f"p01 pass-through: {tool} did not start: {e.strerror}", file=sys.stderr)
        done(127)
        return 127
    def forward_signal(number, _frame):
        try:
            child.send_signal(number)
        except ProcessLookupError:
            pass

    for sig in (signal.SIGTERM, signal.SIGINT, signal.SIGHUP):
        signal.signal(sig, forward_signal)
    head, size = bytearray(), 0
    while chunk := os.read(child.stdout.fileno(), 65536):  # as it comes: the ssh channel is a live stream
        size += len(chunk)
        if len(head) < SHAPE_CAP:
            head += chunk
        try:
            view = memoryview(chunk)
            while view:
                view = view[os.write(1, view):]
        except BrokenPipeError:
            break
    child.stdout.close()
    rc = child.wait()
    rc = rc if rc >= 0 else 128 - rc
    done(rc, size, shape(bytes(head)))
    return rc


def host_tools(which=shutil.which):
    """{tool: path} of the real tools this host has."""
    found = {name: which(name) for name in TOOLS}
    return {name: path for name, path in found.items() if path}


def make_wrappers(root, log, tools, host_env, write_repo=None):
    """Writes `root`/bin/<tool> for each of `tools` and their config; the bin folder. The config holds paths only."""
    root = Path(root)
    bin_dir, config = root / "bin", root / "wrap.json"
    bin_dir.mkdir(parents=True, exist_ok=True)
    config.write_text(json.dumps({
        "log": str(log), "root": str(root), "write_repo": write_repo, "tools": tools,
        "home": host_env.get("HOME", ""), "path": host_env.get("PATH", os.defpath),
        "restore": {k: host_env.get(k) for k in ("CLAUDE_CONFIG_DIR", "CODEX_HOME", "XDG_CONFIG_HOME")}}))
    for name in tools:
        shim = bin_dir / name
        command = shlex.join([sys.executable, "-I", "-B", str(Path(__file__).resolve()), "--wrap", str(config), name])
        shim.write_text(f'#!/bin/sh\nexec {command} "$@"\n')
        shim.chmod(0o700)
    return bin_dir


def core_env(root, bin_dir, nunchiro, host_env):
    """The core's environment: its own homes under `root`, the wrappers first on a short PATH."""
    root = Path(root)
    env = {k: v for k, v in host_env.items() if not SCRUB.match(k)}
    env.update({"TERM": "xterm-256color", "SHELL": "/bin/sh", "PATH": f"{bin_dir}:/usr/bin:/bin",
                "HOME": str(root / "user"), "NUNCHIRO_HOME": str(root / "home"),
                "CLAUDE_CONFIG_DIR": str(root / "claude-data"), "CODEX_HOME": str(root / "codex"),
                "NUNCHIRO_BIN": str(nunchiro), "NUNCHIRO_LOGIN_PATH": "off", "NUNCHIRO_KEYCHAIN": "",
                "NUNCHIRO_SHELL_SIZE_WAIT_MS": "0", "NUNCHIRO_TEST_OPENER": "record"})
    return env


# --- the window's socket and a running core ---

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

    def __init__(self, port, token, origin, host=None, timeout=60):
        self.s = socket.create_connection(("127.0.0.1", port), timeout=timeout)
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


def wait(pred, secs=20, pause=0.2):
    until = time.time() + secs
    while True:
        v = pred()
        if v:
            return v
        if time.time() >= until:
            return None
        time.sleep(pause)


def git(cwd, *args):
    return subprocess.run(["git", "-C", str(cwd), "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                           "-c", "gc.auto=0", *args], capture_output=True, text=True, check=True).stdout.strip()


class CoreProcess:
    """The plumbing of a `nunchiro serve` this process started. A subclass sets bin, dir, home and env, then start()."""
    ws = None
    timeout = 60  # seconds one window request may take

    def start(self):
        self.log = open(self.dir / "core.log", "wb")
        try:
            self.proc = subprocess.Popen([self.bin, "serve"], env=self.env, stdin=subprocess.DEVNULL,
                                         stdout=subprocess.DEVNULL, stderr=self.log)
        except OSError:
            self.log.close()
            raise
        until = time.time() + 30
        while True:
            try:
                self.call({"op": "snapshot"})
                return
            except (OSError, ValueError):
                if time.time() > until or self.proc.poll() is not None:
                    self.proc.kill()
                    self.proc.wait()
                    self.log.close()
                    raise RuntimeError(f"core did not start; log {self.dir / 'core.log'}")
                time.sleep(0.1)

    def run(self, *args, stdin=""):
        return subprocess.run([self.bin, *args], env=self.env, input=stdin, capture_output=True, text=True, timeout=60)

    def ok(self, *args):
        r = self.run(*args)
        if r.returncode:
            raise RuntimeError(f"nunchiro {' '.join(args)}: {(r.stderr or r.stdout).strip()}")
        return r.stdout

    def call(self, request):
        token = (self.home / "core.token").read_text().strip()
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(60)
            s.connect(str(self.home / "core.sock"))
            s.sendall((json.dumps({"token": token, "request": request}) + "\n").encode())
            return json.loads(s.makefile(encoding="utf-8").readline())

    def window(self, request, key="request"):
        """One request as the app's window sends it, on the window socket."""
        if self.ws is None:
            auth = ok(self.call({"op": "window_auth"}))
            self.ws = Ws(auth["port"], auth["token"], ORIGIN, timeout=self.timeout)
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


class Drivers:
    """The core operations p01 drives, each the window's own request or the owner's CLI, so the core builds the tool's
    argument vector and parses its answer. Needs window(), ok() and a `user` folder."""

    def ask(self, request):
        return ok(self.window(request))

    def live_on(self):
        self.ask({"op": "pr_live_set", "on": True})  # the PR view's opt-in (Settings)

    def pin(self, url):
        """Watches a pull request: its repository becomes one the PR and issue lists read."""
        self.ask({"op": "pr_watch", "url": url, "on": True})

    def pr_list(self):
        return self.ask({"op": "pr_list"})

    def pr_view(self, url):
        return self.ask({"op": "pr_view", "url": url})["view"]

    def issues_list(self):
        return self.ask({"op": "pr_list", "issues": True})

    def issue_view(self, url):
        return self.ask({"op": "pr_view", "url": url})["issue"]

    def text_gen(self, session):
        """Write with AI for the commit form."""
        return self.ask({"op": "pr_write", "session": session, "commit": True})

    def project(self, name, origin=None):
        """A new git project in the core's user folder with one commit and one uncommitted change."""
        path = Path(self.user) / name
        path.mkdir()
        git(path, "init", "-q", "-b", "main")
        (path / "lex.rs").write_text("fn a() {}\n")
        git(path, "add", "-A")
        git(path, "commit", "-q", "-m", "init")
        if origin:
            git(path, "remote", "add", "origin", origin)
        (path / "lex.rs").write_text("fn a() { b() }\n")
        return path

    def session(self, project, kind, label):
        """A session's id. A claude one only records the folder: the wrapper refuses its interactive start."""
        command = ["--", "/bin/cat"] if kind == "shell" else []
        out = self.ok("session", "start", "--kind", kind, "--project", str(project), "--label", label, *command)
        return json.loads(out)["session"]["id"]

    def watch_failing_checks(self, repo, project):
        """BT7: a GitHub trigger on failing checks. Without --auto a fire raises a card and starts no agent."""
        self.ok("trigger", "add", TRIGGER, "--on", "github", "--repo", repo, "--event", "checks_failed",
                "--any-author", "--kind", "claude", "--project", str(project), "--task", "Look at the failing checks.")

    def trigger_last(self):
        """The reason of the BT7 trigger's last fire, or ""."""
        listed = json.loads(self.ok("trigger", "list", "--json"))
        listed = listed.get("triggers", []) if isinstance(listed, dict) else listed
        last = next((t.get("last") for t in listed if t.get("name") == TRIGGER), None)
        return str((last or {}).get("reason") or "")


class RealCore(Drivers, CoreProcess):
    """A started core on its own homes whose tools are the wrapped real ones."""

    def __init__(self, bin_, name, settings=None, env=None, write_repo=None, which=shutil.which):
        self.bin = str(Path(bin_).resolve())
        self.dir = Path(tempfile.mkdtemp(prefix=f"p01{name}-", dir="/tmp")).resolve()  # short: core.sock path limit
        self.home, self.user = self.dir / "home", self.dir / "user"
        self.user.mkdir()
        self.home.mkdir(mode=0o700)
        self.receipt_log = self.dir / "invocations.jsonl"
        bin_dir = make_wrappers(self.dir, self.receipt_log, host_tools(which), os.environ, write_repo)
        base = {"worktrees_dir": str(self.dir / "wt"), "triggers_poll_secs": 15}
        (self.home / "settings.json").write_text(json.dumps({**base, **(settings or {})}))
        self.env = {**core_env(self.dir, bin_dir, self.bin, os.environ), **(env or {})}
        try:
            self.start()
        except OSError:  # the binary cannot run: there is no core log to keep
            shutil.rmtree(self.dir, ignore_errors=True)
            raise

    def receipts(self, since=0):
        return invocations(self.receipt_log)[since:]


if __name__ == "__main__":
    if len(sys.argv) < 4 or sys.argv[1] != "--wrap":
        sys.exit("real_core.py is used by p01_integrations.py --real")
    sys.exit(wrap(sys.argv[2], sys.argv[3], sys.argv[4:]))
