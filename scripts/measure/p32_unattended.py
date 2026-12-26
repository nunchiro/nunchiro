"""Scorecard p32 (Unattended operation): UO1-UO4 shown on a core of this run, read from the core's own event journal.
Usage: p32_unattended.py [--nunchiro BIN] | --journal FILE [--record FILE] | --self-test

Starts `nunchiro serve` on a new home under /tmp (never ~/.nunchiro) with no network and no real account: `claude` is
the fake of crates/nunchiro/tests/fixtures/agent-cli, behind a shim that logs each start's session, token and argv, so
the script can act as a seat the way an agent's own `nunchiro` calls do. The owner selects the place's `unattended`
profile (`task profile unattended --project`), and the Lead bot (made and seated over the window's socket, as the
person does) makes a task and staffs a Builder in a worktree; after that the script only does what the seats themselves
do (commit + turn end with no REPORT.md, record a verdict). Evidence is read back with `nunchiro events --history` (the
core's journal), the seats' screens and the task ledger:
  UO1/v2  under `unattended`, the Builder's commit + clean turn end (no REPORT.md) starts a Reviewer with no one
          asking, the Reviewer's "changes" is forwarded to the Builder, a second commit + clean turn end starts a
          second Reviewer, and after its pass the lead is woken with a "Team:" line and both Reviewers close; plus two
          negative controls (transport Held -> 0 stall alerts; post-pass chat wake to writer -> 0 writer stall alerts)
          and one positive control (SIGSTOP paused worker -> kernel stuck detection + real liveness alert episode
          verified live under accelerated debug timers quiet=5s, stall=5s, tick=2s).
  UO2  messages sent from the window's composer to each seat all reach the agent (its ACK), and the journal has no
       `send_dropped`.
  UO3  a seat on a permission prompt, watched over one auto-advance pass: nothing but the person moves it, so the
       10-minute bound is not provable here (`no`, with what was seen).
  UO4  `nunchiro serve restart` (the product's own restart) on the same home: the journal's `core_started` says how
       many seats came back live, the same seats are listed, the task still links them, and a seat takes a new turn
       with no one stepping in.
Fake agents are an easier condition than the rubric's real team, so a check seen working here is `partial`, never
`yes`. UO5 (nights) is a field figure and not measured here.
Prints `UO<n> yes|partial|no <evidence>` per check; exits 1 when a check could not run. Stops only the cores it
started.

With --journal FILE nothing is started and nothing is written: the checks are judged from a real team's journal, the
output of `nunchiro events --history` (JSON lines, or one JSON array of the events). The script cannot tell a real
team's journal from a fake one, so the caller answers for that.
  UO1  yes: at least one quiet nudge and at least one review-cycle act (a Reviewer started, changes forwarded or a
       Reviewer closed: the journal keeps no words, so these are one act); partial: only some of the core's moves; no:
       none (a card to the person or an act that failed is no move). The woken lead is not in the journal.
  UO2  no: a `send_dropped` the core did not requeue, or with --record (the core's record.json) a prompt that needed
       the person on the journal's days; partial: drops the core resent by itself, or no send seen (the journal alone
       records none); yes: the record counts delivered prompts on those days and no drop.
  UO3  no: a permission wait over 10 min, also across a restart, or still open and that long at the journal's last
       event; partial: no session state, or a wait still open; else yes.
  UO4  judged on the last `core_started` that found running seats: no: a seat did not come back live; yes: all did and
       one of them started a new turn with no permission prompt, question or `owner_prompt` of its own before it;
       partial: no such restart or no such turn.
UO2 and UO3 are the rubric's measured day: on a journal that spans under 24 h from its first event to its last, a yes
is partial and a no stays no. A journal with a `journal_full` line or an unreadable row is incomplete: no check says
yes."""
import argparse, base64, collections, datetime, json, os, signal, socket, subprocess, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(ROOT / "scripts/scenario"))
from lib import clean_env  # noqa: E402

FAKE_AGENTS = ROOT / "crates/nunchiro/tests/fixtures/agent-cli"
ORIGIN = "tauri://localhost"  # the app's own window origin (http/mod.rs DEFAULT_ORIGINS)
# Each start logs its session, its token and its argv (tab-separated), then runs the fake agent. Like Claude Code it
# takes bracketed paste and submits only on a lone Enter, so a many-line brief is one turn (`--fixture-paste-detect`).
CLAUDE_SHIM = """#!/bin/sh
printf '%s\\t%s\\t%s\\n' "$NUNCHIRO_SESSION" "$NUNCHIRO_TOKEN" "$*" >> '{d}/claude-starts'
printf '%s\\t%s\\n' "$NUNCHIRO_SESSION" "$$" >> '{d}/claude-pids'
exec '{agents}/claude' "$@" --fixture-paste-detect
"""
FULL_ACCESS = "--dangerously-skip-permissions"  # agent_permission.rs START_IN_SKIP
WAIT_BOUND_MS = 10 * 60_000  # UO3's bound (rubric p32)
DAY_MS = 24 * 3_600_000  # the shortest journal that is a measured day (rubric p32 UO2, UO3)


def line(check, verdict, evidence):
    return f"{check} {verdict} {' '.join(str(evidence).split())}"


def git(cwd, *args):
    return subprocess.run(["git", "-C", str(cwd), "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                           "-c", "gc.auto=0", *args], capture_output=True, text=True, check=True).stdout.strip()


def starts(text):
    """The shim's log: {session: (token, argv)}; a later start of the same session replaces the earlier one."""
    out = {}
    for row in text.splitlines():
        parts = row.split("\t", 2)
        if len(parts) == 3 and parts[0]:
            out[parts[0]] = (parts[1], parts[2])
    return out


def advance_acts(events):
    """The core's auto-advance lines in the journal: [(act, seat)] in order (events.rs advance_line)."""
    out = []
    for e in events:
        d = e.get("data") or {}
        if e.get("type") == "room_message" and (d.get("team") or {}).get("what") == "advance":
            out.append((d.get("act"), d["team"].get("seat")))
    return out


def permission_waits(events, now_ms):
    """Per session, the longest stretch in the `permission` state (ms), from the journal's state events. A new core
    lists its sessions again: one still on a prompt then carries on its wait, so a restart never cuts it in two."""
    since, longest, held = {}, {}, {}
    for e in sorted((e for e in events if e.get("at") is not None), key=lambda e: e["at"]):
        s = e.get("session")
        if e.get("type") in ("core_started", "journal_full"):  # journal_full: nothing more is seen that day
            for k, t in since.items():
                longest[k] = max(longest.get(k, 0), e["at"] - t)
            held, since = since if e["type"] == "core_started" else {}, {}
        elif e.get("type") in ("session_started", "state") and s:
            before = held.pop(s, None)
            if before is not None and e["type"] == "session_started" and e.get("state") == "permission":
                since[s] = before
                continue
            if s in since:
                longest[s] = max(longest.get(s, 0), e["at"] - since.pop(s))
            if e.get("state") == "permission":
                since[s] = e["at"]
        elif e.get("type") == "session_ended" and s in since:
            longest[s] = max(longest.get(s, 0), e["at"] - since.pop(s))
    for s, t in since.items():
        longest[s] = max(longest.get(s, 0), now_ms - t)
    return longest


def core_starts(events):
    return [e.get("data") or {} for e in events if e.get("type") == "core_started"]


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
    """The app window's socket (`/ws`), stdlib only: the team ops (a lead bot made and seated) are window-only.
    shortcut: a copy of p01_integrations.py's client; share one module once both scripts are on main."""

    def __init__(self, port, token):
        self.s = socket.create_connection(("127.0.0.1", port), timeout=60)
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall((f"GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                        f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
                        f"Sec-WebSocket-Protocol: nunchiro.v1, nunchiro.token.{token}\r\nOrigin: {ORIGIN}\r\n\r\n").encode())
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

    def call(self, body):
        self.n += 1
        self.s.sendall(frame(json.dumps({"id": self.n, "request": body}).encode(), os.urandom(4)))
        while True:
            m = json.loads(self.recv())
            if m.get("id") == self.n:
                r = m.get("response")
                if not isinstance(r, dict) or "Ok" not in r:
                    raise RuntimeError(f"refused: {str(r)[:300]}")
                return r["Ok"]

    def close(self):
        self.s.close()


class Core:
    def __init__(self, bin_):
        self.bin = bin_
        self.dir = Path(tempfile.mkdtemp(prefix="p32-", dir="/tmp")).resolve()  # short: core.sock has a path limit
        self.home, self.user, self.bin_dir = self.dir / "home", self.dir / "user", self.dir / "bin"
        for d in (self.user, self.bin_dir):
            d.mkdir(parents=True)
        self.home.mkdir(mode=0o700)
        (self.home / "settings.json").write_text(json.dumps({"worktrees_dir": str(self.dir / "wt")}))
        (self.bin_dir / "claude").write_text(CLAUDE_SHIM.format(d=self.dir, agents=FAKE_AGENTS))
        (self.bin_dir / "claude").chmod(0o700)
        self.env = clean_env({"NUNCHIRO_HOME": str(self.home), "HOME": str(self.user), "SHELL": "/bin/sh",
                              "PATH": f"{self.bin_dir}:{FAKE_AGENTS}:/usr/bin:/bin",
                              "CLAUDE_CONFIG_DIR": str(self.dir / "claude-data"), "CODEX_HOME": str(self.dir / "codex"),
                              "NUNCHIRO_STARTUP_QUIET_MS": "300", "NUNCHIRO_SHELL_SIZE_WAIT_MS": "0",
                              "NUNCHIRO_ADVANCE_EVERY_MS": "2000", "NUNCHIRO_LIVENESS_QUIET_MS": "5000",
                              "NUNCHIRO_LIVENESS_STALL_MS": "5000"})
        for k in ("NUNCHIRO_TOKEN", "NUNCHIRO_SESSION"):
            self.env.pop(k, None)
        self.log = open(self.dir / "core.log", "wb")
        self.proc = subprocess.Popen([self.bin, "serve"], env=self.env, stdin=subprocess.DEVNULL,
                                     stdout=subprocess.DEVNULL, stderr=self.log)
        self.ready()

    def ready(self, secs=30):
        until = time.time() + secs
        while True:
            try:
                self.call({"op": "snapshot"})
                return
            except (OSError, ValueError, KeyError):
                if time.time() > until or (self.proc and self.proc.poll() is not None):
                    raise RuntimeError(f"core did not start; log {self.dir / 'core.log'}")
                time.sleep(0.1)

    def run(self, *args, seat=None):
        env = dict(self.env)
        if seat:  # as that seat's own `nunchiro` call: its session and token
            env["NUNCHIRO_SESSION"], env["NUNCHIRO_TOKEN"] = seat, self.starts()[seat][0]
        return subprocess.run([self.bin, *args], env=env, capture_output=True, text=True, timeout=60)

    def ok(self, *args, seat=None):
        r = self.run(*args, seat=seat)
        if r.returncode:
            raise RuntimeError(f"nunchiro {' '.join(args)}: {(r.stderr or r.stdout).strip()}")
        return r.stdout

    def call(self, request):
        token = (self.home / "core.token").read_text()
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(30)
            s.connect(str(self.home / "core.sock"))
            s.sendall((json.dumps({"token": token, "request": request}) + "\n").encode())
            return json.loads(s.makefile(encoding="utf-8").readline())

    def starts(self):
        p = self.dir / "claude-starts"
        return starts(p.read_text() if p.exists() else "")

    def pids(self):
        p = self.dir / "claude-pids"
        out = {}
        if p.exists():
            for row in p.read_text().splitlines():
                parts = row.split("\t", 1)
                if len(parts) == 2 and parts[0] and parts[1].isdigit():
                    out[parts[0]] = int(parts[1])
        return out

    def sessions(self):
        return {s["id"]: s for s in self.call({"op": "snapshot"})["Ok"]["sessions"]}

    def screen(self, sid):
        """What the seat's agent printed (the fake prints `ACK:<line>` for each line it took)."""
        return bytes(json.loads(self.ok("session", "read", sid))["data"]).decode("utf-8", "replace")

    def say(self, sid, text):
        """One message from the window's composer, as the person sends it: the text, then its Enter."""
        for req in ({"op": "send_text", "id": sid, "text": text, "composer": True},
                    {"op": "send_keys", "id": sid, "keys": ["enter"], "composer": True}):
            r = self.call(req)
            if "Ok" not in r:
                raise RuntimeError(f"send refused: {str(r)[:200]}")

    def task(self, tid):
        return next(t for t in json.loads(self.ok("task", "list", "--all", "--json"))["tasks"] if t["id"] == tid)

    def events(self):
        return [json.loads(x) for x in self.ok("events", "--history", "1").splitlines() if x.startswith("{")]

    def stop(self):
        try:
            self.run("serve", "stop", "--yes")
            if self.proc:
                self.proc.wait(timeout=15)
        except Exception:
            if self.proc:
                self.proc.kill()  # only the core this run started
        self.log.close()


def wait(pred, secs=30):
    until = time.time() + secs
    while time.time() < until:
        v = pred()
        if v:
            return v
        time.sleep(0.5)
    return None


def acks(screen):
    """The lines the fake agent took, in order."""
    return [l.split("ACK:", 1)[1].strip() for l in screen.replace("\r", "\n").splitlines() if "ACK:" in l]


def setup(c):
    """A project whose lead (the place's coordinator, as the user sets it) makes a task, gives it a worktree and
    staffs a Builder: what a lead does before it leaves the team alone. Returns (project, lead, task, worktree, builder)."""
    proj = c.user / "app"
    proj.mkdir()
    git(proj, "init", "-q", "-b", "main")
    (proj / "lex.txt").write_text("a\n")
    git(proj, "add", "-A")
    git(proj, "commit", "-q", "-m", "init")
    # The place's Lead bot, made and seated from the window as the person does. (A session the user only makes the
    # coordinator is not acted for by the core: `core_may` in sessions/seats.rs asks for the lead's teammate seat.)
    auth = c.call({"op": "window_auth"})["Ok"]
    ws = Ws(auth["port"], auth["token"])
    try:
        mates = ws.call({"op": "team_save", "name": "Lead", "job": "Leads the app's work", "kind": "claude",
                         "project": str(proj), "lead": True})
        mate = next(m["id"] for m in mates["teammates"] if m["name"] == "Lead")
        ws.call({"op": "team_open", "id": mate})
    finally:
        ws.close()
    lead = wait(lambda: next((s["id"] for s in c.sessions().values() if s.get("teammate") == mate), None), 20)
    if not lead or not wait(lambda: lead in c.starts(), 20):
        raise RuntimeError("the lead's agent never started")
    # The user's rules: unattended orchestration profile (UO1/v2) and same-family Reviewer allowed (only the fake
    # Claude runs here; Codex is not signed in).
    c.ok("task", "profile", "unattended", "--project", str(proj))
    c.ok("task", "reviewer-family", "off", "--project", str(proj))
    task = json.loads(c.ok("task", "new", "Fix the lexer", "--accept", "tests pass", "--work", "other", "--json", seat=lead))
    task = task["tasks"][0]["id"]
    wts = json.loads(c.ok("worktree", "create", "--project", str(proj), "--branch", "fix-lexer", "--no-focus"))
    wt = next(w["path"] for w in wts["worktrees"] if w["branch"] == "fix-lexer")
    c.ok("task", "attach", task, "--path", wt, seat=lead)
    c.ok("task", "staff", task, "Builder", "--prompt", "Do the work.", seat=lead)
    builder = wait(lambda: next((s["session"] for s in c.task(task).get("seats", []) if s["writes"]), None), 20)
    if not builder or not wait(lambda: acks(c.screen(builder)), 30):
        raise RuntimeError("the Builder seat did not take its first prompt")
    return proj, lead, task, wt, builder


def finish_turn(c, wt, builder, text):
    """The Builder's work under UO1/v2: commit in its worktree and end a clean turn (no REPORT.md)."""
    (Path(wt) / "lex.txt").write_text(text)
    git(wt, "commit", "-q", "-am", text.strip())
    if (Path(wt) / "REPORT.md").exists():
        raise RuntimeError("UO1/v2 must not rely on REPORT.md")
    n = len(acks(c.screen(builder)))
    marker = f"committed {text.strip()}"
    c.say(builder, marker)
    if not wait(lambda: marker in acks(c.screen(builder))[n:], 30):
        raise RuntimeError("Builder did not finish its commit turn")


def stall_alerts(c, task):
    """Count stall nudges/cards in the journal plus persisted watch alerts on `task`."""
    acts = advance_acts(c.events())
    journal_stalls = sum(1 for act, _ in acts if act in ("nudge", "card"))
    watch = (c.task(task).get("watch") or {}).get("alerts", 0)
    return journal_stalls, int(watch or 0)


def reviewers(c, task):
    return [s["session"] for s in c.task(task).get("seats", []) if not s["writes"]]


def uo1(c, ctx):
    """UO1/v2 under `unattended`: Builder commit + clean turn end (no REPORT.md) -> Reviewer 1 -> changes forwarded
    -> Builder fix commit + turn end -> Reviewer 2 pass -> Lead woken with "Team:" + both Reviewers closed; plus
    2 negative controls (transport Held -> 0 stall alerts; post-pass chat wake -> 0 writer stall alerts) and 1
    positive control (SIGSTOP -> kernel stuck + real liveness alert episode verified live)."""
    proj, lead, task, wt, builder = ctx
    t0 = time.time()
    finish_turn(c, wt, builder, "b\n")
    r1 = wait(lambda: reviewers(c, task), 90)
    if not r1:
        raise RuntimeError("no Reviewer started within 90 s of the commit turn end")
    r1 = r1[0]
    wait(lambda: acks(c.screen(r1)), 30)
    n = len(acks(c.screen(builder)))
    c.ok("task", "changes", "Name the new value.", "--task", task, seat=r1)
    fwd = wait(lambda: acks(c.screen(builder))[n:], 90)
    if not fwd:
        raise RuntimeError("the Reviewer's changes never reached the Builder")
    finish_turn(c, wt, builder, "c\n")
    r2 = wait(lambda: [r for r in reviewers(c, task) if r != r1], 90)
    if not r2:
        raise RuntimeError("no second Reviewer started after the fix round")
    r2 = r2[0]
    wait(lambda: acks(c.screen(r2)), 30)
    c.ok("task", "pass", "Looks right.", "--task", task, seat=r2)
    team = wait(lambda: [a for a in acks(c.screen(lead)) if a.startswith("Team:")], 90)
    closed = wait(lambda: not any(r in c.sessions() and c.sessions()[r]["state"] == "running" for r in (r1, r2)), 60)
    if not team:
        raise RuntimeError("the lead was not woken with a Team: line after the pass")
    if not closed:
        raise RuntimeError("Reviewers were not auto-closed after the pass")

    # Negative control (b): a message held by transport (ComposerDraft -> Held) raises 0 stall alerts
    # across > 2x STALL_MS (12 s > 2 * 5 s, multiple 2 s ticks).
    r = c.call({"op": "send_text", "id": builder, "text": "unsent composer draft", "composer": True})
    if "Ok" not in r:
        raise RuntimeError(f"composer draft refused: {str(r)[:200]}")
    try:
        c.ok("agent", "send", "--to", builder, "held wake during draft", seat=lead)
        held_seen = wait(lambda: bool(c.sessions()[builder].get("send_queue")), 15)
        if not held_seen:
            raise RuntimeError("negative control (Held transport): room message was not queued behind composer draft")
        time.sleep(12)  # > 2x STALL_MS (5 s) + multiple 2 s ticks
        nc2_journal, nc2_watch = stall_alerts(c, task)
        nc2_ep = (c.task(task).get("watch") or {}).get("episode") or ""
    finally:
        # Clear the composer draft and prove the held send flushes cleanly before NC(a)/UO2/UO4.
        c.call({"op": "send_keys", "id": builder, "keys": ["enter"], "composer": True})
        flushed = wait(lambda: not c.sessions()[builder].get("send_queue"), 20)
    if not flushed:
        raise RuntimeError("negative control (Held transport): send_queue did not flush cleanly after clearing draft")
    if nc2_journal or nc2_watch or nc2_ep:
        raise RuntimeError(
            f"negative control (Held transport) raised stall alerts: journal={nc2_journal}, "
            f"watch={nc2_watch}, ep={nc2_ep!r}"
        )

    # Negative control (a): a post-pass chat wake sent to the writer raises 0 stall alerts on the writer
    # (and never replaces the writer) across > 2x STALL_MS (12 s > 2 * 5 s). On an open unmerged passed
    # item, only the coordinator's `:passed` merge reminder may fire (liveness_replay_t195).
    n = len(acks(c.screen(builder)))
    c.say(builder, "post-pass chat wake")
    if not wait(lambda: "post-pass chat wake" in acks(c.screen(builder))[n:], 30):
        raise RuntimeError("post-pass chat wake did not reach Builder")
    after_wake_n = len(acks(c.screen(builder)))
    time.sleep(12)  # > 2x STALL_MS (5 s) + multiple 2 s ticks
    nc1_writer_nudges = [a for a in advance_acts(c.events()) if a[0] in ("nudge", "card") and a[1] == builder]
    nc1_builder_nudge_acks = [a for a in acks(c.screen(builder))[after_wake_n:] if "quiet for" in a]
    t1_now = c.task(task)
    t1_ep = (t1_now.get("watch") or {}).get("episode") or ""
    if nc1_writer_nudges or nc1_builder_nudge_acks or t1_ep.endswith(":writing"):
        raise RuntimeError(
            f"negative control (post-pass wake) alerted writer: nudges={nc1_writer_nudges}, "
            f"acks={nc1_builder_nudge_acks}, ep={t1_ep!r}"
        )
    if (c.sessions().get(builder) or {}).get("state") != "running" or t1_now.get("replacing"):
        raise RuntimeError("negative control (post-pass wake): passed writer was stopped or replaced")

    # Positive control (c): SIGSTOP on a live working Builder seat on a separate open task `t2` triggers
    # both kernel stuck detection (`attention.stuck == True`) and a real liveness.rs alert episode.
    wts2 = json.loads(c.ok("worktree", "create", "--project", str(proj), "--branch", "fix-stall", "--no-focus"))
    wt2 = next(w["path"] for w in wts2["worktrees"] if w["branch"] == "fix-stall")
    t2 = json.loads(c.ok("task", "new", "Stall positive control", "--work", "other", "--json", seat=lead))["tasks"][0]["id"]
    c.ok("task", "attach", t2, "--path", wt2, seat=lead)
    b2 = json.loads(c.ok("session", "start", "--kind", "claude", "--project", wt2, "--label", "Builder · stall",
                         "--", "--fixture-busy"))["session"]["id"]
    b2_pid = None
    try:
        if not wait(lambda: b2 in c.pids() and (c.sessions().get(b2) or {}).get("attention", {}).get("working"), 20):
            raise RuntimeError("positive control (SIGSTOP): working Builder seat did not start")
        b2_pid = c.pids()[b2]
        c.ok("task", "assign", t2, b2, seat=lead)
        # Wait one 2 s tick so liveness::live seeds t2's episode (`ep.since`), then refresh b2's terminal
        # activity while it stays `working == True` so `b2.last > ep.since` and liveness emits A1 on the
        # exact same tick before policy::run's `replace`.
        time.sleep(2.5)
        prev_last = (c.sessions().get(b2) or {}).get("attention", {}).get("last_activity", 0)
        c.call({"op": "send_text", "id": b2, "text": "\x1b[200~working\x1b[201~", "composer": False})
        wait(lambda: (c.sessions().get(b2) or {}).get("attention", {}).get("last_activity", 0) > prev_last, 5)
        os.kill(b2_pid, signal.SIGSTOP)
        stuck_on = wait(lambda: (c.sessions().get(b2) or {}).get("attention", {}).get("stuck"), 15)
        if not stuck_on:
            raise RuntimeError("positive control (SIGSTOP): attention.stuck never became True")
        watch2 = wait(
            lambda: ((c.task(t2).get("watch") or {})
                     if ((c.task(t2).get("watch") or {}).get("alerts", 0) >= 1
                         and (c.task(t2).get("watch") or {}).get("episode"))
                     else None),
            25,
        )
        if not watch2:
            raise RuntimeError(
                f"positive control (SIGSTOP): no liveness watch alert episode within 25 s: {c.task(t2).get('watch')}"
            )
        t2_alerts = int(watch2.get("alerts") or 0)
        t2_ep = watch2.get("episode") or ""
        b2_nudges = [a for a in advance_acts(c.events()) if a == ("nudge", b2)]
        if t2_alerts != 1 or not t2_ep.startswith(f"{t2}:") or not b2_nudges:
            raise RuntimeError(
                f"positive control (SIGSTOP): expected 1 alert episode + journal nudge, "
                f"got alerts={t2_alerts}, ep={t2_ep!r}, nudges={b2_nudges}"
            )
    finally:
        if b2_pid:
            try:
                os.kill(b2_pid, signal.SIGCONT)
            except ProcessLookupError:
                pass
        t2_seats = {b2} | {s["session"] for s in c.task(t2).get("seats", [])}
        for sid in t2_seats:
            c.run("session", "close", sid)
        c.run("task", "drop", t2, seat=lead)

    took = round(time.time() - t0)
    acts = advance_acts(c.events())
    return acts, (f"in {took} s under `unattended` (debug timers quiet=5s, stall=5s, tick=2s) with no REPORT.md and "
                  f"no one stepping in: commit + turn end -> core started Reviewer {r1[:8]}; `task changes` -> core "
                  f"typed to Builder {fwd[0][:80]!r}; fix commit + turn end -> Reviewer {r2[:8]} passed; lead woken "
                  f"with {team[0][:80]!r}; both Reviewers closed: {bool(closed)}; negative controls (12 s each): "
                  f"transport Held (queued={bool(held_seen)}, flushed={bool(flushed)}) 0 stall alerts, post-pass "
                  f"chat wake 0 writer stall alerts; positive control: SIGSTOP on {t2}/{b2[:8]} detected live "
                  f"(stuck=True, watch episode={t2_ep!r}, alerts={t2_alerts}, journal nudges={len(b2_nudges)}); "
                  f"journal holds {len(acts)} core policy/watch line(s)")


def uo2(c, seats):
    """Messages sent from the window's composer to every seat: each must come back as the agent's ACK, and the
    journal must hold no drop."""
    sent = {}
    for i, s in enumerate(seats):
        for k in range(3):
            text = f"note {i}-{k} from the person"
            c.say(s, text)
            sent.setdefault(s, []).append(text)
            wait(lambda: text in acks(c.screen(s)), 15)  # as a person sends: after the last one was taken
    got = wait(lambda: all(all(t in acks(c.screen(s)) for t in ts) for s, ts in sent.items()) or None, 60)
    missing = sum(1 for s, ts in sent.items() for t in ts if t not in acks(c.screen(s)))
    total = sum(len(v) for v in sent.values())
    dropped = [e for e in c.events() if e.get("type") == "send_dropped"]
    again = sum(1 for e in dropped if (e.get("data") or {}).get("requeued"))
    # A drop the core sent again itself is the rubric's partial; one it did not is a person's step.
    return bool(got) and again == len(dropped), (f"{total - missing}/{total} composer messages to {len(seats)} seats "
                                                 f"reached the agent; the run's journal holds {len(dropped)} "
                                                 f"send_dropped ({again} sent again by the core)")


def uo3(c, proj):
    """A seat that stops on a permission prompt: does anything but the person move it on? Read from the journal over
    one auto-advance pass, with how each seat was started (its permission flags)."""
    st = c.starts()
    full = sum(1 for _, argv in st.values() if FULL_ACCESS in argv)
    s = json.loads(c.ok("session", "start", "--kind", "claude", "--project", str(proj), "--label", "asks",
                        "--", "--fixture-permission"))["session"]["id"]
    try:
        asked = wait(lambda: [e["at"] for e in c.events() if e.get("session") == s and e.get("state") == "permission"],
                     30)
        if not asked:
            raise RuntimeError("the seat never reached its permission prompt")
        time.sleep(10)  # multiple 2 s auto-advance passes (NUNCHIRO_ADVANCE_EVERY_MS=2000; still < 10 min WAIT_BOUND_MS)
        events = c.events()
        held = permission_waits(events, int(time.time() * 1000)).get(s, 0)
        moved = [e.get("state") for e in events if e.get("session") == s and e["at"] > asked[0]]
    finally:
        c.run("session", "close", s)
    return False, (f"not provable here: a seat on a permission prompt was still waiting after {held // 1000} s and one "
                   f"auto-advance pass (states after it: {moved}); the core moves no permission wait (advance.rs "
                   f"`stalled` excuses a seat that waits), so the bound is the person's answers or full access, and "
                   f"{full}/{len(st)} team seats here started with {FULL_ACCESS} (the place's seats ask). Whether "
                   f"every wait stays under 10 min is a measured day of a real team")


def uo4(c, ctx, seats):
    """`nunchiro serve restart` on the same home: what came back, read from the next core's `core_started`."""
    _, _, task, _, builder = ctx
    links = sorted(s["session"] for s in c.task(task)["seats"])
    old_pid = c.proc.pid
    c.ok("serve", "restart")
    c.proc.wait(timeout=30)  # the old core (this script's child) exited; the next one runs detached
    c.proc = None
    c.ready()
    started = wait(lambda: core_starts(c.events())[1:], 30) or [{}]
    now = c.sessions()
    kept = [s for s in seats if s in now and now[s]["state"] == "running"]
    links_after = sorted(s["session"] for s in c.task(task)["seats"])
    n = len(acks(c.screen(builder)))
    c.say(builder, "after the restart")
    turn = wait(lambda: "after the restart" in acks(c.screen(builder))[n:], 30)
    good = len(kept) == len(seats) and links == links_after and bool(turn) and not started[-1].get("lost")
    return good, (f"`serve restart` (old core pid {old_pid} exited, the next core on the same home): journal "
                  f"core_started {started[-1]}; {len(kept)}/{len(seats)} seats still running; task {task} links the "
                  f"same {len(links_after)} seats: {links == links_after}; the Builder took a new turn after it with no "
                  f"one stepping in: {bool(turn)}")


FAKE = "fake agents (crates/nunchiro/tests/fixtures/agent-cli), not a real team"


def verdict(seen):
    """Seen working on fake agents is partial at best; not seen is no."""
    return "partial" if seen else "no"


def journal_events(text):
    """(events oldest first, rows that are no event) of `nunchiro events --history` (JSON lines) or a JSON array. A
    broken array raises ValueError; a broken line is counted, as it may have held anything."""
    if text.lstrip().startswith("["):
        rows = json.loads(text)
    else:
        rows = []
        for x in filter(str.strip, text.splitlines()):
            try:
                rows.append(json.loads(x))
            except ValueError:
                rows.append(None)
    good = [e for e in rows if isinstance(e, dict) and isinstance(e.get("type"), str) and isinstance(e.get("at"), int)
            and isinstance(e.get("data") or {}, dict)]
    return sorted(good, key=lambda e: e["at"]), len(rows) - len(good)


def journal_uo1(events):
    acts = collections.Counter(act for act, _ in advance_acts(events))
    nudges, review = acts["nudge"], acts["other"]  # events.rs advance_line: start, forward and close are "other"
    quiet = max((e["data"].get("quiet_min", 0) for e in events
                 if e["type"] == "room_message" and (e.get("data") or {}).get("act") == "nudge"), default=0)
    some = nudges or review or acts["resend"] or acts["moved"]
    return ("yes" if nudges and review else "partial" if some else "no"), (
        f"{sum(acts.values())} core auto-advance line(s): {nudges} quiet nudge(s) (longest quiet {quiet} min), "
        f"{review} review-cycle act(s), {acts['resend']} resend(s), {acts['moved']} seat(s) moving again, "
        f"{acts['card']} card(s) to the person, {acts['failed']} failed")


def day_counts(path, events):
    """{delivered, resent, person} of the delivery record (record.rs) over the local days the journal spans; None
    without a record. A file of another shape raises."""
    if path is None:
        return None
    days = json.loads(Path(path).read_text())["days"]
    day = lambda e: datetime.date.fromtimestamp(e["at"] / 1000).isoformat()  # noqa: E731
    mine = [v for k, v in days.items() if events and day(events[0]) <= k <= day(events[-1])]
    return {key: sum(int(v.get(key, 0)) for v in mine) for key in ("delivered", "resent", "person")}


def measured_day(events, seen, evidence):
    """A yes on a journal shorter than a day is partial: the rubric passes UO2 and UO3 on a measured day only. A
    failure shows on a sample of any length."""
    span = events[-1]["at"] - events[0]["at"] if events else 0
    if seen == "yes" and span < DAY_MS:
        return "partial", f"{evidence}; a shorter sample: {span // 60_000} min, under the {DAY_MS // 3_600_000} h of a measured day"
    return seen, evidence


def journal_uo2(events, counts):
    drops = [e for e in events if e["type"] == "send_dropped"]
    again = sum(1 for e in drops if (e.get("data") or {}).get("requeued"))
    seen = f"{len(drops)} send_dropped in the journal ({again} requeued by the core)"
    # A drop the core sent again itself is the rubric's partial; one it did not, or a prompt the record gives to the
    # person, is a person's step.
    stepped = again < len(drops)
    if counts is None:
        return ("no" if stepped else "partial"), f"{seen}; the journal records no delivered send: give --record to see them"
    seen += (f"; delivery record on the journal's days: {counts['delivered']} delivered, {counts['resent']} resent "
             f"after a drop, {counts['person']} needed the person")
    if stepped or counts["person"]:
        return "no", seen
    if drops or counts["resent"] or not counts["delivered"]:
        return "partial", seen
    return measured_day(events, "yes", seen)


def journal_uo3(events):
    last = {}  # each session's newest state; a restart alone ends no wait
    for e in events:
        s = e.get("session")
        if e["type"] in ("session_started", "state") and s:
            last[s] = e.get("state")
        elif e["type"] == "session_ended":
            last.pop(s, None)
    active = {e["session"] for e in events if e["type"] in ("session_started", "state") and e.get("session")}
    if not active:
        return "partial", "no session activity in the journal: no wait to measure"
    waits = permission_waits(events, events[-1]["at"])  # an open wait is known only up to the journal's last event
    longest = max(waits.values(), default=0)
    over = sum(1 for v in waits.values() if v > WAIT_BOUND_MS)
    still = sum(1 for v in last.values() if v == "permission")
    return measured_day(events, "no" if over else "partial" if still else "yes", (
        f"{len(active)} session(s), {len(waits)} with a permission wait, longest {longest // 1000} s, {over} over "
        f"{WAIT_BOUND_MS // 1000} s; {still} still waiting at the journal's last event"))


def journal_uo4(events):
    at = [i for i, e in enumerate(events) if e["type"] == "core_started"]
    count = lambda i, k: (events[i].get("data") or {}).get(k, 0)  # noqa: E731
    ran = [i for i in at if any(count(i, k) for k in ("kept", "lost", "exited"))]
    if not ran:
        return "partial", f"{len(at)} core_started in the journal, none that found a running seat: no recovery seen"
    i = ran[-1]
    kept, lost, exited = (count(i, k) for k in ("kept", "lost", "exited"))
    gone = ("exited", "failed", "lost")
    before = {}
    for e in events[:i]:
        if e["type"] in ("session_started", "state") and e.get("session"):
            before[e["session"]] = e.get("state")
        elif e["type"] == "session_ended":
            before.pop(e.get("session"), None)
    before = {s for s, st in before.items() if st not in gone}
    after = events[i + 1:next((j for j in at if j > i), len(events))]
    back = {e.get("session") for e in after if e["type"] == "session_started" and e.get("state") not in gone} & before
    turned, helped = set(), set()
    for e in after:
        s = e.get("session")
        if s not in back or s in turned or s in helped:
            continue
        if e["type"] == "owner_prompt" or e.get("state") in ("permission", "question"):
            helped.add(s)
        elif e["type"] == "state" and e.get("state") == "working":  # listed as working is the old turn, not a new one
            turned.add(s)
    verdict = "no" if lost or exited else "yes" if kept and turned else "partial"
    return verdict, (
        f"{len(at)} core_started, {len(ran)} with running seats; the last of those: kept {kept}, lost {lost}, exited "
        f"{exited}; {len(back)} seat(s) known before it listed again, {len(turned)} then started a new turn alone, "
        f"{len(helped)} needed a person first (the journal shows no composer message and no task link)")


def judge_journal(journal, record):
    """--journal: the four checks from files that are only read. Returns the exit code."""
    try:
        events, bad = journal_events(Path(journal).read_text(errors="replace"))
    except (OSError, ValueError) as e:
        for check in ("UO1", "UO2", "UO3", "UO4"):
            print(line(check, "no", f"could not run: the journal was not read: {e}"))
        return 1
    full = sum(1 for e in events if e["type"] == "journal_full")
    could_not = False
    for check, fn in (("UO1", lambda: journal_uo1(events)), ("UO2", lambda: journal_uo2(events, day_counts(record, events))),
                      ("UO3", lambda: journal_uo3(events)), ("UO4", lambda: journal_uo4(events))):
        try:
            seen, evidence = fn()
        except (OSError, ValueError, KeyError, TypeError, AttributeError) as e:  # a file not read, or of another shape
            seen, evidence, could_not = "no", f"could not run: a file of another shape or not read: {e!r}", True
        if seen == "yes" and (bad or full):
            seen, evidence = "partial", f"{evidence}; not yes: the journal is incomplete ({bad} unreadable row(s), {full} journal_full)"
        print(line(check, seen, f"{evidence}; real journal"))
    print("UO5 not measured here: nights of landings are a field figure (rubric p32)")
    hours = (events[-1]["at"] - events[0]["at"]) / 3_600_000 if events else 0
    print(f"journal {Path(journal).name}: {len(events)} events over {hours:.1f} h, {bad} unreadable row(s), {full} journal_full")
    return 1 if could_not else 0


def self_test():
    log = "s1\ttok1\t--session-id a\ns2\ttok2\t--dangerously-skip-permissions x\nbad row\n\tnone\tx\n"
    assert starts(log) == {"s1": ("tok1", "--session-id a"), "s2": ("tok2", "--dangerously-skip-permissions x")}
    ev = [{"type": "room_message", "data": {"kind": "team", "team": {"what": "advance", "seat": "b"}, "act": "other"}},
          {"type": "room_message", "data": {"kind": "chat"}}, {"type": "state", "session": "b", "state": "working"}]
    assert advance_acts(ev) == [("other", "b")]
    ev = [{"type": "session_started", "session": "a", "state": "permission", "at": 1000},
          {"type": "state", "session": "a", "state": "working", "at": 5000},
          {"type": "state", "session": "b", "state": "permission", "at": 6000},
          {"type": "core_started", "at": 9000, "data": {"kept": 2, "lost": 0, "exited": 0}},
          {"type": "state", "session": "c", "state": "permission", "at": 10000}]
    assert permission_waits(ev, 15000) == {"a": 4000, "b": 3000, "c": 5000}
    assert core_starts(ev) == [{"kept": 2, "lost": 0, "exited": 0}]
    f = frame(b'{"id":1}', b"\x01\x02\x03\x04")
    assert f[:2] == b"\x81\x88" and f[2:6] == b"\x01\x02\x03\x04"
    server, pos = b"\x81\x05hello", [0]

    def rd(n):
        pos[0] += n
        return server[pos[0] - n:pos[0]]
    assert read_frame(rd) == (True, 1, b"hello")
    assert acks("x\r\nACK:one\r\n❯ \nACK:two  \n") == ["one", "two"]
    assert line("UO1/v2", "partial", "a\n b") == "UO1/v2 partial a b"
    assert verdict(True) == "partial" and verdict(False) == "no"
    print("p32_unattended.py self-test ok")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--nunchiro", default=str(ROOT / "target/debug/nunchiro"))
    ap.add_argument("--journal", metavar="FILE",
                    help="judge a real team's `nunchiro events --history` output (JSON lines or an array); starts nothing")
    ap.add_argument("--record", metavar="FILE", help="with --journal: the core's delivery record (record.json), for UO2")
    ap.add_argument("--self-test", action="store_true", help="the parsing only; no core")
    a = ap.parse_args()
    if a.self_test:
        return self_test()
    if a.record and not a.journal:
        ap.error("--record goes with --journal")
    if a.journal:
        return judge_journal(a.journal, a.record)
    if not Path(a.nunchiro).is_file():
        subprocess.run(["cargo", "build", "-j", "2", "-p", "nunchiro"], cwd=ROOT, check=True)
    c = Core(str(Path(a.nunchiro).resolve()))
    out, could_not = {}, False
    try:
        ctx = setup(c)
        seats = [ctx[1], ctx[4]]
        try:
            acts, ev = uo1(c, ctx)  # the core closes each Reviewer once its verdict is in: lead and Builder stay
            # In place and seen on fakes is partial (rubric rule 6).
            out["UO1/v2"] = line("UO1/v2", verdict(bool(acts)), f"{ev}; {FAKE}")
        except Exception as e:  # noqa: BLE001 - a check that could not run is a no with its reason
            out["UO1/v2"], could_not = line("UO1/v2", "no", f"could not run: {e}"), True
        for check, fn in (("UO2", lambda: uo2(c, seats)), ("UO3", lambda: uo3(c, ctx[0])), ("UO4", lambda: uo4(c, ctx, seats))):
            try:
                ok_, ev = fn()
                out[check] = line(check, verdict(ok_), f"{ev}; {FAKE}")
            except Exception as e:  # noqa: BLE001
                out[check], could_not = line(check, "no", f"could not run: {e}"), True
    except Exception as e:  # noqa: BLE001 - no team, no check
        for check in ("UO1/v2", "UO2", "UO3", "UO4"):
            out.setdefault(check, line(check, "no", f"could not run: the team did not start: {e}"))
        could_not = True
    finally:
        c.stop()
    print("\n".join(out[k] for k in sorted(out)))
    print("UO5 not measured here: nights of landings are a field figure (rubric p32)")
    print(f"home {c.home} (core log {c.dir / 'core.log'})")
    return 1 if could_not else 0


if __name__ == "__main__":
    sys.exit(main())
