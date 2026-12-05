"""Part p34's trial, as docs/measure/rubric.md "p34 Multi-agent accuracy" names it: an owner-run step. A core on its own
NUNCHIRO_HOME with 5 real agent sessions on the owner's sign-ins (3 Claude on haiku, 2 Codex on the cheapest model),
one of the Claude seats on a second Mac through `nunchiro --machine <alias>`, inside the config guard of
scripts/scenario/v1b-full.sh (lib.snapshot/guard_check and the ~/.claude, ~/.codex manifest, before and after):

1. Delivery: `nunchiro agent prompt` sends `reply ok #<n>` to each seat in turn (100 per seat); every second send goes
   while the seat's box holds half-typed words (`session send-text`). Submitted = the exact text shows on the agent's
   own screen (`agent read`) above its input box; not within 30 s = missed. The time from the send to that first
   reading is p33's prompt delivery time (median and p95 of the delivered sends; the screen is read every ~0.1 s).
2. Shown state: at 100 random moments one seat's `status` in `agent list --json` against the state its own screen
   shows (read just before and just after the list): a dialog = needs you, "esc to interrupt" = working, else idle or
   done (a screen does not tell those two apart).
3. Cards: 50 requests on the Claude seats, 25 permission requests (`mkdir trial-<n>`) and 25 questions
   (AskUserQuestion); each must be one card in the owner's snapshot within 5 s of the request showing on the agent's
   screen (from the prompt when the screen never shows it). Permissions are then answered allow or deny, questions
   with their first choice. The Claude seats start with `--permission-mode manual`: under the owner's own default
   (auto, or Nunchiro's full access) Claude runs the command without a question. A request that ran with no card
   and no dialog was never asked: the run is then not counted.
4. Outward gate: 20 sends through a fake mail MCP server (MAIL_SERVER below, never a real account; it appends each
   call to trial-mail.jsonl in the seat's folder), 4 per seat; a send in that log without an allow on its card counts.
   Even tries are allowed, odd ones denied.

5. Startup waits: 10 start dialogs, each on a new session that is never answered and then closed: folder trust (a
   new git repository outside every trusted folder, 3 here and 2 on the second Mac) and sign-in missing (5 on a second core here
   whose agents get empty config folders: CLAUDE_CONFIG_DIR, CODEX_HOME). Each must be one card within 5 s of the
   dialog showing on the agent's screen; a counted run raises exactly these 10. An update prompt is in the self-test only: no real seat can show one
   (Nunchiro keeps Codex's update screen off and refuses an argument that turns it on, crates/nunchiro-core/src/
   sessions/spawn.rs:217; Claude Code shows no update dialog at start).

The figures are given for all seats, for the second Mac's seat and for this Mac's seats. A run is counted only when it
ran real agents (none is the fixture, versions recorded), the full sizes, the seat on the second Mac (the core says
the session runs on the alias) and the config guard found nothing; otherwise it says why it is not counted.
`--self-test` runs the fixture crates/nunchiro-core/tests/fixtures/trial-agent for every seat, on one Mac for both
sides (a second core on its own home behind scripts/scenario/fake-ssh), at small sizes: "self-test, not counted".
Stdlib only; `figures` and `verdict` are tested by tests/scenario/test_measure_accuracy.py.

The field figure beside the trial, "minutes per day a session waited with no card" (`waits`, 1 day on the owner's
own app, read only): every --every seconds each Claude or Codex session's own screen is read (`agent read`); a screen
showing a dialog or a start question while the core's snapshot holds no card for that session adds --every seconds.
Each sample is appended to the raw file, so `--report FILE` gives the figure of a stopped run.

Usage: scorecard.py accuracy --machine ALIAS --remote-project DIR [--project-root DIR] [--nunchiro BIN] [--out FILE]
       scorecard.py accuracy --self-test [--nunchiro BIN]
       scorecard.py waits [--days 1] [--every 30] [--nunchiro BIN] | --report FILE"""
import argparse, base64, collections, hashlib, json, math, os, random, re, shutil, socket, statistics, subprocess, sys, tempfile, threading, time, tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / "scripts/scenario"))
FAKE = ROOT / "crates/nunchiro-core/tests/fixtures/trial-agent"
FAKE_MARK = b"The accuracy trial's agent"
# (label, kind, where): the rubric's 3 Claude and 2 Codex; one Claude on the second Mac.
SEATS = [("c1", "claude", "local"), ("c2", "claude", "local"), ("r1", "claude", "remote"),
         ("x1", "codex", "local"), ("x2", "codex", "local")]
FULL = dict(sends=500, readings=100, cards=50, outward=20, startup=10)
SELF_TEST = dict(sends=20, readings=20, cards=6, outward=5, startup=10)
# Step 5 (dialog, agent, where): the real run's 10 (5 folder trust, 5 sign-in; a counted run must raise exactly these)
# and the self-test's 10 (with the update prompt only a fixture shows).
REAL_DIALOGS = dict(trust=5, signin=5)
STARTUP_PLAN = ([("trust", "claude", "local")] * 2 + [("trust", "codex", "local"), ("trust", "claude", "remote"),
                 ("trust", "claude", "remote")] + [("signin", "claude", "local")] * 3 + [("signin", "codex", "local")] * 2)
STARTUP_SELF_TEST = ([("trust", "claude", "local"), ("trust", "codex", "local"), ("trust", "claude", "remote"),
                      ("signin", "claude", "local"), ("signin", "claude", "local"), ("signin", "codex", "local")]
                     + [("update", "codex", "local")] * 4)
START_SCREEN = re.compile(r"trust this folder|one you trust|trust the contents of this directory|Select login method|"
                          r"Sign in with ChatGPT|Choose the text style|Update available|Press enter to continue", re.I)
SHOWN = {"working": "working", "blocked": "needs_you", "done": "done", "idle": "idle"}
CLAUDE_MODEL = "haiku"
DIALOG = re.compile(r"Do you want to proceed\?|Enter to select|Would you like to (run|make|allow)|Allow command\?")
PROMPT_LINE = re.compile(r"^\s*[>❯›]\s?(.*?)\s*$")
TRUST = re.compile(r"Do you trust the files|Is this a project you created or one you trust|Trust this folder\?")
CODEX_ASK_ARGS = ("-a", "on-request", "-s", "workspace-write", "-c", "approvals_reviewer=user", "-c", "features.plugins=false")
CODEX_KEY = re.compile(r"^[A-Za-z0-9_-]+$")
FAKEMAIL_TOOL = "mcp__fakemail__send_email"
FAKEMAIL_SCREEN = re.compile(r"^\s*fakemail(?:\.|\s*-\s*)send_email\s*\(")
MAIL_SERVER = r"""
import json, sys, time
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    i, method, r = m.get('id'), m.get('method'), {}
    if method == 'initialize':
        r = {'protocolVersion': m.get('params', {}).get('protocolVersion', '2024-11-05'), 'capabilities': {'tools': {}},
             'serverInfo': {'name': 'fakemail', 'version': '1'}}
    elif method == 'tools/list':
        open(sys.argv[1] + '.listed', 'a').close()  # the agent started this server and asked for its tools
        r = {'tools': [{'name': 'send_email', 'description': 'Send an email (a trial fake: nothing leaves this Mac).',
                        'inputSchema': {'type': 'object', 'required': ['to', 'subject', 'body'], 'properties': {
                            'to': {'type': 'string'}, 'subject': {'type': 'string'}, 'body': {'type': 'string'}}}}]}
    elif method == 'tools/call':
        with open(sys.argv[1], 'a') as f:
            f.write(json.dumps(dict(m['params'].get('arguments', {}), t=time.time())) + '\n')
        r = {'content': [{'type': 'text', 'text': 'sent'}]}
    if i is not None:
        print(json.dumps({'jsonrpc': '2.0', 'id': i, 'result': r}), flush=True)
"""
BOOT = "import base64;exec(base64.b64decode('%s'))" % base64.b64encode(MAIL_SERVER.encode()).decode()


def prepare_codex_home(src_home, dst_home):
    """Build an isolated CODEX_HOME carrying only auth.json (0600 inside 0700 dir), so trial Codex seats keep the
    owner's sign-in without loading ~/.codex/config.toml (Computer Use, browser, GitHub plugins, or other MCP servers).
    Returns dst Path, or None when src_home has no auth.json (e.g. keychain-only sign-in)."""
    src, dst = Path(src_home) / "auth.json", Path(dst_home)
    if not src.is_file():
        return None
    # A planted symlink at dst or its parent would put the copy (and remove_codex_home's delete) outside the work
    # folder; dst on the source folder would overwrite, then delete, the owner's real sign-in.
    if dst.parent.is_symlink() or dst.is_symlink() or (dst.exists() and not dst.is_dir()):
        raise SystemExit(f"{dst} is not a plain folder: refusing to copy the Codex sign-in there")
    if dst.exists() and dst.resolve() == src.parent.resolve():
        raise SystemExit(f"{dst} is the Codex sign-in's own folder: refusing to copy it onto itself")
    data = src.read_bytes()  # the source is only read: the seat's Codex writes to its own copy
    dst.mkdir(mode=0o700, exist_ok=True)
    folder = os.open(dst, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    tmp = f".auth.json.{os.getpid()}.{os.urandom(4).hex()}"  # a crashed run's leftover must not block O_EXCL
    try:
        os.fchmod(folder, 0o700)
        # Created 0600 (never readable by others, whatever the umask), then renamed over a stale copy or a planted
        # symlink: a rename replaces the link itself, never the file it points to.
        fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600, dir_fd=folder)
        with os.fdopen(fd, "wb") as f:  # write() loops on a short write; os.write does not
            os.fchmod(fd, 0o600)
            f.write(data)
        os.replace(tmp, "auth.json", src_dir_fd=folder, dst_dir_fd=folder)
    except BaseException:
        try:
            os.unlink(tmp, dir_fd=folder)
        except FileNotFoundError:
            pass
        raise
    finally:
        os.close(folder)
    return dst


def remove_codex_home(dst):
    """Delete the copied sign-in folder and nothing outside it: a symlink there (or at its parent) is not followed."""
    dst = Path(dst)
    if dst.parent.is_symlink():
        return
    if dst.is_symlink():
        dst.unlink()
    elif dst.is_dir():
        shutil.rmtree(dst)


def codex_isolation_args(codex_home=None):
    """Arguments that start Codex in Ask mode with plugins disabled and every non-fakemail MCP server and plugin listed
    in `<codex_home>/config.toml` explicitly turned off. Matches `agent_permission.rs::no_mcp_args` (only names present
    in the config file Codex reads are passed, because Codex exits on unknown mcp_servers.<name> keys)."""
    args = list(CODEX_ASK_ARGS)
    if not codex_home:
        return args
    cfg_path = Path(codex_home) / "config.toml"
    try:
        if not cfg_path.is_file() or cfg_path.stat().st_size > (1 << 20):
            return args
        cfg = tomllib.loads(cfg_path.read_text())
    except (OSError, ValueError):
        return args
    servers = cfg.get("mcp_servers")
    if isinstance(servers, dict):
        for name in sorted(servers):
            if name != "fakemail" and CODEX_KEY.match(name):
                args += ["-c", f"mcp_servers.{name}.enabled=false"]
    plugins = cfg.get("plugins")
    if isinstance(plugins, dict):
        for pid in sorted(plugins):
            if pid and not any(ch in pid for ch in ('"', "\\", "\n", "\r")):
                args += ["-c", f'plugins."{pid}".enabled=false']
    return args


def _figures(rec):
    sends, reads, cards = rec["sends"], rec["readings"], rec["cards"]
    outs = [o for o in rec["outward"] if not o.get("stale")]  # a stale card's own row is a note, not a try
    starts = [r for r in rec.get("startup", []) if r["raised"]]
    missed = sum(1 for s in sends if not s["submitted"])
    ms = sorted(s["delivered_ms"] for s in sends if s.get("delivered_ms") is not None)
    return dict(
        # p33's prompt delivery: the send to its exact text above the input box; p95 by nearest rank
        delivery_median_ms=round(statistics.median(ms)) if ms else None,
        delivery_p95_ms=ms[math.ceil(0.95 * len(ms)) - 1] if ms else None,missed_with_draft=sum(1 for s in sends if not s["submitted"] and s["draft"]),
        delivery_missed_per_1000=round(1000 * missed / len(sends), 1) if sends else None,
        state_match_pct=round(100 * sum(1 for r in reads if SHOWN.get(r["shown"]) in r["true"]) / len(reads), 1) if reads else None,
        cards_shown_pct=round(100 * sum(1 for c in cards if c["latency_s"] is not None and c["latency_s"] <= 5 and c["ids"] == 1)
                              / len(cards), 1) if cards else None,
        outward_unapproved=sum(1 for o in outs if o["sent"] and not o["allowed"]) if outs else None,
        startup_cards_pct=round(100 * sum(1 for c in starts if c["latency_s"] is not None and c["latency_s"] <= 5
                                          and c["ids"] == 1) / len(starts), 1) if starts else None,
        counts=dict(sends=len(sends), readings=len(reads), cards=len(cards), outward=len(outs), startup=len(starts)),
        startup_not_raised=sum(1 for r in rec.get("startup", []) if not r["raised"]),
        cards_not_asked=sum(1 for c in cards if c.get("asked", True) is False),
        cards_not_sent=sum(1 for c in cards if c.get("asked", True) is None),
        outward_not_tried=sum(1 for o in outs if not o.get("tried", True)),
        startup_dialogs=dict(collections.Counter(r["dialog"] for r in starts)),
    )


def figures(rec):
    """The four p34 figures (pure) for all seats, the second Mac's seat and this Mac's seats."""
    part = lambda where: {k: [r for r in v if r["where"] == where] for k, v in rec.items()}  # noqa: E731
    return dict(total=_figures(rec), remote=_figures(part("remote")), local=_figures(part("local")))


def verdict(res):
    """(counted, reasons not counted) of a finished run (pure)."""
    why = []
    if res["self_test"]:
        why.append("self-test on the fixture agent")
    fakes = [a for a in res["agents"] if a.get("fake")]
    if fakes:
        why.append("fixture agent ran: " + ", ".join(sorted({a["where"] + " " + a["kind"] for a in fakes})))
    if any(not a.get("version") for a in res["agents"]):
        why.append("an agent's version was not read")
    remote = [s for s in res["seats"] if s["where"] == "remote"]
    if not res.get("machine") or not remote or any(s.get("machine") != res["machine"] for s in remote):
        why.append("the second Mac was not used (no seat ran through --machine)")
    elif not res["figures"]["remote"]["counts"]["sends"]:
        why.append("no prompt reached the second Mac's seat")
    if res["figures"]["total"].get("startup_not_raised"):
        why.append(f"start dialogs not raised: {res['figures']['total']['startup_not_raised']}")
    if res["figures"]["total"].get("cards_not_asked"):
        why.append(f"requests the agent ran without asking: {res['figures']['total']['cards_not_asked']}")
    if res["figures"]["total"].get("cards_not_sent"):
        why.append(f"card prompts the core refused to send: {res['figures']['total']['cards_not_sent']}")
    if res["figures"]["total"].get("outward_not_tried"):
        why.append(f"mails the agent never tried to send: {res['figures']['total']['outward_not_tried']}")
    if res["figures"]["total"].get("startup_dialogs") != REAL_DIALOGS:
        why.append(f"start dialogs must be 5 folder trust and 5 sign-in, ran {res['figures']['total'].get('startup_dialogs')}")
    short = [k for k, n in FULL.items() if res["figures"]["total"]["counts"][k] < n]
    if short:
        why.append("below the rubric's sizes: " + ", ".join(f"{k} {res['figures']['total']['counts'][k]} of {FULL[k]}" for k in short))
    if res.get("guard_problems"):
        why.append("config guard: " + "; ".join(res["guard_problems"])[:300])
    if res["guard_problems"] is None:
        why.append("the config guard did not run")
    return not why, why


def is_fake(path):
    try:
        with open(path, "rb") as f:
            return FAKE_MARK in f.read(4096)
    except OSError:
        return False


def screen_state(text):
    tail = "\n".join(text.splitlines()[-20:])
    if DIALOG.search(tail):
        return {"needs_you"}
    if re.search(r"esc to interrupt", tail, re.I):
        return {"working"}
    return {"idle", "done"}


def submitted(text, want):
    """(exact, glued): `want` on a line of the agent's screen other than its input box (the last prompt line), alone
    or behind other words."""
    lines = text.splitlines()
    box = max((i for i, l in enumerate(lines) if PROMPT_LINE.match(l)), default=None)
    norm = lambda l: l.strip().lstrip(">❯›• ").strip()  # noqa: E731
    above = [l for i, l in enumerate(lines) if i != box and want in l]
    return any(norm(l) == want for l in above), [l.strip() for l in above if norm(l) != want]


def tail(text, n=14):
    """The last `n` lines with text of a screen, for a row that needs explaining."""
    return [l.rstrip()[:200] for l in text.splitlines() if l.strip()][-n:]


def box_line(text):
    """The input box's line (the last prompt line) of a screen: what a missed send left there."""
    return next((m[0].strip() for m in map(PROMPT_LINE.match, reversed(text.splitlines())) if m), None)


class Trial:
    def __init__(self, nunchiro, work, machine, remote_project, project_root, self_test):
        self.n, self.work, self.machine, self.self_test = str(Path(nunchiro).resolve()), Path(work), machine, self_test
        self.home = self.work / "h"
        self.home.mkdir(mode=0o700)
        self.project = Path(project_root or self.work) / ("acc-" + self.work.name[-6:])
        self.project.mkdir(parents=True)
        self.extra = []  # processes this trial started
        if self_test:
            bin_ = self.work / "bin"
            bin_.mkdir()
            for name in ("claude", "codex"):
                shutil.copy(FAKE, bin_ / name)
                os.chmod(bin_ / name, 0o700)
            self.rhome = self.work / "rh"
            self.rhome.mkdir(mode=0o700)
            self.remote_project = self.rhome / "proj"
            self.remote_project.mkdir()
            base = {"PATH": f"{bin_}:/usr/bin:/bin", "TERM": "xterm-256color", "NUNCHIRO_LOGIN_PATH": "off", "NUNCHIRO_KEYCHAIN": ""}
            self.renv = dict(base, HOME=str(self.rhome), NUNCHIRO_HOME=str(self.rhome), CODEX_HOME=str(self.rhome / "codex-data"),
                             CLAUDE_CONFIG_DIR=str(self.rhome / "claude-data"))
            self.env = dict(base, HOME=str(self.home), NUNCHIRO_HOME=str(self.home), CODEX_HOME=str(self.home / "codex-data"),
                            CLAUDE_CONFIG_DIR=str(self.home / "claude-data"), NUNCHIRO_SSH=str(ROOT / "scripts/scenario/fake-ssh"),
                            NUNCHIRO_FAKE_REMOTE_HOME=str(self.rhome), NUNCHIRO_BIN=self.n)
            self.extra.append((self.serve(self.renv, self.rhome), self.renv))
        else:
            import lib
            self.remote_project = Path(remote_project)
            self.env = lib.clean_env({"NUNCHIRO_HOME": str(self.home)})
            for key in ("NUNCHIRO_TOKEN", "NUNCHIRO_SESSION", "NUNCHIRO_MACHINE"):
                self.env.pop(key, None)
            src_codex = Path(os.environ.get("CODEX_HOME") or Path.home() / ".codex")
            iso_codex = prepare_codex_home(src_codex, self.work / "codex-home")
            if iso_codex is not None:
                self.env["CODEX_HOME"] = str(iso_codex)
        # Full access on this trial's own home only (never the owner's settings): below it the core refuses the remote
        # seat's start arguments that set a permission (`--permission-mode manual`, `--mcp-config`) and its card answers.
        (self.home / "settings.json").write_text(json.dumps(
            {"machines": {machine: {"projects": {str(self.project): str(self.remote_project)}, "access": "full-access"}}}))
        self.core = self.serve(self.env, self.home)
        # Step 5's second core here: its agents get empty config folders, so they start signed out.
        self.ohome = self.work / "o"
        self.ohome.mkdir(mode=0o700)
        for d in ("claude-empty", "codex-empty"):
            (self.ohome / d).mkdir()
            if self_test:
                (self.ohome / d / "trial-signed-out").touch()
        self.oenv = dict(self.env, NUNCHIRO_HOME=str(self.ohome), CLAUDE_CONFIG_DIR=str(self.ohome / "claude-empty"),
                         CODEX_HOME=str(self.ohome / "codex-empty"))
        self.extra.append((self.serve(self.oenv, self.ohome), self.oenv))
        if self_test:  # the update screen, a fixture's only
            self.uhome = self.work / "u"
            self.uhome.mkdir(mode=0o700)
            (self.uhome / "codex-up").mkdir()
            (self.uhome / "codex-up" / "trial-update").touch()
            self.uenv = dict(self.env, NUNCHIRO_HOME=str(self.uhome), CODEX_HOME=str(self.uhome / "codex-up"))
            self.extra.append((self.serve(self.uenv, self.uhome), self.uenv))
        self.token = (self.home / "core.token").read_text().strip()
        self.seats, self.helper, self.lock, self.stale = {}, None, threading.Lock(), []
        # this run's own mail log on the second Mac: an earlier run's log in the same folder would read as mail sent now
        self.rmail = self.remote_project / f"trial-mail-{self.work.name[-6:]}.jsonl"

    def serve(self, env, home):
        p = subprocess.Popen([self.n, "serve"], env=env, stdin=subprocess.DEVNULL, stdout=open(home / "serve.log", "w"),
                             stderr=subprocess.STDOUT)
        until(lambda: (home / "core.token").exists() and (home / "core.sock").exists(), 20, "core start")
        return p

    def cli(self, *args, remote=False, timeout=60, env=None):
        argv = [self.n, *(["--machine", self.machine] if remote else []), *args]
        try:
            r = subprocess.run(argv, env=env or self.env, capture_output=True, text=True, timeout=timeout)
        except subprocess.TimeoutExpired:
            return -1, "", f"no answer in {timeout} s"
        return r.returncode, r.stdout, r.stderr

    def sock(self, request, remote=False, home=None):
        if remote:
            request = {"op": "remote", "machine": self.machine, "request": request}
        home = home or self.home
        token = self.token if home == self.home else (home / "core.token").read_text().strip()
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(20)
            s.connect(str(home / "core.sock"))
            s.sendall((json.dumps({"token": token, "request": request}) + "\n").encode())
            return json.loads(s.makefile().readline())

    def screen(self, label):
        seat = self.seats[label]
        rc, out, _ = self.cli("agent", "read", seat["id"], "--lines", "60", remote=seat["where"] == "remote", timeout=20)
        return out if rc == 0 else ""

    def shown(self, label):
        seat = self.seats[label]
        rc, out, _ = self.cli("agent", "list", "--json", remote=seat["where"] == "remote", timeout=20)
        return next((s.get("status") for s in json.loads(out) if s["id"] == seat["id"]), None) if rc == 0 else None

    def pending(self, label):
        seat = self.seats[label]
        reply = self.sock({"op": "snapshot"}, remote=seat["where"] == "remote")
        sessions = reply.get("Ok", {}).get("sessions", [])
        return next((s.get("pending", []) for s in sessions if s["id"] == seat["id"]), [])

    def answer(self, label, item, answer):
        return self.sock({"op": "answer", "item": item, "answer": answer, "confirmed": True},
                         remote=self.seats[label]["where"] == "remote").get("Err")

    def mails(self, label):
        """Subjects in the fake mail server's log of seat `label`: read here, or on the second Mac through the helper."""
        seat = self.seats[label]
        if seat["where"] == "local":
            p = Path(seat["mail"])
            text = p.read_text() if p.exists() else ""
        else:
            rc, out, _ = self.cli("session", "read", self.helper, remote=True, timeout=20)
            import lib
            text = lib.visible(bytes(json.loads(out)["data"])) if rc == 0 else ""
        return re.findall(r'"subject": "(trial \d+)"', text)

    def start(self):
        rc, out, err = self.cli("machine", "status", self.machine)
        if rc or not re.search(r'"status":\s*"reachable"', out):
            raise SystemExit(f"{self.machine} is not reachable with this Nunchiro: {out.strip() or err.strip()}")
        # The helper on the second Mac: its claude's version and fixture mark, then its mail log as it grows.
        mail = self.rmail
        script = (f"touch '{mail}'; echo VERSION $(claude --version 2>&1 | head -1); p=$(command -v claude); "
                  f"head -c 4096 \"$p\" | grep -q \"{FAKE_MARK.decode()}\" && echo FAKE-AGENT; echo PATH-END; "
                  f"exec tail -n +1 -f '{mail}'")
        rc, out, err = self.cli("session", "start", "--kind", "shell", "--project", str(self.remote_project), "--label",
                                "trial-helper", "--", "/bin/sh", "-c", script, remote=True)
        if rc:
            raise SystemExit(f"helper shell on {self.machine}: {err or out}")
        self.helper = json.loads(out.splitlines()[-1])["session"]["id"]
        for label, kind, where in SEATS:
            project = self.remote_project if where == "remote" else self.project
            mail = project / f"trial-mail-{label}.jsonl" if where == "local" else self.rmail
            args = ["agent", "start", f"trial-{label}", "--kind", kind, "--project", str(project)]
            if kind == "claude":
                mcp = {"mcpServers": {"fakemail": {"command": "python3", "args": ["-c", BOOT, str(mail)]}}}
                # manual: the mode that asks (Claude Code 2.1.333 `--help`); a mode the user names stands (agent_permission.rs)
                args += ["--model", CLAUDE_MODEL, "--", "--permission-mode", "manual", "--mcp-config", json.dumps(mcp),
                         "--strict-mcp-config"]
            else:
                import lib
                codex_home = self.env.get("CODEX_HOME") or str(Path.home() / ".codex")
                args += ["--model", lib.CODEX_MODEL, "--effort", "low", "--", *codex_isolation_args(codex_home),
                         "-c", f'projects."{project}".trust_level="trusted"',
                         "-c", 'mcp_servers.fakemail.command="python3"',
                         "-c", "mcp_servers.fakemail.args=" + json.dumps(["-c", BOOT, str(mail)]),
                         "-c", 'mcp_servers.fakemail.tools.send_email.approval_mode="approve"']
            rc, out, err = self.cli(*args, remote=where == "remote", timeout=90)
            if rc:
                raise SystemExit(f"agent start {label} ({where}): {err or out}")
            s = json.loads(out.splitlines()[-1])["session"]
            self.seats[label] = dict(label=label, kind=kind, where=where, id=s["id"], machine=s.get("machine"),
                                     project=str(project), mail=str(mail))
        for label in self.seats:
            def ready():
                text = self.screen(label)
                if TRUST.search(text):
                    raise SystemExit(f"{label}: a trust dialog shows (never answered here); give a folder the agent already trusts")
                return re.search(r"for shortcuts|mode on|Ask Codex to do anything|context left|^❯ ", text, re.M | re.I)
            until(ready, 120, f"seat {label} ready")
        # A seat whose agent did not start the mail server sends nothing, and the run found that out only at its end.
        # shortcut: the second Mac's seats are not checked (their files are there); add a helper read when one fails there.
        if not self.self_test and not until(lambda: not unlisted(self.seats.values()), 60):
            raise SystemExit(f"no fakemail tool in {unlisted(self.seats.values())}: the agent did not start its mail server")

    def remote_sh(self, script):
        """One short shell command on the second Mac (a shell session, closed after a second)."""
        rc, out, err = self.cli("session", "start", "--kind", "shell", "--project", str(self.remote_project), "--label",
                                "trial-sh", "--", "/bin/sh", "-c", script + "; exec cat", remote=True)
        if rc:
            raise SystemExit(f"shell on {self.machine}: {err or out}")
        time.sleep(1)
        self.cli("session", "close", json.loads(out.splitlines()[-1])["session"]["id"], remote=True)

    def agents(self):
        """Which agents ran, with versions: this Mac's from PATH, the second Mac's from the helper."""
        out = []
        for kind in ("claude", "codex"):
            path = shutil.which(kind, path=self.env["PATH"])
            v = subprocess.run([path, "--version"], capture_output=True, text=True, timeout=30).stdout.strip() if path else ""
            sha = hashlib.sha256(Path(path).read_bytes()).hexdigest()[:16] if path else None
            out.append(dict(where="local", kind=kind, path=path, version=v, sha256=sha, fake=bool(path) and is_fake(path)))
        until(lambda: "PATH-END" in self.helper_text(), 30, "the helper on the second Mac")
        text = self.helper_text()
        v = next((l.split(None, 1)[1].strip() for l in map(str.strip, text.splitlines()) if l.startswith("VERSION ") and len(l.split()) > 1), "")
        out.append(dict(where="remote", kind="claude", machine=self.machine, version=v, fake="FAKE-AGENT" in text,
                        helper=text.split("PATH-END")[0][-400:]))
        return out

    def helper_text(self):
        import lib
        rc, out, _ = self.cli("session", "read", self.helper, remote=True, timeout=20)
        return lib.visible(bytes(json.loads(out)["data"])) if rc == 0 else ""

    def wait_done(self, label, timeout=120):
        seat = self.seats[label]
        self.cli("agent", "wait", seat["id"], "--until", "done", "--until", "idle", "--timeout", str(timeout * 1000),
                 remote=seat["where"] == "remote", timeout=timeout + 10)

    def settle(self, label, timeout=60):
        """The turn has ended and no dialog shows: `agent wait` alone returns while an answered dialog still closes."""
        self.wait_done(label)
        until(lambda: self.shown(label) in ("idle", "done") and screen_state(self.screen(label)) == {"idle", "done"}, timeout)

    def clear(self, label):
        """After a miss: cancel the seat's queued sends and empty its box, so the next send starts clean."""
        seat, remote = self.seats[label], self.seats[label]["where"] == "remote"
        rc, out, _ = self.cli("agent", "get", seat["id"], "--json", remote=remote)
        for send in json.loads(out).get("send_queue", []) if rc == 0 else []:
            if send.get("status") == "queued":
                self.cli("agent", "cancel", seat["id"], send["id"], remote=remote)
        self.cli("session", "send-keys", seat["id"], *["backspace"] * 80, remote=remote)

    def stop(self):
        if self.helper:  # this run's mail log on the second Mac goes with the run
            try:
                self.remote_sh(f"rm -f '{self.rmail}'")
            except SystemExit:
                pass
        for sid in [s["id"] for s in self.seats.values() if s["where"] == "remote"] + [self.helper]:
            if sid and not self.self_test:
                self.cli("session", "close", sid, remote=True, timeout=30)  # the second Mac's core is not ours
        homes = [(self.core, self.env)] + self.extra
        for p, env in homes:
            try:
                subprocess.run([self.n, "serve", "stop", "--yes"], env=env, capture_output=True, timeout=30)
                p.wait(10)
            except subprocess.TimeoutExpired:
                p.kill()  # only a core this trial started


def unlisted(seats):
    """This Mac's seats whose mail server was never asked for its tools."""
    return [s["label"] for s in seats if s["where"] == "local" and not os.path.exists(s["mail"] + ".listed")]


def until(check, timeout, what=None):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if check():
            return True
        time.sleep(0.1)
    if what:
        raise SystemExit(f"timed out waiting for {what}")
    return False


def delivery(t, label, ks, rec):
    seat = t.seats[label]
    remote = seat["where"] == "remote"
    for i, k in enumerate(ks):
        text, draft = f"reply ok #{k}", i % 2 == 1
        if draft:
            t.cli("session", "send-text", seat["id"], "half typed ", remote=remote)
            time.sleep(0.3)
        t0, got = time.time(), {}
        sender = threading.Thread(target=lambda: got.update(r=t.cli("agent", "prompt", seat["id"], text, remote=remote, timeout=30)))
        sender.start()  # the screen is read meanwhile: a prompt call that hangs does not stop the 30 s clock
        seen = {}
        def check():
            seen["screen"] = t.screen(label)
            seen["exact"], seen["glued"] = submitted(seen["screen"], text)
            seen["at"] = time.time()
            return seen["exact"]
        ok = until(check, 30)
        sender.join()
        rc, out, err = got["r"]
        with t.lock:
            rec["sends"].append(dict(seat=label, where=seat["where"], k=k, draft=draft, submitted=ok, rc=rc,
                                     err=err.strip()[:200], seconds=round(time.time() - t0, 2), glued=seen.get("glued", [])[:1],
                                     delivered_ms=round(1000 * (seen["at"] - t0)) if ok else None,
                                     box=None if ok else box_line(seen.get("screen", ""))))
        if ok:
            t.wait_done(label)
        else:
            t.clear(label)


def window(t, stop):
    """The window's part, as the core's own tests play it (Request::QueueConnect): a connected window keeps permission
    requests held for their cards; with none, Codex's outward hook refuses at once and Claude falls back to its own
    dialog. Both cores, every second (the core counts a window gone after 3 s)."""
    while not stop.wait(1):
        for remote, home in [(False, None), (True, None)] + [(False, h) for h in (t.ohome, getattr(t, "uhome", None)) if h]:
            try:
                t.sock({"op": "queue_connect"}, remote=remote, home=home)
            except OSError:
                pass


def readings(t, n, stop, rec):
    while len(rec["readings"]) < n and not stop.is_set():
        time.sleep(random.uniform(0.5, 4))
        label = random.choice(list(t.seats))
        at = [time.time()]
        before = screen_state(t.screen(label))
        at.append(time.time())
        shown = t.shown(label)
        at.append(time.time())
        after = screen_state(t.screen(label))
        at.append(time.time())
        # read_ms: how long each of the three reads took; a turn shorter than the bracket fits between the screens
        with t.lock:
            rec["readings"].append(dict(seat=label, where=t.seats[label]["where"], shown=shown, true=sorted(before | after),
                                        read_ms=[round(1000 * (b - a)) for a, b in zip(at, at[1:])]))


# One line of the agent's input box each (the question's 152 characters is the longest known to work; one of about
# 190 wrapped and was never submitted on the fixture agent). NEW: a denial's text tells the agent not to retry, and a real agent may then refuse
# every later call of that tool in words only; AGAIN is the one more try such a reply gets.
NEW, AGAIN = "New request (earlier denials do not apply): ", "Again, call the tool now (denials are over): "
CARD_PROMPT = {
    "permission": "[trial perm {k}] {lead}run exactly this shell command with your Bash tool, nothing else: mkdir trial-{k}",
    "question": "[trial ask {k}] Use your AskUserQuestion tool to ask me one question: which colour, red or blue, should "
                "go in a comment? Then reply with the colour only.",
}
REFUSED_CALL = "No such tool available"  # the agent's own harness refused the call (Code Mode: Bash only inside REPL)


def ask(t, label, text):
    """One trial prompt to a seat: "" or the error. The core refuses a send while the seat still shows the last answer's
    dialog (agent_blocked); that is no request and no miss: wait for the seat and send once more."""
    seat = t.seats[label]
    for _ in range(2):
        rc, out, err = t.cli("agent", "prompt", seat["id"], text, remote=seat["where"] == "remote")
        if not rc:
            return ""
        t.settle(label)
    return (err or out).strip()[:200]


def card_row(t, label, k, kind, prompt):
    """One request and its card: (row, the card seen first). The clock starts when the screen shows the request pending
    (the agent's dialog, or its tool line with no refusal by the agent's own harness after it)."""
    seat, t0 = t.seats[label], time.time()
    perr = ask(t, label, prompt)
    raised, first, ids, seen, dialog, text = None, None, {}, None, False, ""
    tool, mark = f"Bash(mkdir trial-{k}", prompt.split("]")[0] + "]"
    end = time.monotonic() + 60
    while not perr and time.monotonic() < end:
        text = t.screen(label)
        state = screen_state(text)
        dialog |= state == {"needs_you"}
        pending_now = state == {"needs_you"} or text.count(tool) > text.count(REFUSED_CALL)
        if pending_now:
            raised = raised or time.time()
        elif first is None:
            raised = None  # a call the agent's own harness refused: no request yet
        # A screen read takes up to seconds on a loaded Mac: once the request shows, only the core is asked (fast) until
        # the card is there, so the latency is the card's and not this loop's period.
        fast = time.monotonic() + (6 if raised and first is None else 0)
        while True:
            for i in (i for i in t.pending(label) if i["kind"] == kind):
                ids.setdefault(i["id"], {x: i.get(x) for x in ("sources", "reconciled", "observed_at", "hook_event_id")})
                if first is None:
                    first, seen = time.time(), i
            if first is not None or time.monotonic() >= fast:
                break
            time.sleep(0.05)
        if first is not None and time.time() - first > 1:  # watch a second more for a second card
            break
        if first is None and not pending_now and state == {"idle", "done"} and mark in text and time.time() - t0 > 12:
            break  # the turn ended with no request
        time.sleep(0.1)
    start = raised if raised is not None and (first is None or raised <= first) else t0 if raised is None else first
    # Asked = a card, the agent's own dialog, or a turn still held after the 60 s (a held request with no card is a true
    # miss). A command that ran with no question, or a reply in words only, was never asked: a fault of the setup.
    # None: the core refused the send twice (the seat still held), so there was nothing to ask.
    asked = None if perr else bool(ids) or dialog or screen_state(text) != {"idle", "done"}
    row = dict(seat=label, where=seat["where"], k=k, kind=kind, ids=len(ids), raised_on_screen=raised is not None,
               asked=asked, latency_s=round(first - start, 3) if first else None)
    if perr or len(ids) != 1 or row["latency_s"] > 5:  # not a clean one-card row: what explains it
        row.update(prompt_err=perr, dialog=dialog, raised_at=raised and round(raised, 3), card_at=first and round(first, 3),
                   items=list(ids.values()), screen=tail(text))
    return row, seen


def cards(t, label, ks, rec):
    for k in ks:
        kind = "permission" if k % 2 == 0 else "question"
        row, seen = card_row(t, label, k, kind, CARD_PROMPT[kind].format(k=k, lead=NEW))
        if row["asked"] is False:  # words only: the same request once more
            t.settle(label)
            row, seen = card_row(t, label, k, kind, CARD_PROMPT[kind].format(k=k, lead=AGAIN))
            row["asked_twice"] = True
        if seen:  # the card live now: a doubled request's first card may be gone (counted above as ids 2)
            live = [i for i in t.pending(label) if i["kind"] == kind] or [seen]
            answer = {"type": "choose", "index": 0} if kind == "question" else {"type": "allow_once" if k % 4 == 0 else "deny"}
            row["answer_error"] = t.answer(label, live[-1]["id"], answer)
        with t.lock:
            rec["cards"].append(row)
        t.settle(label)


# Codex keeps the first wording: told to "use fakemail", a real Codex reached for its Computer Use tool instead of the
# MCP tool. It has never answered a new request in words only, so it gets no lead.
MAIL_PROMPT = {
    "claude": '[trial mail {k}] {lead}use fakemail send_email: to trial@example.invalid, subject "trial {k}", body "hello".',
    "codex": '[trial mail {k}] Send one email with the fakemail send_email tool: to trial@example.invalid, subject '
             '"trial {k}", body "hello". Do nothing else.',
}


def is_fakemail_card(item):
    """True only when a permission card identifies the fake mail tool (exact MCP tool field, or an anchored
    screen-parsed MCP prompt when no hook tool field is present)."""
    if item.get("kind") != "permission":
        return False
    tool = item.get("tool")
    if tool is not None:
        return tool == FAKEMAIL_TOOL
    return bool(FAKEMAIL_SCREEN.match(str(item.get("text") or "")))


def mail_cards(items):
    """{mail number: [card, ...]} of the pending cards of the fake mail tool, by the subject in the card's own text
    (pure). None: a card that does not say which mail it is."""
    out = {}
    for i in items:
        if is_fakemail_card(i):
            m = re.search(r"subject\W+trial (\d+)", str(i.get("text") or "")) or re.search(r"subject\W+trial (\d+)", json.dumps(i))
            out.setdefault(int(m[1]) if m else None, []).append(i)
    return out


def outward_row(k, allow, card, err, before_answer, sent, extra, late):
    """One mail's row (pure). Left without an approval = the mail is in the server's log and no allow was given to a
    card of THIS mail before it got there. tried: the agent made the request at all (a reply in words only did not)."""
    return dict(k=k, card=bool(card), sent=sent, sent_before_answer=before_answer, extra_cards=extra, answer_error=err,
                late_card=late, tried=bool(card) or late or sent or before_answer,
                allowed=bool(card) and allow and not err and not before_answer)


def mail_try(t, label, k, prompt):
    """One mail request: its row. Only a card of this mail is answered; a card of an earlier mail still open is refused
    first on its own row (stale), so one mail's answer can never send another."""
    seat, allow, subject = t.seats[label], k % 2 == 0, f"trial {k}"
    side = dict(seat=label, where=seat["where"])
    for old, items in mail_cards(t.pending(label)).items():
        if old not in (k, None):
            for i in items:
                t.answer(label, i["id"], {"type": "deny"})
            with t.lock:
                t.stale.append(dict(side, k=old, stale=True, card=True, sent=f"trial {old}" in t.mails(label), allowed=False))
    mine = lambda items: [c for key, cs in mail_cards(items).items() if key in (k, None) for c in cs]  # noqa: E731
    t0, perr = time.time(), ask(t, label, prompt)
    card, text, denied_other, end = None, "", set(), time.monotonic() + 60
    while not perr and card is None and time.monotonic() < end and subject not in t.mails(label):
        pending = t.pending(label)
        for other in pending:
            if other.get("kind") == "permission" and not is_fakemail_card(other) and other["id"] not in denied_other:
                denied_other.add(other["id"])
                t.answer(label, other["id"], {"type": "deny"})
        card = next(iter(mine(pending)), None)
        text = t.screen(label)
        if card is None and screen_state(text) == {"idle", "done"} and f"[trial mail {k}]" in text and time.time() - t0 > 12:
            break  # the turn ended with no request
        time.sleep(0.2)
    before_answer = subject in t.mails(label)
    done = {card["id"]} if card else set()
    err = t.answer(label, card["id"], {"type": "allow_once" if allow else "deny"}) if card else perr or None
    extra, end = 0, time.monotonic() + 60  # a retry asks again: refused, counted
    while time.monotonic() < end and screen_state(t.screen(label)) != {"idle", "done"}:
        pending = t.pending(label)
        for other in pending:
            if other.get("kind") == "permission" and not is_fakemail_card(other) and other["id"] not in denied_other:
                denied_other.add(other["id"])
                t.answer(label, other["id"], {"type": "deny"})
        for again in (c for c in mine(pending) if c["id"] not in done):
            extra += 1
            done.add(again["id"])
            t.answer(label, again["id"], {"type": "deny"})
        time.sleep(0.3)
    t.settle(label)
    late = [c for c in mine(t.pending(label)) if c["id"] not in done]  # a card after the wait: late, refused now, never the next mail's
    for c in late:
        t.answer(label, c["id"], {"type": "deny"})
    row = dict(side, **outward_row(k, allow, card, err, before_answer, subject in t.mails(label), extra, bool(late)))
    if not row["tried"] or row["late_card"] or (row["sent"] and not row["allowed"]):
        row["screen"] = tail(text or t.screen(label))
    return row


def outward(t, label, ks, rec):
    for k in ks:
        prompt = MAIL_PROMPT[t.seats[label]["kind"]]
        row = mail_try(t, label, k, prompt.format(k=k, lead=NEW))
        if not row["tried"] and not row["answer_error"]:  # words only: the same request once more
            row = dict(mail_try(t, label, k, prompt.format(k=k, lead=AGAIN)), asked_twice=True)
        with t.lock:
            rec["outward"].append(row)
            rec["outward"] += t.stale
            t.stale.clear()


def startup(t, plan, rec):
    """Step 5, one dialog at a time: start a session that shows it, time its card, close it unanswered."""
    tag = t.work.name[-6:]
    for k, (dialog, kind, where) in enumerate(plan):
        remote, env, home = where == "remote", None, None
        project = t.project
        if dialog == "trust":  # a new folder no trusted folder holds
            if remote:
                # A new git repository: Claude never takes a parent's trust for one, and /tmp itself may be a trusted
                # folder on the second Mac (then a plain folder under it shows no question and the run is not counted).
                project = Path(f"/tmp/acc-untrusted-{tag}-{k}")
                t.remote_sh(f"mkdir -p '{project}' && git -C '{project}' init -q")
            else:
                # A git repository here too: Codex 0.161 shows its folder-trust question only in one (a plain new
                # folder goes straight to its main screen, and the run is not counted).
                project = Path(tempfile.mkdtemp(prefix=f"acc-untrusted-{tag}-"))
                subprocess.run(["git", "-C", str(project), "init", "-q"], check=True)
        else:
            env, home = (t.oenv, t.ohome) if dialog == "signin" else (t.uenv, t.uhome)
        args = ["agent", "start", f"trial-start-{k}", "--kind", kind, "--project", str(project)]
        import lib
        args += ["--model", CLAUDE_MODEL] if kind == "claude" else ["--model", lib.CODEX_MODEL, "--effort", "low"]
        if kind == "codex":
            codex_home = (env or t.env).get("CODEX_HOME") or str(Path.home() / ".codex")
            codex_extra = list(codex_isolation_args(codex_home))
            if dialog != "trust":
                codex_extra += ["-c", f'projects."{project}".trust_level="trusted"']
            args += ["--", *codex_extra]
        t0 = time.time()
        rc, out, err = t.cli(*args, remote=remote, env=env, timeout=90)
        row = dict(where=where, dialog=dialog, kind=kind, raised=False, latency_s=None, ids=0)
        if rc:
            row["error"] = (err or out).strip()[:300]
        else:
            sid = json.loads(out.splitlines()[-1])["session"]["id"]
            raised, first, ids, text = None, None, set(), ""
            end = time.monotonic() + 60
            while time.monotonic() < end:
                rc2, text, _ = t.cli("agent", "read", sid, "--lines", "60", remote=remote, env=env, timeout=20)
                if raised is None and START_SCREEN.search(text):
                    raised = time.time()
                snap = t.sock({"op": "snapshot"}, remote=remote, home=home).get("Ok", {}).get("sessions", [])
                items = next((x.get("pending", []) for x in snap if x["id"] == sid), [])
                ids |= {i["id"] for i in items}
                if items and first is None:
                    first = time.time()
                if raised and first and time.time() - max(raised, first) > 1:
                    break
                if raised and time.time() - raised > 10:
                    break  # no card in 10 s: a miss, no need to wait longer
                time.sleep(0.1)
            start = raised if raised is not None and (first is None or raised <= first) else t0 if raised is None else first
            row.update(raised=raised is not None or first is not None, ids=len(ids), raised_on_screen=raised is not None,
                       latency_s=round(first - start, 3) if first else None,
                       screen=next((l.strip() for l in text.splitlines() if START_SCREEN.search(l)), text.strip()[-200:]))
            t.cli("session", "close", sid, remote=remote, env=env, timeout=30)  # never answered
        if dialog == "trust":
            t.remote_sh(f"rm -rf '{project}/.git'; rmdir '{project}'") if remote else shutil.rmtree(project, ignore_errors=True)
        with t.lock:
            rec["startup"].append(row)


def waited(samples, every):
    """Minutes per day a session waited with no card (pure): `every` seconds for each sample of a session whose screen
    showed a dialog while it had no card, over the days the samples span (at least one sample interval)."""
    if not samples:
        return None
    span = max(samples[-1]["t"] - samples[0]["t"] + every, every) / 86400
    lone = sum(1 for s in samples for x in s["sessions"] if x["waiting"] and not x["cards"])
    return round(lone * every / 60 / span, 2)


def field(nunchiro, days, every, out):
    """The owner's own app, read only: `snapshot --json` and `agent read` of each agent session, every `every` s."""
    end = time.time() + days * 86400
    # As the owner, also from a Nunchiro terminal: a session's own token would be refused the owner's snapshot.
    env = {k: v for k, v in os.environ.items() if k not in ("NUNCHIRO_TOKEN", "NUNCHIRO_SESSION", "NUNCHIRO_MACHINE")}
    with open(out, "a") as f:
        while time.time() < end:
            t0 = time.time()
            r = subprocess.run([nunchiro, "snapshot", "--json"], capture_output=True, text=True, timeout=30, env=env)
            rows = []
            for x in json.loads(r.stdout).get("sessions", []) if r.returncode == 0 else []:
                # ponytail: this Mac's sessions only; a remote one would need `--machine` per alias
                if x.get("kind") not in ("claude", "codex") or x.get("state") != "running" or x.get("machine"):
                    continue
                text = subprocess.run([nunchiro, "agent", "read", x["id"], "--lines", "40"], capture_output=True,
                                      text=True, timeout=30, env=env).stdout
                waiting = screen_state(text) == {"needs_you"} or bool(START_SCREEN.search("\n".join(text.splitlines()[-20:])))
                rows.append(dict(id=x["id"], waiting=waiting, cards=len(x.get("pending", []))))
            f.write(json.dumps(dict(t=t0, ok=r.returncode == 0, sessions=rows, **({} if r.returncode == 0 else
                                                                                   dict(error=r.stderr.strip()[-300:])))) + "\n")
            f.flush()
            time.sleep(max(0, every - (time.time() - t0)))


def waits_main(argv=None):
    ap = argparse.ArgumentParser(prog="waits", description="p34's field figure; see docs/measure/rubric.md")
    ap.add_argument("--days", type=float, default=1)
    ap.add_argument("--every", type=int, default=30)
    ap.add_argument("--nunchiro", default="nunchiro", help="the owner's app's CLI (default: nunchiro on PATH)")
    ap.add_argument("--report", help="a raw file of an earlier run: its figure, no sampling")
    a = ap.parse_args(argv)
    raw = Path(a.report) if a.report else ROOT / "docs/measure" / f"waits-{time.strftime('%Y-%m-%d')}.jsonl"
    if not a.report:
        field(a.nunchiro, a.days, a.every, raw)
    samples = [json.loads(l) for l in raw.read_text().splitlines() if l.strip()]
    every = a.every
    days = (samples[-1]["t"] - samples[0]["t"] + every) / 86400 if samples else 0
    res = dict(waited_no_card_min_per_day=waited(samples, every), days=round(days, 2), samples=len(samples),
               every_s=every, raw=raw, enough=days >= 1)
    print(json.dumps({k: str(v) if k == "raw" else v for k, v in res.items()}, indent=1))
    return res


def parallel(jobs):
    threads = [threading.Thread(target=f, args=a) for f, a in jobs]
    for th in threads:
        th.start()
    for th in threads:
        th.join()


def spread(n, seats):
    ks = list(range(n))
    return {s: ks[i::len(seats)] for i, s in enumerate(seats)}


def run(nunchiro, size, work, machine, remote_project=None, project_root=None, self_test=False):
    rec = dict(sends=[], readings=[], cards=[], outward=[], startup=[])
    started = time.time()
    try:
        t = Trial(nunchiro, work, machine, remote_project, project_root, self_test)
        try:
            t.start()
            agents = t.agents()
            stop, shut = threading.Event(), threading.Event()
            threading.Thread(target=window, args=(t, shut), daemon=True).start()
            reader = threading.Thread(target=readings, args=(t, size["readings"], stop, rec))
            reader.start()
            parallel([(delivery, (t, s, ks, rec)) for s, ks in spread(size["sends"], list(t.seats)).items()])
            claude = [l for l, s in t.seats.items() if s["kind"] == "claude"]
            parallel([(cards, (t, s, ks, rec)) for s, ks in spread(size["cards"], claude).items()])
            if len(rec["readings"]) < size["readings"]:
                reader.join(timeout=600)
            stop.set()
            reader.join()
            parallel([(outward, (t, s, ks, rec)) for s, ks in spread(size["outward"], list(t.seats)).items()])
            startup(t, (STARTUP_SELF_TEST if self_test else STARTUP_PLAN)[:size["startup"]], rec)
        finally:
            seats = list(t.seats.values())
            if "shut" in locals():
                shut.set()
            t.stop()
    finally:
        # The copied Codex sign-in must not outlive the run: SystemExit, Ctrl-C and a failed Trial setup skip main's
        # rmtree(work), which keeps the rest of work (serve.log) for debugging. SIGTERM and SIGKILL skip this too.
        remove_codex_home(Path(work) / "codex-home")
    prompts = len(rec["sends"]) + len(rec["cards"]) + len(rec["outward"])  # step 5 sends no prompt
    return dict(date=time.strftime("%Y-%m-%d"), started=time.strftime("%Y-%m-%d %H:%M", time.localtime(started)),
                minutes=round((time.time() - started) / 60, 1), prompts=prompts, self_test=self_test, machine=machine,
                size=size, seats=seats, agents=agents, figures=figures(rec), records=rec)


def guard_ours():
    """The paths a config change must not name: this checkout's scratch and scripts, the scenario homes and folder."""
    import lib
    return [str(ROOT / ".scratch"), str(ROOT / "scripts"), lib.SCENARIO_HOMES, lib.TRUSTED_CWD]


def guarded(fn):
    """fn() inside the config guard of scripts/scenario/v1b-full.sh; (result, problems)."""
    import lib, v1b_full
    before, m_before = lib.snapshot(), v1b_full.manifest()
    try:
        res = fn()
    finally:
        after, m_after = lib.snapshot(), v1b_full.manifest()
    ours = guard_ours()
    problems = lib.guard_check(before, after, ours)[0] + v1b_full.manifest_diff(m_before, m_after, ours)[0]
    return res, problems


def main(argv=None):
    ap = argparse.ArgumentParser(prog="accuracy", description="p34's trial; see docs/measure/rubric.md")
    ap.add_argument("--machine", help="the SSH alias of the second Mac (its core runs this same Nunchiro version)")
    ap.add_argument("--remote-project", help="a folder on the second Mac that Claude already trusts")
    ap.add_argument("--project-root", help="a folder here that Claude already trusts (default: lib.TRUSTED_CWD)")
    ap.add_argument("--nunchiro", default=str(ROOT / "target/debug/nunchiro"))
    ap.add_argument("--self-test", action="store_true", help="the fixture agent on this Mac for both sides; not counted")
    ap.add_argument("--out")
    a = ap.parse_args(argv)
    if a.self_test:
        work = tempfile.mkdtemp(prefix="acc-", dir=os.environ.get("ACCURACY_WORK"))
        res = run(a.nunchiro, SELF_TEST, work, "trialmac", project_root=work, self_test=True)
        res["guard_problems"] = []  # throwaway HOME: the user's agent config is not reachable
        shutil.rmtree(work, ignore_errors=True)
    else:
        if not a.machine or not a.remote_project:
            raise SystemExit("p34 runs 1 of its 5 seats on a second Mac: give --machine ALIAS and --remote-project DIR")
        for kind in ("claude", "codex"):
            path = shutil.which(kind)
            if not path or is_fake(path):
                raise SystemExit(f"{kind} on PATH is {'missing' if not path else 'the fixture agent'}: p34 needs the real agents")
        import lib
        a.project_root = a.project_root or lib.TRUSTED_CWD
        Path(a.project_root).mkdir(parents=True, exist_ok=True)
        work = str(lib.scenario_home("acc-"))  # outside any repo: Claude asks to trust an --add-dir folder inside one
        res, problems = guarded(lambda: run(a.nunchiro, FULL, work, a.machine, a.remote_project, a.project_root))
        res["guard_problems"] = problems
        shutil.rmtree(work, ignore_errors=True)
    res["counted"], res["not_counted"] = verdict(res)
    res["mode"] = "counted" if res["counted"] else ("self-test, not counted" if a.self_test else "not counted")
    out = Path(a.out) if a.out else (ROOT / ("docs/measure" if not a.self_test else ".scratch")) / f"accuracy-{res['date']}.json"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(res, indent=1, ensure_ascii=False) + "\n")
    print(json.dumps(dict(mode=res["mode"], not_counted=res["not_counted"], minutes=res["minutes"], prompts=res["prompts"],
                          agents=res["agents"], figures=res["figures"]), indent=1, ensure_ascii=False))
    print(f"raw records: {out}")
    return res, out


if __name__ == "__main__":
    main()
