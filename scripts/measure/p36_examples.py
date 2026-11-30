"""Scorecard p36 (Extensibility for others): XO1-XO5 shown on a core of this run, on its own fresh NUNCHIRO_HOME.
Usage: p36_examples.py [--nunchiro BIN] | --self-test

Starts `nunchiro serve` on a new home under /tmp (never ~/.nunchiro), with the fake `claude` of
crates/nunchiro/tests/fixtures/agent-cli on its PATH, so no real model is called. Then:
  XO1  the sample plugin docs/api/examples/plugins/quiet-hours is copied in, approved and turned on; its command runs,
       and with its quiet time set to all day its check refuses a trigger's agent start.
  XO2  `plugin new` makes a starter and `plugin check` passes on it.
  XO3  `plugin catalog` lists plugins/catalog.json and `plugin install` writes one entry (reads GitHub: the one
       network step).
  XO4  a GitHub-signed fake `check_suite` event is posted to the core's loopback webhook; a Claude session starts.
  XO5  docs/api/examples/agents.py runs against the core, and every session of a raw `agent_list` answer has the
       fields docs/api/nunchiro-api.schema.json says a Session has, and no others.
Prints `XO<n> yes|no <evidence>` per check; exits 1 when a check could not run. Stops only the core it started."""
import argparse, hashlib, hmac, json, os, shutil, socket, subprocess, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(ROOT / "scripts/scenario"))
from lib import clean_env  # noqa: E402

SAMPLE = ROOT / "docs/api/examples/plugins/quiet-hours"
SCHEMA = ROOT / "docs/api/nunchiro-api.schema.json"
FAKE_AGENTS = ROOT / "crates/nunchiro/tests/fixtures/agent-cli"
SECRET = "p36-example-shared-secret"
EVENT = {"action": "completed", "check_suite": {"conclusion": "failure", "head_sha": "0" * 40},
         "pull_request": {"html_url": "https://github.com/example/app/pull/1"}}


def hub_signature(secret, body):
    """GitHub's X-Hub-Signature-256 over the raw body."""
    return "sha256=" + hmac.new(secret.encode(), body, hashlib.sha256).hexdigest()


def check_parts(text):
    """`plugin check` output: {part: ok?} from its `ok|failed<TAB><part><TAB>...` lines."""
    parts = {}
    for line in text.splitlines():
        f = line.split("\t")
        if len(f) >= 2 and f[0] in ("ok", "failed"):
            parts[f[1]] = f[0] == "ok"
    return parts


def session_fields(sessions, schema):
    """What a raw answer's sessions break of the schema's Session: (missing required, unknown), sorted."""
    s = schema["$defs"]["Session"]
    known, required = set(s.get("properties", {})), set(s.get("required", []))
    have = set().union(*(set(x) for x in sessions)) if sessions else set()
    missing = set().union(*(required - set(x) for x in sessions)) if sessions else set()
    return sorted(missing), sorted(have - known)


def line(n, ok, evidence):
    return f"XO{n} {'yes' if ok else 'no'} {' '.join(str(evidence).split())}"


class Core:
    def __init__(self, bin_):
        self.bin = bin_
        self.dir = Path(tempfile.mkdtemp(prefix="p36-", dir="/tmp")).resolve()  # short: core.sock has a path limit
        self.home, self.user = self.dir / "home", self.dir / "user"
        self.project = self.user / "app"
        self.project.mkdir(parents=True)
        self.home.mkdir(mode=0o700)
        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            self.port = s.getsockname()[1]
        (self.home / "settings.json").write_text(json.dumps({"script_widgets": True, "triggers_port": self.port}))
        self.env = clean_env({"NUNCHIRO_HOME": str(self.home), "HOME": str(self.user),
                              "PATH": f"{FAKE_AGENTS}:/usr/bin:/bin"})
        self.env.pop("NUNCHIRO_TOKEN", None)
        self.log = open(self.dir / "core.log", "wb")
        self.proc = subprocess.Popen([self.bin, "serve"], env=self.env, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=self.log)
        until = time.time() + 20
        while True:
            try:
                self.call({"op": "snapshot"})
                break
            except (OSError, ValueError):
                if time.time() > until or self.proc.poll() is not None:
                    raise RuntimeError(f"core did not start; log {self.dir / 'core.log'}")
                time.sleep(0.1)

    def run(self, *args, stdin=""):
        return subprocess.run([self.bin, *args], env=self.env, input=stdin, capture_output=True, text=True, timeout=60)

    def ok(self, *args, stdin=""):
        r = self.run(*args, stdin=stdin)
        if r.returncode:
            raise RuntimeError(f"nunchiro {' '.join(args)}: {(r.stderr or r.stdout).strip()}")
        return r.stdout

    def call(self, request):
        token = (self.home / "core.token").read_text()
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(15)
            s.connect(str(self.home / "core.sock"))
            s.sendall((json.dumps({"token": token, "request": request}) + "\n").encode())
            return json.loads(s.makefile(encoding="utf-8").readline())

    def claude_sessions(self):
        return [s for s in self.call({"op": "snapshot"})["Ok"]["sessions"] if s["kind"] == "claude"]

    def post(self, name, headers, body):
        with socket.create_connection(("127.0.0.1", self.port), timeout=15) as s:
            head = f"POST /hooks/{name} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {len(body)}\r\n"
            s.sendall((head + "".join(f"{k}: {v}\r\n" for k, v in headers.items()) + "\r\n").encode() + body)
            return s.makefile("rb").readline().decode().strip()

    def stop(self):
        try:
            self.run("serve", "stop", "--yes")
            self.proc.wait(timeout=15)
        except Exception:
            self.proc.kill()  # only the core this run started
        self.log.close()


def wait(pred, secs=30):
    until = time.time() + secs
    while time.time() < until:
        v = pred()
        if v:
            return v
        time.sleep(0.2)
    return None


def xo4(c):
    c.ok("trigger", "add", "ci", "--on", "webhook", "--provider", "github", "--kind", "claude", "--project",
         str(c.project), "--task", "Find why the checks failed and fix it.", "--auto", stdin=SECRET + "\n")
    if not wait(lambda: _open(c.port)):
        return False, "the webhook port never opened"
    body = json.dumps(EVENT).encode()
    if "401" not in c.post("ci", {"X-Hub-Signature-256": hub_signature("wrong-secret-0000000", body)}, body):
        return False, "a wrongly signed event was not refused"
    answer = c.post("ci", {"X-GitHub-Event": "check_suite", "X-Hub-Signature-256": hub_signature(SECRET, body)}, body)
    started = wait(lambda: [s for s in c.claude_sessions() if (s.get("send_log") or [{}])[0].get("content")])
    if not started:
        return False, f"webhook answered {answer!r}; no Claude session started"
    first = started[0]["send_log"][0]["content"]
    return "check_suite" in first, (f"signed check_suite POST -> {answer}; wrong signature -> 401; Claude session "
                                    f"{started[0]['id']} started with the task and the event as data")


def _open(port):
    try:
        socket.create_connection(("127.0.0.1", port), timeout=1).close()
        return True
    except OSError:
        return False


def xo2(c):
    made = c.ok("plugin", "new", "hello").strip()
    r = c.run("plugin", "check", "hello")
    parts = check_parts(r.stdout)
    ok = r.returncode == 0 and parts and all(parts.values())
    return ok, f"`plugin new hello` ({made.split(':')[0]}); `plugin check hello` exit {r.returncode}, parts {parts}"


def xo1(c):
    shutil.copytree(SAMPLE, c.home / "plugins/quiet-hours")
    c.ok("plugin", "allow", "quiet-hours")
    c.ok("plugin", "on", "quiet-hours")
    row = [p for p in json.loads(c.ok("plugin", "list", "--json")) if p.get("id") == "quiet-hours"]
    out = c.ok("plugin", "run", "quiet-hours", "status").strip()
    for key in ("start", "end"):  # quiet all day: start = end
        r = c.call({"op": "plugin", "action": {"do": "setting", "id": "quiet-hours", "key": key, "value": "00:00"}})
        if "Err" in r:
            return False, f"setting {key}: {r['Err']}"
    c.ok("trigger", "add", "nightly", "--on", "cli", "--kind", "claude", "--project", str(c.project),
         "--task", "Tidy the notes.", "--auto")
    before = len(c.claude_sessions())
    fire = c.run("trigger", "fire", "nightly", "--data", "-", stdin='{"subject": "nightly-1"}')
    last = wait(lambda: next((json.dumps(t) for t in json.loads(c.ok("trigger", "list", "--json"))
                              if t.get("name") == "nightly" and "Quiet hours" in json.dumps(t)), None), 15)
    refused = bool(last) and len(c.claude_sessions()) == before
    return bool(row) and bool(out) and refused, (
        f"quiet-hours {'on, ' + row[0].get('state', '?') if row else 'not listed'}; command `status` printed "
        f"{out!r}; its check refused a trigger start: {(fire.stdout + fire.stderr).strip() or (last or 'no refusal')}")


def xo5(c):
    r = subprocess.run([sys.executable, "-I", str(ROOT / "docs/api/examples/agents.py")], env=c.env,
                       capture_output=True, text=True, timeout=30)
    raw = c.call({"op": "agent_list"})
    sessions = (raw.get("Ok") or {}).get("sessions")
    if r.returncode or sessions is None:
        return False, f"agents.py exit {r.returncode}: {(r.stderr or r.stdout).strip()}; agent_list {str(raw)[:200]}"
    missing, unknown = session_fields(sessions, json.loads(SCHEMA.read_text()))
    rows = len(r.stdout.strip().splitlines())
    return not missing and not unknown, (f"agents.py listed {rows} agents; {len(sessions)} sessions checked against "
                                         f"$defs.Session: missing {missing or 'none'}, not in schema {unknown or 'none'}")


def xo3(c):
    r = c.run("plugin", "catalog", "--json")
    if r.returncode:
        return False, f"`plugin catalog`: {(r.stderr or r.stdout).strip()}"
    listed = [e["id"] for e in json.loads(r.stdout)]
    want = json.loads((ROOT / "plugins/catalog.json").read_text())["plugins"][0]
    i = c.run("plugin", "install", want["id"])
    folder = c.home / "plugins" / want["id"]
    same = all((folder / f["path"]).is_file() and
               hashlib.sha256((folder / f["path"]).read_bytes()).hexdigest() == f["sha256"] for f in want["files"])
    return i.returncode == 0 and same, (f"catalogue lists {listed}; `plugin install {want['id']}` exit {i.returncode} "
                                        f"({(i.stdout + i.stderr).strip().split(';')[0]}); {len(want['files'])} files match "
                                        f"their SHA-256: {same}")


def self_test():
    sig = hub_signature("It's a Secret to Everybody", b"Hello, World!")
    assert sig == "sha256=757107ea0eb2509fc211221cce984b8a37570b6d7586c22c46f4379c8b043e17", sig  # GitHub's docs example
    out = "ok\tnow\tprinted 2 lines\nfailed\tstatus\texit 1\nnot a part line\n"
    assert check_parts(out) == {"now": True, "status": False}
    schema = {"$defs": {"Session": {"properties": {"id": {}, "kind": {}, "label": {}}, "required": ["id", "kind"]}}}
    assert session_fields([{"id": 1, "kind": "x"}], schema) == ([], [])
    assert session_fields([{"id": 1, "extra": 2}], schema) == (["kind"], ["extra"])
    assert session_fields([], schema) == ([], [])
    assert line(4, True, "a\n b") == "XO4 yes a b" and line(2, False, "x").startswith("XO2 no")
    print("p36_examples.py self-test ok")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--nunchiro", default=str(ROOT / "target/debug/nunchiro"))
    ap.add_argument("--self-test", action="store_true", help="the parsing only; no core")
    a = ap.parse_args()
    if a.self_test:
        return self_test()
    if not Path(a.nunchiro).is_file():
        subprocess.run(["cargo", "build", "-j", "2", "-p", "nunchiro"], cwd=ROOT, check=True)
    c = Core(a.nunchiro)
    c.ok("agent", "start", "here", "--kind", "shell", "--project", str(c.project), "--", "/bin/sh", "-c", "exec cat")
    could_not, out = False, {}
    try:
        # XO4 first (its session is the one a later check sees), XO1's check refusing after it, XO3's network last.
        for n, check in ((4, xo4), (2, xo2), (1, xo1), (5, xo5), (3, xo3)):
            try:
                out[n] = line(n, *check(c))
            except Exception as e:  # noqa: BLE001 - a check that could not run is a no with its reason
                out[n], could_not = line(n, False, f"could not run: {e}"), True
    finally:
        c.stop()
    print("\n".join(out[n] for n in sorted(out)))
    print(f"home {c.home} (core log {c.dir / 'core.log'})")
    return 1 if could_not else 0


if __name__ == "__main__":
    sys.exit(main())
