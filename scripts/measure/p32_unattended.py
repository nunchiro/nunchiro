"""Scorecard p32 (Unattended operation): UO1-UO4 shown on a core of this run, read from the core's own event journal.
Usage: p32_unattended.py [--nunchiro BIN] | --self-test

Starts `nunchiro serve` on a new home under /tmp (never ~/.nunchiro) with no network and no real account: `claude` is
the fake of crates/nunchiro/tests/fixtures/agent-cli, behind a shim that logs each start's session, token and argv, so
the script can act as a seat the way an agent's own `nunchiro` calls do. The place's Lead bot (made and seated over the
window's socket, as the person does) makes a task and staffs a Builder in a worktree; after that the script only does
what the seats themselves do (commit, write REPORT.md, record a verdict). Evidence is read back with
`nunchiro events --history` (the core's journal), the seats' screens and the task ledger:
  UO1  the Builder's done report starts a Reviewer with no one asking, the Reviewer's "changes" is forwarded to the
       Builder, a second done report starts a second Reviewer, and after its pass the lead is woken with a "Team:"
       line. The 20-minute quiet nudge is not waited for.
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
started."""
import argparse, base64, json, os, socket, subprocess, sys, tempfile, time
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
exec '{agents}/claude' "$@" --fixture-paste-detect
"""
FULL_ACCESS = "--dangerously-skip-permissions"  # agent_permission.rs START_IN_SKIP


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
    """Per session, the longest stretch in the `permission` state (ms), from the journal's state events."""
    since, longest = {}, {}
    for e in sorted((e for e in events if e.get("at") is not None), key=lambda e: e["at"]):
        s = e.get("session")
        if e.get("type") == "core_started":
            for k, t in since.items():
                longest[k] = max(longest.get(k, 0), e["at"] - t)
            since = {}
        elif e.get("type") in ("session_started", "state") and s:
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
                              "NUNCHIRO_STARTUP_QUIET_MS": "300", "NUNCHIRO_SHELL_SIZE_WAIT_MS": "0"})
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
    # The user's rule: the Reviewer may be of the Builder's family (only the fake Claude runs here; Codex is not
    # signed in).
    c.ok("task", "reviewer-family", "off", "--project", str(proj))
    task = json.loads(c.ok("task", "new", "Fix the lexer", "--accept", "tests pass", "--json", seat=lead))
    task = task["tasks"][0]["id"]
    wts = json.loads(c.ok("worktree", "create", "--project", str(proj), "--branch", "fix-lexer", "--no-focus"))
    wt = next(w["path"] for w in wts["worktrees"] if w["branch"] == "fix-lexer")
    c.ok("task", "attach", task, "--path", wt, seat=lead)
    c.ok("task", "staff", task, "Builder", "--prompt", "Do the work.", seat=lead)
    builder = wait(lambda: next((s["session"] for s in c.task(task).get("seats", []) if s["writes"]), None), 20)
    if not builder or not wait(lambda: acks(c.screen(builder)), 30):
        raise RuntimeError("the Builder seat did not take its first prompt")
    return proj, lead, task, wt, builder


def report_done(c, wt, text):
    """The Builder's work: a commit in its worktree, then its REPORT.md says done (the core's cue to review)."""
    (Path(wt) / "lex.txt").write_text(text)
    git(wt, "commit", "-q", "-am", text.strip())
    time.sleep(1.1)  # the report must be newer than the seat's last prompt
    (Path(wt) / "REPORT.md").write_text("STATUS: done\n\nChanged lex.txt.\n")


def reviewers(c, task):
    return [s["session"] for s in c.task(task).get("seats", []) if not s["writes"]]


def uo1(c, ctx):
    """Builder done -> the core starts a Reviewer; Reviewer says changes -> the core forwards them to the Builder;
    Builder done again -> a second Reviewer, which passes -> the lead hears a "Team:" line. Nobody steps in."""
    _, lead, task, wt, builder = ctx
    t0 = time.time()
    report_done(c, wt, "b\n")
    r1 = wait(lambda: reviewers(c, task), 90)
    if not r1:
        raise RuntimeError("no Reviewer started within 90 s of the done report")
    r1 = r1[0]
    wait(lambda: acks(c.screen(r1)), 30)
    n = len(acks(c.screen(builder)))
    c.ok("task", "changes", "Name the new value.", "--task", task, seat=r1)
    fwd = wait(lambda: acks(c.screen(builder))[n:], 90)
    if not fwd:
        raise RuntimeError("the Reviewer's changes never reached the Builder")
    report_done(c, wt, "c\n")
    r2 = wait(lambda: [r for r in reviewers(c, task) if r != r1], 90)
    if not r2:
        raise RuntimeError("no second Reviewer started after the fix round")
    r2 = r2[0]
    wait(lambda: acks(c.screen(r2)), 30)
    c.ok("task", "pass", "Looks right.", "--task", task, seat=r2)
    # The heartbeat goes when something waits (a report for review, a merge), at most every 10 min (BEAT_MS).
    team = wait(lambda: [a for a in acks(c.screen(lead)) if a.startswith("Team:")], 90)
    closed = wait(lambda: not any(r in c.sessions() and c.sessions()[r]["state"] == "running" for r in (r1, r2)), 60)
    took = round(time.time() - t0)
    acts = advance_acts(c.events())
    return acts, (f"in {took} s with no one stepping in: Builder's done report -> core started Reviewer {r1[:8]}; its "
                  f"`task changes` -> core typed to the Builder {fwd[0][:80]!r}; done again -> core started Reviewer "
                  f"{r2[:8]}, which passed; the lead was woken with {team[0][:80] if team else 'no Team line'!r}; "
                  f"both Reviewers closed by the core: {bool(closed)}; the journal holds {len(acts)} core "
                  f"auto-advance line(s)")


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
        time.sleep(40)  # more than one auto-advance pass (advance.rs EVERY_MS, 30 s)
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
    assert line("UO1", "partial", "a\n b") == "UO1 partial a b"
    assert verdict(True) == "partial" and verdict(False) == "no"
    print("p32_unattended.py self-test ok")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--nunchiro", default=str(ROOT / "target/debug/nunchiro"))
    ap.add_argument("--self-test", action="store_true", help="the parsing only; no core")
    a = ap.parse_args()
    if a.self_test:
        return self_test()
    if not Path(a.nunchiro).is_file():
        subprocess.run(["cargo", "build", "-j", "2", "-p", "nunchiro"], cwd=ROOT, check=True)
    c = Core(str(Path(a.nunchiro).resolve()))
    out, could_not = {}, False
    try:
        ctx = setup(c)
        seats = [ctx[1], ctx[4]]
        try:
            acts, ev = uo1(c, ctx)  # the core closes each Reviewer once its verdict is in: lead and Builder stay
            # In place and seen (even in part) on fakes is partial; the lead not woken is said in the evidence.
            out["UO1"] = line("UO1", verdict(bool(acts)), f"{ev}; the 20-min quiet nudge (advance.rs "
                              f"QUIET_MS) was not waited for; {FAKE}")
        except Exception as e:  # noqa: BLE001 - a check that could not run is a no with its reason
            out["UO1"], could_not = line("UO1", "no", f"could not run: {e}"), True
        for check, fn in (("UO2", lambda: uo2(c, seats)), ("UO3", lambda: uo3(c, ctx[0])), ("UO4", lambda: uo4(c, ctx, seats))):
            try:
                ok_, ev = fn()
                out[check] = line(check, verdict(ok_), f"{ev}; {FAKE}")
            except Exception as e:  # noqa: BLE001
                out[check], could_not = line(check, "no", f"could not run: {e}"), True
    except Exception as e:  # noqa: BLE001 - no team, no check
        for check in ("UO1", "UO2", "UO3", "UO4"):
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
