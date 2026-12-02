"""The soak of docs/measure/rubric.md ("Owner-run steps", soak; anchors soak_clean_hours of p08 and
mem_growth_24h_ratio of p33): a day's work, sped up. An RC core on its own NUNCHIRO_HOME (a fresh folder under
lib.SCENARIO_HOMES, the core binary copied into it so the run reads nothing off an external disk) holds --sessions real
Claude seats on the owner's sign-ins (haiku, the cheapest model, no MCP server) in a folder Claude already trusts,
inside the config guard of scripts/scenario/v1b-full.sh. Every --every seconds (100 s) each seat gets a heartbeat
prompt (`agent prompt`, `reply ok #<n>`); then the core is checked alive, every seat still listed and running, and the
footprint of the core and its holders (the app; the agents' own footprint beside it) is sampled. Minute 2 is the base
sample. The work is a day's: 144 heartbeats per seat (24 h at one per 10 min), here in 4 h (owner decision 2026-11-30).

The run ends after --hours * 3600 / --every heartbeat rounds or at the first failure: the core gone (crash), a heartbeat
whose exact text is not above the agent's input box within 30 s (stuck terminal), or a seat no longer running (lost
session). Each sample is appended to the raw file at once, so `--report FILE` gives the figures of a stopped run too.
Figures (`figures`, pure, tested by tests/scenario/test_measure_soak.py), from a run that planned the 144 rounds:
- soak_clean_hours: work-equivalent hours, 24 x the rounds every seat finished before the first failure / 144 (24 for a
  clean run); only from a run of exactly 20 sessions, the step's size.
- mem_growth_24h_ratio: the worse (larger) of the app's footprint after the 144 rounds over minute 2, and the 24 h
  extrapolation (base + slope x 24 h) / base of its least-squares slope over the samples after hour 1, so a leak that
  grows with time, not work, still shows as a day's; only from a clean run of exactly 5 sessions, its anchor's size.
A run with another count or fewer rounds planned gives neither. Only those reached are written into
docs/measure/manual-<date>.json. Not seen: failures that only wall-clock time brings (sign-in expiry, sleep, day change).

Usage: soak.py --nunchiro BIN [--sessions 5] [--hours 4] [--every 100] [--project-root DIR] [--out FILE]
       soak.py --self-test --nunchiro BIN   (the fixture agent of accuracy.py on a throwaway HOME, 2 seats, 4 min,
                                             4 heartbeat rounds 30 s apart; never written)
       soak.py --report FILE
A seat the core holds for memory pressure is never started with --anyway: the start is retried every 10 min for
--start-within hours, with nothing kept from the held try. Stops only the PIDs it started (the core, and the holders and agents of its own sessions). Stdlib only."""
import argparse, json, os, re, shutil, signal, subprocess, sys, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(ROOT / "scripts/scenario"))
import accuracy as acc  # noqa: E402
import lib  # noqa: E402
import v1b_full  # noqa: E402

BASE_S = 120  # minute 2, the soak bar's base (measurelib.GROWTH_AT)
STEP_SESSIONS, ANCHOR_SESSIONS, DAY_H = 20, 5, 24  # rubric: the step's 20 sessions; the memory anchor's 5; a day
DAY_BEATS = 144  # a day's heartbeats per seat: 24 h at one per 10 min


def rounds_planned(head):
    return round(head["hours"] * 3600 / head["every"])


def slope_ratio(ticks, base):
    """(base + slope x 24 h) / base, slope by least squares over the samples after hour 1; None with fewer than 2."""
    pts = [(l["t"], l["app"]) for l in ticks if l["t"] > 3600]
    if len(pts) < 2:
        return None
    mt, ma = sum(t for t, _ in pts) / len(pts), sum(a for _, a in pts) / len(pts)
    slope = sum((t - mt) * (a - ma) for t, a in pts) / sum((t - mt) ** 2 for t, _ in pts)
    return round((base["app"] + slope * DAY_H * 3600) / base["app"], 3)


def figures(lines):
    """Figures of a run's raw lines (pure): the head, then one line per sample (minute 2, then one per heartbeat round),
    then an end line when it ended."""
    head, ticks = lines[0], [l for l in lines[1:] if "app" in l]
    fail = next((l for l in ticks if not l["core"] or l["lost"] or l["stuck"]), None)
    at = lambda l: round(l["t"] / 3600, 1)  # noqa: E731
    failure = fail and ("core gone (crash)" if not fail["core"] else
                        f"lost session {', '.join(fail['lost'])}" if fail["lost"] else
                        f"stuck terminal {', '.join(fail['stuck'])}") + f" at {at(fail)} h"
    last = ticks[-1] if ticks else None
    base = next((l for l in ticks if l["t"] >= BASE_S), None)
    # rounds every seat finished: the samples after the base, the failing round not counted
    done = max(0, (ticks.index(fail) if fail else len(ticks)) - 1)
    work = round(last["app"] / base["app"], 3) if base and last is not base else None
    by_time = slope_ratio(ticks, base) if base else None
    growth = max((r for r in (work, by_time) if r is not None), default=None)
    full = done >= DAY_BEATS
    clean = round(DAY_H * min(done, DAY_BEATS) / DAY_BEATS, 1)
    written, why = {}, []
    if head["self_test"]:
        why.append("self-test on the fixture agent")
    elif rounds_planned(head) < DAY_BEATS:
        why.append(f"planned {rounds_planned(head)} heartbeats per seat, a day's work is {DAY_BEATS}")
    else:
        if head["sessions"] != ANCHOR_SESSIONS:
            why.append(f"mem_growth_24h_ratio needs exactly {ANCHOR_SESSIONS} sessions, ran {head['sessions']}")
        elif fail:
            why.append(f"mem_growth_24h_ratio: the run failed at {at(fail)} h")
        elif not full or work is None or by_time is None:
            why.append(f"mem_growth_24h_ratio: stopped after {done} of {DAY_BEATS} heartbeats")
        else:
            written["mem_growth_24h_ratio"] = growth
        if head["sessions"] != STEP_SESSIONS:
            why.append(f"soak_clean_hours needs exactly {STEP_SESSIONS} sessions, ran {head['sessions']}")
        elif not fail and not full:
            why.append(f"soak_clean_hours: stopped after {done} of {DAY_BEATS} heartbeats with no failure")
        else:
            written["soak_clean_hours"] = clean
    return dict(clean_hours=clean, rounds=done, failure=failure, growth=growth, growth_work=work, growth_time=by_time,
                samples=len(ticks), written=written, not_written=why,
                app_mib=[(round(l["t"] / 60), round(l["app"] / 2**20, 1)) for l in ticks])


class Held(Exception):
    """The core held a seat for memory pressure (crates/nunchiro-core/src/pressure.rs): nothing measured, try later."""


class Soak:
    def __init__(self, nunchiro, sessions, project_root, self_test):
        self.self_test, self.work = self_test, lib.scenario_home("soak-")
        self.n = str(shutil.copy2(nunchiro, self.work / "nunchiro"))
        self.home = self.work / "h"
        self.home.mkdir(mode=0o700)
        if self_test:
            bin_ = self.work / "bin"
            bin_.mkdir()
            shutil.copy(acc.FAKE, bin_ / "claude")
            os.chmod(bin_ / "claude", 0o700)
            self.env = {"PATH": f"{bin_}:/usr/bin:/bin", "TERM": "xterm-256color", "NUNCHIRO_LOGIN_PATH": "off",
                        "NUNCHIRO_KEYCHAIN": "", "HOME": str(self.home), "NUNCHIRO_HOME": str(self.home),
                        "CLAUDE_CONFIG_DIR": str(self.home / "claude-data")}
            self.project = self.work / "proj"
        else:
            self.env = lib.clean_env({"NUNCHIRO_HOME": str(self.home)})  # the real HOME: the owner's sign-ins
            for key in ("NUNCHIRO_TOKEN", "NUNCHIRO_SESSION", "NUNCHIRO_MACHINE"):
                self.env.pop(key, None)
            self.project = Path(project_root) / ("soak-" + self.work.name[-6:])
        self.project.mkdir(parents=True)
        self.core = subprocess.Popen([self.n, "serve"], env=self.env, stdin=subprocess.DEVNULL,
                                     stdout=open(self.home / "serve.log", "w"), stderr=subprocess.STDOUT)
        acc.until(lambda: (self.home / "core.sock").exists(), 20, "core start")
        self.seats, self.sessions = {}, sessions
        # None of the owner's own MCP servers, once per seat for a day; the fixture reads no MCP config
        self.no_mcp = [] if self_test else ["--", "--strict-mcp-config", "--mcp-config", '{"mcpServers": {}}']

    def cli(self, *args, timeout=60):
        try:
            r = subprocess.run([self.n, *args], env=self.env, capture_output=True, text=True, timeout=timeout)
        except subprocess.TimeoutExpired:
            return -1, "", f"no answer in {timeout} s"
        return r.returncode, r.stdout, r.stderr

    def start(self):
        for i in range(self.sessions):
            label = f"soak-c{i}"
            rc, out, err = self.cli("agent", "start", label, "--kind", "claude", "--project", str(self.project),
                                    "--model", acc.CLAUDE_MODEL, *self.no_mcp, timeout=90)
            if rc and "low on memory" in (err or out):
                raise Held(f"agent start {label}: {(err or out).strip()}")  # the core's memory hold; never --anyway
            if rc:
                raise SystemExit(f"agent start {label}: {err or out}")
            self.seats[label] = json.loads(out.splitlines()[-1])["session"]["id"]
        for label in self.seats:
            def ready(label=label):
                text = self.screen(label)
                if acc.TRUST.search(text):
                    raise SystemExit(f"{label}: a trust dialog shows (never answered here); give a folder Claude trusts")
                return re.search(r"for shortcuts|mode on|context left|^❯ ", text, re.M | re.I)
            acc.until(ready, 120, f"seat {label} ready")

    def screen(self, label):
        rc, out, _ = self.cli("agent", "read", self.seats[label], "--lines", "60", timeout=20)
        return out if rc == 0 else ""

    def heartbeat(self, label, k):
        """True when `reply ok #k` shows above the input box within 30 s; then the turn is waited for."""
        text = f"reply ok #{k}"
        self.cli("agent", "prompt", self.seats[label], text, timeout=30)
        ok = acc.until(lambda: acc.submitted(self.screen(label), text)[0], 30)
        if ok:
            self.cli("agent", "wait", self.seats[label], "--until", "done", "--until", "idle", "--timeout", "120000",
                     timeout=130)
        return ok

    def lost(self):
        rc, out, _ = self.cli("agent", "list", "--json", timeout=20)
        if rc:
            return list(self.seats)
        running = {x["id"] for x in json.loads(out) if x.get("state") == "running"}
        return [label for label, sid in self.seats.items() if sid not in running]

    def parts(self):
        import scorecard
        holders = scorecard.holder_pids(scorecard.ps_args(), ids=set(self.seats.values()))
        return holders, [p for h in holders for p in lib.descendants(h)]

    def sample(self, t, stuck):
        import release as rel
        alive = self.core.poll() is None
        lost = self.lost() if alive else list(self.seats)
        # An agent's short-lived child (a hook process) can end between the listing and the read: `footprint` then
        # prints an error line the parser refuses. List and read again; the third failure ends the run as before.
        for attempt in range(3):
            holders, agents = self.parts()
            try:
                found = rel.footprint(([self.core.pid] if alive else []) + holders + agents)
                break
            except ValueError:
                if attempt == 2:
                    raise
                time.sleep(1)
        app = sum(found.get(p, 0) for p in [self.core.pid, *holders])
        return dict(t=round(t), app=app, agents=sum(found.get(p, 0) for p in agents), holders=len(holders),
                    core=alive, lost=lost, stuck=stuck, load=rel.load())

    def stop(self):
        holders, agents = self.parts()
        for sid in self.seats.values():
            self.cli("session", "close", sid, timeout=30)
        try:
            subprocess.run([self.n, "serve", "stop", "--yes"], env=self.env, capture_output=True, timeout=30)
            self.core.wait(10)
        except subprocess.TimeoutExpired:
            pass
        import release as rel
        rel.kill_pids([self.core.pid, *holders, *agents])  # only this soak's own core, holders and agents
        self.core.wait()


def run(a, raw):
    s = Soak(a.nunchiro, a.sessions, a.project_root, a.self_test)
    def write(line):
        with raw.open("a") as f:
            f.write(json.dumps(line) + "\n")
    began, beats = False, 0
    try:
        s.start()
        version = subprocess.run(["claude", "--version"], env=s.env, capture_output=True, text=True).stdout.strip()
        write(dict(start=time.strftime("%Y-%m-%d %H:%M"), sessions=a.sessions, hours=a.hours, every=a.every,
                   self_test=a.self_test, agent=f"claude {version} --model {acc.CLAUDE_MODEL}", core_pid=s.core.pid,
                   home=str(s.home), project=str(s.project)))
        began = True
        t0, k, rounds = time.monotonic(), 0, 0
        due = BASE_S
        while True:
            time.sleep(max(0, due - (time.monotonic() - t0)))
            stuck = []
            if due > BASE_S:
                rounds += 1
                for label in s.seats:
                    beats += 1
                    if not s.heartbeat(label, k):
                        stuck.append(label)
                    k += 1
            line = s.sample(time.monotonic() - t0, stuck)
            write(line)
            if not line["core"] or line["lost"] or stuck or rounds >= rounds_planned(vars(a)):
                break
            due += a.every
    finally:
        try:
            s.stop()
        finally:
            if began:
                write(dict(end=time.strftime("%Y-%m-%d %H:%M"), heartbeats=beats))
            shutil.rmtree(s.work, ignore_errors=True)


def report(raw, out=None, home=lib.HOME):
    lines = [json.loads(l) for l in raw.read_text().splitlines() if l.strip()]
    f = figures(lines)
    print(json.dumps(f, indent=1))
    head, ticks = lines[0], [l for l in lines[1:] if "app" in l]
    end = {}
    for l in lines:
        if "end" in l:
            end.update(l)  # the run's own end line, then the guard's
    # The guard's stored lines are read again with today's rule, so a run that ended before a writer was ruled
    # another program's (v1b_full.FOREIGN_PATHS) keeps its figures; any line left is a config change: nothing is written.
    stored = end.get("guard_problems")
    problems = [l for l in stored or [] if not v1b_full.foreign_line(l, acc.guard_ours(), home)]
    dropped = [l for l in stored or [] if l not in problems]
    guard = "not recorded" if stored is None else "clean"
    if dropped:
        guard = (f"clean, guard re-read from the raw file: {len(dropped)} stored lines are another program's writes under "
                 f"{', '.join(v1b_full.FOREIGN_PATHS)} ({'; '.join(dropped[:3])}{' ...' if len(dropped) > 3 else ''})")
        print(f"guard re-read: dropped {len(dropped)} lines under {', '.join(v1b_full.FOREIGN_PATHS)}")
    if problems:
        print("not written: config guard: " + "; ".join(problems))
    elif f["written"]:
        import scorecard
        base = next(l for l in ticks if l["t"] >= BASE_S)
        scorecard.write_manual(out, f["written"], (
            f"soak.py {head['start']} to {end.get('end', 'not ended')}: {head['sessions']} real seats ({head['agent']}) on an "
            f"RC core with its own NUNCHIRO_HOME, a heartbeat round every {head['every']} s ({end.get('heartbeats')} sent, {f['rounds']} rounds of {DAY_BEATS}); "
            f"failure: {f['failure'] or 'none'}; work-equivalent clean hours {f['clean_hours']}; footprint of core + holders "
            f"minute 2 {round(base['app'] / 2**20, 1)} MiB, end {round(ticks[-1]['app'] / 2**20, 1)} MiB (ratio "
            f"{f['growth_work']}, 24 h slope extrapolation {f['growth_time']}, the worse {f['growth']}); the agents' "
            f"own {round(base['agents'] / 2**20, 1)} to {round(ticks[-1]['agents'] / 2**20, 1)} MiB; config guard: "
            f"{guard}; raw {raw.name}"))
    else:
        print("not written: " + "; ".join(f["not_written"]))
    return f


def main(argv=None):
    ap = argparse.ArgumentParser(prog="soak", description="the soak (a day's work in 4 h); see docs/measure/rubric.md")
    ap.add_argument("--nunchiro", help="an RC nunchiro (NUNCHIRO_BUILD=1 cargo build --release -p nunchiro)")
    ap.add_argument("--sessions", type=int, default=ANCHOR_SESSIONS)
    ap.add_argument("--hours", type=float, default=4)
    ap.add_argument("--every", type=int, default=100)
    ap.add_argument("--project-root", help="a folder here that Claude already trusts (default: lib.TRUSTED_CWD)")
    ap.add_argument("--start-within", type=float, default=8, help="hours to keep retrying a start the core holds "
                    "for memory pressure, every 10 min (default 8)")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--report", help="the figures of a raw file")
    ap.add_argument("--raw", help="the raw file (default docs/measure/soak-<date>.jsonl, a self-test's in .scratch)")
    ap.add_argument("--out", help="the manual file (default docs/measure/manual-<date>.json)")
    a = ap.parse_args(argv)
    if a.report:
        return report(Path(a.report), a.out)
    if not a.nunchiro:
        ap.error("--nunchiro is required")
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))  # a stop still closes the seats and the core
    if a.self_test:
        a.sessions, a.hours, a.every = 2, 2 / 60, 30  # 4 rounds, about 4 min
    else:
        import release as rel
        free = rel.memory_free_pct()
        if free is not None and free < 25:
            raise SystemExit(f"memory free {free} % (< 25 %): not starting {a.sessions} real seats")
        a.project_root = a.project_root or lib.TRUSTED_CWD
        Path(a.project_root).mkdir(parents=True, exist_ok=True)
    stamp = time.strftime("%Y-%m-%d")
    raw = Path(a.raw) if a.raw else (ROOT / ".scratch" / f"soak-selftest-{time.strftime('%H%M%S')}.jsonl" if a.self_test
                                     else ROOT / "docs/measure" / f"soak-{stamp}.jsonl")
    raw.parent.mkdir(parents=True, exist_ok=True)
    def attempts():
        until = time.monotonic() + a.start_within * 3600
        while True:
            try:
                return run(a, raw)
            except Held as e:
                if time.monotonic() > until:
                    raise SystemExit(f"{e}; still held after {a.start_within} h, nothing measured")
                print(f"{time.strftime('%H:%M')} {e}; retrying in 10 min", flush=True)
                time.sleep(600)
    if a.self_test:
        attempts()
    else:
        problems = acc.guarded(attempts)[1]
        with raw.open("a") as f:
            f.write(json.dumps(dict(end=time.strftime("%Y-%m-%d %H:%M"), guard_problems=problems)) + "\n")
    print(f"raw samples: {raw}")
    return report(raw, a.out if not a.self_test else os.devnull)


if __name__ == "__main__":
    main()
