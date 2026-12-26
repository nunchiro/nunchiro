"""scripts/ram-tmp.py: a command with its temporary folder on a RAM disk. The tests use a false hdiutil, diskutil, lsof
and sysctl (one program with its state in a file), so they make no disk; the process list is the real one of macOS.
What they hold above all: the script detaches only a disk that is surely its own and that nobody uses, never with
force; a red command stays red with its own exit code; a green one on a full disk is not green; the command runs once.
The class Real makes a real disk of 64 MB."""
import fcntl
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / "scripts/ram-tmp.py"
IMAGE = "ram://4194304"
LEFT = "nunchiro-ram-0123abcd"
# Runs the script with other tools and a short clock. The script itself has no variable for these: a variable could
# point its detach at another program.
DRIVER = """
import importlib.util, os, sys
spec = importlib.util.spec_from_file_location("ram_tmp", {script!r})
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
fake = {fake!r}
m.PLATFORM, m.LIMIT, m.PAUSE, m.LOOK, m.CRITICAL_S = "darwin", 3, 0.05, 0.05, 0.4
m.SELF = [sys.executable, "-B", os.path.abspath(__file__)]
m.HDIUTIL, m.DISKUTIL, m.LSOF, m.SYSCTL = [fake + "/" + n for n in ("hdiutil", "diskutil", "lsof", "sysctl")]
m.user_folder = lambda: {base!r}
m.free_mb = lambda place: int(open(fake + "/free").read())
sys.exit(m.main(sys.argv[1:]))
"""
FAKE = r"""#!{python} -B
import fcntl, json, os, plistlib, sys, time
here = os.path.dirname(os.path.abspath(__file__))
tool, args = os.path.basename(sys.argv[0]), sys.argv[1:]
guard = open(here + "/guard", "w")
fcntl.flock(guard, fcntl.LOCK_EX)
with open(here + "/state") as f:
    s = json.load(f)
with open(here + "/calls", "a") as f:
    f.write(" ".join([tool] + args) + "\n")
def save():
    with open(here + "/state", "w") as f:
        json.dump(s, f)
def end(code=0, text=""):
    save()
    sys.stdout.write(text)
    sys.exit(code)
def plist(value):
    save()
    sys.stdout.flush()
    plistlib.dump(value, sys.stdout.buffer)
    sys.exit(0)
if args[0] in s["fail"] or " ".join(args[:2]) in s["fail"]:
    end(1, "failed")
if args[0] == s.get("slow"):
    fcntl.flock(guard, fcntl.LOCK_UN)
    time.sleep(20)
    sys.exit(1)
disks = s["disks"]
if tool == "sysctl":
    with open(here + "/memory") as f:  # pressure, free memory in percent, swap in MB
        end(0, "%s\n%s\ntotal = 4096.00M  used = %s.25M  free = 9.00M  (encrypted)\n" % tuple(f.read().split()))
if tool == "lsof":
    end(0, "p77\ncbusy-program\np78\ncbusy-program\n")
if tool == "hdiutil" and args[0] == "attach":
    n = max([4] + [int(d["dev"][4:]) for d in disks]) + 2
    disks.append(dict(dev="disk%d" % n, image=args[-1], uid=os.getuid(), name=None, at=None))
    end(0, "/dev/disk%d          \t\n" % n)
if tool == "hdiutil" and args[0] == "info":
    plist(dict(images=[{{"image-path": d["image"], "owner-uid": d["uid"], "system-entities": [{{"dev-entry": "/dev/" + d["dev"]}}]}} for d in disks]))
if tool == "hdiutil" and args[0] == "detach":
    if s["busy"] > 0:
        s["busy"] -= 1
        if s.get("swap"):
            disks[0].update(s["swap"])
        end(16, "hdiutil: couldn't unmount: Resource busy")
    s["disks"] = [d for d in disks if d["at"] != args[1]]
    end(0 if len(s["disks"]) < len(disks) else 1)
def volume(d):
    return "disk%ds1" % (int(d["dev"][4:]) + 1)
if args[:2] == ["apfs", "create"]:
    for d in disks:
        if "/dev/" + d["dev"] == args[2]:
            d["name"], d["at"] = args[3], "/Volumes/" + args[3]
    end()
if args[:2] == ["apfs", "list"]:
    plist(dict(Containers=[dict(PhysicalStores=[dict(DeviceIdentifier=d["dev"] + "s1")], Volumes=[dict(DeviceIdentifier=volume(d), Name=d["name"])]) for d in disks if d["name"]]))
if args[0] == "unmount":
    for d in disks:
        if d["name"] and args[1] in (volume(d), "/dev/" + volume(d)):
            d["at"] = None
    end()
if args[0] == "mount":
    for d in disks:
        if d["name"] and args[-1] in (volume(d), "/dev/" + volume(d)):
            d["at"], d["options"] = args[args.index("-mountPoint") + 1], args
    end()
if args[:2] == ["info", "-plist"]:
    for d in disks:
        if d["at"] == args[2] or d.get("answers_for") == args[2]:
            plist(dict(VolumeName=d["name"], MountPoint=d["at"], DeviceIdentifier=volume(d), APFSPhysicalStores=[dict(APFSPhysicalStore=d["dev"] + "s1")]))
    plist(dict(VolumeName="Data", MountPoint="/System/Volumes/Data", DeviceIdentifier="disk3s5", APFSPhysicalStores=[dict(APFSPhysicalStore="disk0s2")]))
end(2, "the false tool does not know " + " ".join(args))
"""


class Fake(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory(prefix="ram-tmp-")
        self.addCleanup(folder.cleanup)
        self.addCleanup(lambda: self.place.is_dir() and self.place.chmod(0o700))
        root = Path(folder.name).resolve()
        self.base, self.fake, self.old = root / "T", root / "fake", root / "old"
        self.place, self.lock = self.base / "rt", self.base / "nunchiro-rt.lock"
        for d in (self.base, self.fake, self.old):
            d.mkdir()
        for tool in ("hdiutil", "diskutil", "lsof", "sysctl"):
            (self.fake / tool).write_text(FAKE.format(python=sys.executable))
            (self.fake / tool).chmod(0o755)
        (self.fake / "calls").write_text("")
        (self.fake / "free").write_text("1500")
        (self.fake / "memory").write_text("1 75 2985")
        self.driver = root / "driver.py"
        self.driver.write_text(DRIVER.format(script=str(SCRIPT), fake=str(self.fake), base=str(self.base)))
        self.state(disks=[], fail=[], busy=0)
        self.env = {k: v for k, v in os.environ.items() if not k.startswith(("NUNCHIRO_", "RAM_TMP_"))}
        self.env["TMPDIR"] = str(self.old)

    def state(self, **change):
        f = self.fake / "state"
        now = json.loads(f.read_text()) if f.exists() else {}
        f.write_text(json.dumps({**now, **change}))

    def disks(self):
        """The false tools rewrite the state while a test reads it, so the read takes their lock."""
        with open(self.fake / "guard", "w") as guard:
            fcntl.flock(guard, fcntl.LOCK_EX)
            return json.loads((self.fake / "state").read_text())["disks"]

    def calls(self, start=""):
        return [c for c in (self.fake / "calls").read_text().splitlines() if c.startswith(start)]

    def left(self, **change):
        """The disk of an earlier run that ended without removing it, and its name in the lock file."""
        self.lock.write_text(LEFT)
        disk = {"dev": "disk6", "image": IMAGE, "uid": os.getuid(), "name": LEFT, "at": str(self.place), **change}
        self.state(disks=[disk])
        return disk

    def start(self, *command, **env):
        return subprocess.Popen([sys.executable, "-B", str(self.driver), *command], env={**self.env, **env},
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def run_it(self, script='echo "at $TMPDIR"', **env):
        p = self.start("sh", "-c", script, **env)
        self.out, self.err = p.communicate(timeout=60)
        return p.returncode

    def on_ram_disk(self):
        self.assertEqual(self.run_it(), 0, self.err)
        self.assertEqual(self.out, f"at {self.place}/\n", self.err)

    def on_normal_disk(self, code=0, reason=""):
        """The command ran once, with the old folder and its own exit code, and one line says why."""
        self.assertEqual(self.run_it('echo "at $TMPDIR"; exit ' + str(code)), code, self.err)
        self.assertEqual(self.out, f"at {self.old}\n")
        lines = [l for l in self.err.splitlines() if "normal disk" in l]
        self.assertEqual(len(lines), 1, self.err)
        self.assertIn(reason, lines[0])

    def until(self, what, done):
        end = time.monotonic() + 20
        while not done():
            self.assertLess(time.monotonic(), end, "never: " + what)
            time.sleep(0.02)

    def put(self, name, text):
        """Shell words that give a false tool a new answer in one step."""
        return f"echo {text} > {self.fake}/new; mv {self.fake}/new {self.fake}/{name}; "


class Use(Fake):
    def test_the_command_runs_on_a_hidden_disk_that_is_gone_afterwards(self):
        self.assertEqual(self.run_it(f'echo "at $TMPDIR, disk $NUNCHIRO_DISK_TMPDIR"; cat {self.fake}/state; exit 3'), 3, self.err)
        said, state = self.out.split("\n", 1)
        self.assertEqual(said, f"at {self.place}/, disk {self.old}")
        [disk] = json.loads(state)["disks"]
        self.assertEqual((disk["image"], disk["at"]), (IMAGE, str(self.place)))
        self.assertIn("nobrowse", disk["options"], "Finder and Spotlight leave it alone")
        self.assertEqual(self.disks(), [])
        self.assertEqual(self.calls("hdiutil detach"), [f"hdiutil detach {self.place}"], "by its place: a number can name another disk later")

    def test_each_run_gives_its_disk_a_new_name(self):
        names = set()
        for _ in range(2):
            self.run_it(f"cat {self.fake}/state")
            [disk] = json.loads(self.out)["disks"]
            self.assertEqual(disk["name"], self.lock.read_text())
            names.add(disk["name"])
        self.assertEqual(len(names), 2)

    def test_the_last_line_tells_fill_memory_pressure_and_swap(self):
        self.run_it("sleep 0.3; " + self.put("memory", "2 40 3100") + "sleep 0.4; " + self.put("memory", "1 75 3000") + "sleep 0.3")
        self.assertIn("highest fill 548 of 2048 MB, lowest free memory 40 %, highest pressure 2, swap 2985 MB at the start and 3100 MB at most", self.err)

    def test_the_switch_turns_it_off(self):
        self.env["NUNCHIRO_RAM_TMP"] = "off"
        self.on_normal_disk(4, "NUNCHIRO_RAM_TMP")
        self.assertEqual(self.calls(), [])

    def test_an_empty_switch_is_not_off(self):
        self.env["NUNCHIRO_RAM_TMP"] = ""
        self.on_ram_disk()

    def test_a_stopped_run_ends_its_command_and_removes_the_disk(self):
        p = self.start("sh", "-c", f"trap 'echo told; exit 9' TERM; echo go; while [ -d {self.old} ]; do sleep 0.05; done")
        self.assertEqual(p.stdout.readline(), "go\n")
        p.send_signal(signal.SIGTERM)
        out, err = p.communicate(timeout=60)
        self.assertEqual((out, p.returncode, self.disks()), ("told\n", 9, []), err)

    def test_a_command_ended_by_a_signal_gives_128_and_its_number(self):
        self.assertEqual(self.run_it("kill -9 $$"), 137)
        self.assertEqual(self.disks(), [])

    def test_a_command_that_does_not_exist_leaves_no_disk(self):
        p = self.start("/no/such/program")
        p.communicate(timeout=60)
        self.assertEqual((p.returncode, self.disks()), (127, []))


class NormalDisk(Fake):
    def test_no_disk_can_be_made(self):
        self.state(fail=["attach"])
        self.on_normal_disk(5, "attach")

    def test_a_tool_that_hangs(self):
        self.state(slow="attach")
        self.on_normal_disk(0, "attach")

    def test_too_little_memory_or_no_normal_pressure(self):
        for memory, reason in (("1 44 0", "44 %"), ("2 75 0", "pressure 2"), ("? 75 0", "memory")):
            with self.subTest(memory):
                (self.fake / "memory").write_text(memory)
                self.on_normal_disk(0, reason)
        self.assertEqual(self.calls("hdiutil attach"), [])

    def test_not_macos(self):
        self.driver.write_text(self.driver.read_text().replace('"darwin", 3', '"linux", 3'))
        self.on_normal_disk(0, "macOS")

    def test_a_second_run_at_the_same_time(self):
        p = self.start("sh", "-c", f'echo "at $TMPDIR"; while [ -d {self.old} ] && [ ! -e {self.old}/end ]; do sleep 0.05; done')
        self.assertEqual(p.stdout.readline(), f"at {self.place}/\n")
        self.on_normal_disk(3, "another run")
        self.assertEqual(len(self.disks()), 1)
        (self.old / "end").touch()
        p.communicate(timeout=60)
        self.assertEqual((p.returncode, self.disks()), (0, []))

    def test_a_place_that_is_a_link_is_not_used(self):
        (self.old / "x").mkdir()
        self.place.symlink_to(self.old / "x")
        self.on_normal_disk(0, "folder")
        self.assertEqual(self.calls("hdiutil"), [])

    def test_a_place_with_files_is_not_used(self):
        self.place.mkdir()
        (self.place / "file").write_text("x")
        self.on_normal_disk(0, "not empty")
        self.assertEqual(self.calls("hdiutil attach"), [])
        self.assertEqual((self.place / "file").read_text(), "x")

    def test_a_lock_file_that_is_a_link_is_not_used(self):
        self.lock.symlink_to(self.old / "x")
        self.on_normal_disk()
        self.assertFalse((self.old / "x").exists())


class ExitCode(Fake):
    def test_a_green_command_on_a_disk_that_was_nearly_full_is_not_green(self):
        fill = self.put("free", 10) + "sleep 0.5; " + self.put("free", 1500) + "sleep 0.3; echo ran; exit "
        for code, out in ((0, 75), (100, 100), (1, 1)):
            with self.subTest(code):
                self.assertEqual(self.run_it(fill + str(code)), out, self.err)
                self.assertIn("THE RAM DISK WAS NEARLY FULL", self.err)
                self.assertEqual(self.out, "ran\n", "the command runs once: a second run could hide a real fault")

    def test_with_room_each_code_stays_as_it_is(self):
        for code in (0, 1, 75, 100, 101):
            self.assertEqual(self.run_it(f"sleep 0.2; exit {code}"), code)
            self.assertNotIn("FULL", self.err)

    def test_critical_pressure_that_lasts_ends_the_command(self):
        for code, out in ((9, 9), (0, 75)):
            with self.subTest(code):
                (self.fake / "memory").write_text("1 75 2985")
                script = f"trap 'echo told; exit {code}' TERM; " + self.put("memory", "4 5 4000") + f"while [ -d {self.old} ]; do sleep 0.05; done"
                self.assertEqual(self.run_it(script), out, self.err)
                self.assertEqual((self.out, self.disks()), ("told\n", []))
                self.assertIn("critical", self.err)

    def test_a_short_peak_or_a_warning_does_not_end_it(self):
        peak = self.put("memory", "4 5 4000") + "sleep 0.15; " + self.put("memory", "2 30 4000") + "sleep 0.8; echo end"
        self.assertEqual(self.run_it(peak), 0, self.err)
        self.assertEqual(self.out, "end\n")
        self.assertEqual(len([l for l in self.err.splitlines() if "warning" in l]), 1, self.err)


class OnlyItsOwn(Fake):
    def test_a_disk_that_an_earlier_run_left_is_removed_first(self):
        self.left()
        self.on_ram_disk()
        calls = self.calls("hdiutil")
        self.assertLess(calls.index(f"hdiutil detach {self.place}"), calls.index("hdiutil attach -nomount " + IMAGE))
        self.assertEqual(self.disks(), [])

    def test_a_disk_that_differs_in_one_fact_is_never_touched(self):
        place = str(self.place)
        for what, change in {"name": {"name": "nunchiro-ram-89abcdef"}, "owner": {"uid": os.getuid() + 1}, "image": {"image": "/Users/x/work.dmg"},
                             "size": {"image": "ram://2048"}, "place": {"at": place + "x", "answers_for": place}}.items():
            with self.subTest(what):
                (self.fake / "calls").write_text("")
                other = self.left(**change)
                self.on_normal_disk(6)
                self.assertEqual(self.disks(), [other])
                self.assertEqual([c for c in self.calls() if re.search(r" (attach|detach|create|mount|unmount) ", c)], [])

    def test_a_disk_without_a_name_in_the_lock_file_is_never_touched(self):
        disk = self.left()
        self.lock.write_text("")
        self.on_normal_disk()
        self.assertEqual((self.disks(), self.calls("hdiutil detach")), ([disk], []))

    def test_a_busy_disk_is_tried_again(self):
        self.state(busy=2)
        self.on_ram_disk()
        self.assertEqual((len(self.calls("hdiutil detach")), self.disks()), (3, []))

    def test_a_disk_that_stays_busy_stays_mounted_with_the_code_of_the_command(self):
        for code in (3, 0):
            with self.subTest(code):
                self.state(busy=5, disks=[])
                self.assertEqual(self.run_it(f"exit {code}"), code)
                self.assertEqual(len(self.disks()), 1)
                self.assertEqual(len([l for l in self.err.splitlines() if "busy-program (77)" in l]), 1, self.err)
        self.on_ram_disk()  # nobody uses it now
        self.assertEqual(self.disks(), [])

    def test_a_left_disk_that_is_in_use_is_not_used_by_the_next_run(self):
        disk = self.left()
        self.state(busy=99)
        self.on_normal_disk(4, "earlier run")
        self.assertEqual(self.disks(), [disk])

    def test_all_facts_are_read_again_directly_before_each_try(self):
        self.state(busy=99)
        self.run_it()
        calls = self.calls()
        tries = [i for i, c in enumerate(calls) if c.startswith("hdiutil detach")]
        self.assertEqual(len(tries), 5)
        for i in tries:
            self.assertEqual(calls[i - 2:i], [f"diskutil info -plist {self.place}", "hdiutil info -plist"])

    def test_a_disk_that_changes_between_two_tries_is_not_touched_again(self):
        self.state(busy=1, swap={"name": "Backup"})
        self.assertEqual(self.run_it("exit 3"), 3)
        self.assertEqual(len(self.calls("hdiutil detach")), 1)
        self.assertEqual([d["name"] for d in self.disks()], ["Backup"])
        self.assertIn("not removed", self.err)

    def test_a_half_made_disk_stays_is_named_and_no_second_one_is_made(self):
        for step in ("apfs create", "mount"):
            with self.subTest(step):
                self.state(fail=[step], disks=[])
                (self.fake / "calls").write_text("")
                self.on_normal_disk(0, step)
                self.assertIn("/dev/disk6", self.err)
                self.assertEqual(self.calls("hdiutil detach"), [])
                self.state(fail=[])
                self.on_normal_disk(0, "/dev/disk6")
                self.assertEqual(len(self.calls("hdiutil attach")), 1)

    def test_the_script_has_no_force_and_removes_no_file(self):
        text = SCRIPT.read_text()
        for word in ("-force", "shutil", "rmtree", "unlink", "rmdir", "os.remove", "removedirs", "/bin/rm", '"rm"', "truncate", "erase", "SIGKILL"):
            self.assertNotIn(word, text)

    def test_no_variable_chooses_the_place_the_size_or_the_tools(self):
        read = set(re.findall(r"environ(?:\.get)?[\[(]\"([A-Z_]+)\"", SCRIPT.read_text()))
        self.assertEqual(read, {"NUNCHIRO_RAM_TMP", "TMPDIR"})


class Programs(Fake):
    """The disk stays as long as a program of the run lives, also one that has no file open on it at that moment."""

    def test_after_a_kill_the_disk_stays_until_the_command_has_ended(self):
        p = self.start("sh", "-c", f'echo go; i=0; while [ -d {self.old} ] && [ ! -e {self.old}/end ]; do i=$((i+1)); echo $i >> "$TMPDIR/log"; sleep 0.02; done; echo last >> "$TMPDIR/log"')
        self.assertEqual(p.stdout.readline(), "go\n")
        p.kill()
        p.wait()
        log = self.place / "log"
        for _ in range(3):
            before = len(log.read_text().splitlines())
            self.until("the command writes on", lambda: len(log.read_text().splitlines()) > before + 5)
            self.assertEqual((len(self.disks()), self.calls("hdiutil detach")), (1, []))
        self.on_normal_disk(0, "another run")
        (self.old / "end").touch()
        self.until("the disk is gone", lambda: self.disks() == [])
        lines = log.read_text().splitlines()
        self.assertEqual(lines, [str(n) for n in range(1, len(lines))] + ["last"], "the command lost nothing")
        p.stdout.close()
        p.stderr.close()

    def leave_one(self, then):
        """The command starts a program in a session of its own, as the tests start a core, and goes on with then."""
        child = f"import os, time\nwhile os.path.isdir({str(self.old)!r}) and not os.path.exists({str(self.old / 'end')!r}): time.sleep(0.05)"
        start = f"import subprocess, sys; subprocess.Popen([sys.executable, '-c', {child!r}], start_new_session=True, stdout=-3, stderr=-3)"
        (self.old / "start.py").write_text(start)
        self.addCleanup((self.old / "end").touch)
        return f"{sys.executable} {self.old}/start.py; {then}"

    def test_after_a_kill_the_disk_stays_for_a_program_that_left_its_parent(self):
        p = self.start("sh", "-c", self.leave_one("echo go"))
        self.assertEqual(p.stdout.readline(), "go\n")
        p.kill()
        p.wait()
        time.sleep(0.6)
        self.assertEqual((len(self.disks()), self.calls("hdiutil detach")), (1, []))
        (self.old / "end").touch()
        self.until("the disk is gone", lambda: self.disks() == [])
        p.stdout.close()
        p.stderr.close()

    def test_a_program_that_outlives_the_command_keeps_the_disk_for_the_next_start(self):
        self.assertEqual(self.run_it(self.leave_one("exit 3")), 3)
        self.assertRegex(self.err, r"stays.* in use by .*\(\d+\)")
        self.assertEqual((len(self.disks()), self.calls("hdiutil detach")), (1, []))
        self.on_normal_disk(0, "earlier run")
        (self.old / "end").touch()
        time.sleep(0.3)
        self.on_ram_disk()
        self.assertEqual(self.disks(), [])


if sys.platform == "darwin":

    class Real(unittest.TestCase):
        """Real disks of 64 MB at a place of their own (r9), so they never meet a disk in use."""

        def test_a_real_disk_is_made_filled_and_removed(self):
            with tempfile.TemporaryDirectory(prefix="ram-tmp-") as folder:
                driver = Path(folder) / "driver.py"
                driver.write_text(f"""
import importlib.util, os, sys
spec = importlib.util.spec_from_file_location("ram_tmp", {str(SCRIPT)!r})
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
m.SIZE_MB, m.PLACE, m.FULL_MB, m.MIN_FREE_PERCENT, m.MAX_PRESSURE = 64, "r9", 8, 0, 4
m.SELF = [sys.executable, "-B", os.path.abspath(__file__)]
sys.exit(m.main(sys.argv[1:]))
""")
                look = 'cd "$TMPDIR" && pwd -P && echo x > file && cat file && df -m . | tail -1; exit 3'
                fill = 'dd if=/dev/zero of="$TMPDIR/big" bs=1m count=200 2>/dev/null; sleep 1.5; exit 0'
                runs = [subprocess.run([sys.executable, "-B", str(driver), "sh", "-c", c], capture_output=True, text=True, timeout=120) for c in (look, fill)]
            place = os.path.join(os.path.realpath(os.confstr(65537)), "r9")
            self.assertEqual(runs[0].returncode, 3, runs[0].stderr)
            self.assertEqual(runs[0].stdout.splitlines()[:2], [place, "x"], runs[0].stderr)
            self.assertEqual(runs[1].returncode, 75, runs[1].stderr)
            self.assertFalse(os.path.ismount(place))
            self.assertNotIn("ram://131072", subprocess.run(["hdiutil", "info"], capture_output=True, text=True).stdout)
            with self.assertRaises(PermissionError):
                open(os.path.join(place, "file"), "w")


if __name__ == "__main__":
    unittest.main()
