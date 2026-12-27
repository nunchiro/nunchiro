#!/usr/bin/env python3
"""Usage: python3 scripts/ram-tmp.py COMMAND [ARGS...]    runs COMMAND with TMPDIR on a RAM disk, else on the normal one.
NUNCHIRO_RAM_TMP=off switches it off; NUNCHIRO_DISK_TMPDIR names the normal folder. Exit code: the command's, or 75 when
that is 0 but the disk was nearly full or memory pressure ended it. A second process of this script removes the disk.
Limits: a child with a hidden or empty environment that left its parent counts only with a file open there. A disk that
gets the number of our new one between the last look and `apfs create` would be formatted."""
import fcntl
import os
import plistlib
import re
import secrets
import signal
import stat
import subprocess
import sys
import time

SIZE_MB = 2048
FULL_MB = 64
MIN_FREE_PERCENT = 45
CRITICAL_S, KILL_S, GIVE_UP_S = 10, 30, 1800
PLACE, LOCK = "r", "nunchiro-rt.lock"  # the place is beside T: no path gets longer, a socket has 103 characters at most
LOOK, PAUSE, TRIES, LIMIT = 0.5, 1, 5, 20
PLATFORM = sys.platform
HDIUTIL, DISKUTIL, LSOF, SYSCTL, PS = "/usr/bin/hdiutil", "/usr/sbin/diskutil", "/usr/sbin/lsof", "/usr/sbin/sysctl", "/bin/ps"
SELF = [sys.executable, "-B", os.path.abspath(__file__)]
MARK = "RAM_TMP_RUN"
got, child = [], []  # signals; the command


class Problem(Exception):
    pass


def say(text):
    try:
        print("ram-tmp: " + text, file=sys.stderr, flush=True)
    except OSError:
        pass


def tool(*command):
    what = " ".join([os.path.basename(command[0]), *command[1:3]])
    try:
        p = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, timeout=LIMIT, start_new_session=True)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise Problem(f"{what}: {e}")
    if p.returncode:
        raise Problem(f"{what}: exit {p.returncode} {' '.join((p.stderr + p.stdout).decode(errors='replace').split())[:200]}")
    return p.stdout


def plist(*command):
    try:
        return plistlib.loads(tool(*command))
    except (ValueError, plistlib.InvalidFileException) as e:
        raise Problem(f"{command[0]}: {e}")


def user_folder():
    path = os.confstr(65537)  # _CS_DARWIN_USER_TEMP_DIR
    if not os.path.realpath(path).startswith("/private/var/folders/") or os.stat(path).st_uid != os.getuid():
        raise Problem(f"{path} is not the user's temporary folder")
    return path


def free_mb(place):
    s = os.statvfs(place)
    return s.f_bavail * s.f_frsize >> 20


def memory():
    text = tool(SYSCTL, "-n", "kern.memorystatus_vm_pressure_level", "kern.memorystatus_level", "vm.swapusage").decode()
    m = re.fullmatch(r"(\d+)\n(\d+)\n.*used = (\d+).*\n", text)
    if not m:
        raise Problem("the memory cannot be read")
    return tuple(map(int, m.groups()))


def programs(name, root=None):
    table = {}
    try:
        for line in tool(PS, "-E", "-ww", "-x", "-o", "pid=,ppid=,command=").decode(errors="replace").splitlines():
            pid, ppid, command = (line.split(None, 2) + ["", "", ""])[:3]
            if pid.isdigit() and ppid.isdigit():
                table[int(pid)] = int(ppid), command
    except Problem as e:
        return {0: str(e)}  # as in use
    found = {pid for pid, (_, command) in table.items() if pid == root or f" {MARK}={name} " in command + " "}
    while True:
        more = {pid for pid, (ppid, _) in table.items() if ppid in found} - found
        if not more:
            return {pid: os.path.basename(table[pid][1].split()[0]) for pid in found}
        found |= more


def images():
    return [{e.get("dev-entry") for e in i.get("system-entities", [])} for i in plist(HDIUTIL, "info", "-plist").get("images", [])
            if i.get("image-path") == f"ram://{SIZE_MB * 2048}" and i.get("owner-uid") == os.getuid()]


def whole(device):
    return "/dev/" + re.sub(r"(?<=\d)s\d+$", "", device)


class Disk:
    def __init__(self, lock=None):
        base = os.path.realpath(user_folder())
        self.place, self.lock = os.path.join(os.path.dirname(base), PLACE), lock
        if lock is None:
            self.lock = os.open(os.path.join(base, LOCK), os.O_RDWR | os.O_CREAT | os.O_NOFOLLOW, 0o600)
            try:
                fcntl.flock(self.lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                raise Problem("another run has the RAM disk")
            s = os.fstat(self.lock)
            if not stat.S_ISREG(s.st_mode) or s.st_uid != os.getuid() or s.st_nlink != 1 or s.st_size != (21 if self.name() else 0):
                raise Problem("the lock file is not one of this script")

    def name(self):
        name = os.pread(self.lock, 21, 0).decode(errors="replace")
        return name if re.fullmatch(r"nunchiro-ram-[0-9a-f]{8}", name) else None

    def mounted(self):
        try:
            info = plist(DISKUTIL, "info", "-plist", self.place)
        except Problem:
            return None
        return info if info.get("MountPoint") == self.place else None

    def fits(self, info):
        stores = [whole(s.get("APFSPhysicalStore", "")) for s in info.get("APFSPhysicalStores", [])]
        return (self.name() is not None and info.get("VolumeName") == self.name()
                and len(stores) == 1 and any(stores[0] in i for i in images()))

    def ours(self):
        info = self.mounted()
        try:
            return info is not None and os.path.realpath(self.place) == self.place and self.fits(info)
        except Problem:
            return False

    def prepare(self):
        if not os.path.lexists(self.place):
            os.mkdir(self.place, 0o500)  # no writes when no disk is on it
        s = os.lstat(self.place)
        if not stat.S_ISDIR(s.st_mode) or s.st_uid != os.getuid():
            raise Problem(f"{self.place} is not a folder of this user")
        if self.ours() and not self.remove():
            raise Problem("the disk of an earlier run is still there")
        if self.mounted() or os.path.ismount(self.place) or os.listdir(self.place):
            raise Problem(f"{self.place} is not empty")
        if stat.S_IMODE(os.lstat(self.place).st_mode) != 0o500:
            raise Problem(f"{self.place} is not made by this script")
        left = [sorted(filter(None, i))[:1] for i in images()]
        if left:
            raise Problem(f"a RAM disk that no run finished is there: {left}, see hdiutil info")
        os.pwrite(self.lock, f"nunchiro-ram-{secrets.token_hex(4)}".encode(), 0)

    def make(self):
        device = tool(HDIUTIL, "attach", "-nomount", f"ram://{SIZE_MB * 2048}").decode().strip()
        try:
            if not re.fullmatch(r"/dev/disk\d+", device) or {device} not in images():
                raise Problem("hdiutil attach gave no empty RAM disk")
            tool(DISKUTIL, "apfs", "create", device, self.name())
            volumes = [v["DeviceIdentifier"] for c in plist(DISKUTIL, "apfs", "list", "-plist")["Containers"]
                       if device in [whole(s["DeviceIdentifier"]) for s in c["PhysicalStores"]] for v in c["Volumes"]]
            for step in ["unmount"], ["mount", "nobrowse", "-mountPoint", self.place]:
                if len(volumes) != 1 or not self.fits(plist(DISKUTIL, "info", "-plist", *volumes)):
                    raise Problem("the new volume is not surely ours")
                tool(DISKUTIL, *step, *volumes)
            if not self.ours():
                raise Problem("the new disk is not at its place")
            os.chmod(self.place, 0o700)
        except (Problem, OSError, KeyError) as e:
            raise Problem(f"{e}; the unfinished RAM disk {device[:80]} may stay, see hdiutil info")

    def remove(self):
        for n in range(TRIES):
            time.sleep(PAUSE if n else 0)
            users = programs(self.name())
            if users:
                continue
            if not self.ours():
                say(f"not removed: the disk at {self.place} is not surely the one of this run")
                return False
            try:
                tool(HDIUTIL, "detach", self.place)
                return True
            except Problem as e:
                refused = str(e)
        if not users:
            try:
                pairs = re.findall(r"^p(\d+)\n(?:f.*\n)*c(.*)$", tool(LSOF, "-F", "pc", self.place).decode(errors="replace"), re.M)
                users = {int(pid): program for pid, program in pairs}
            except Problem:
                pass
        names = ", ".join(f"{program} ({pid})" for pid, program in sorted(users.items())) or refused
        say(f"the RAM disk stays at {self.place}, in use by {names}; the next start removes it")
        return False


def watch(lock):
    """Input: the pid of the command, then "end". Without "end" the script was killed."""
    for s in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(s, signal.SIG_IGN)
    disk, said = Disk(lock), sys.stdin.read().split()
    root = int(said[0]) if said and said[0].isdigit() else None
    end = time.monotonic() + GIVE_UP_S
    while "end" not in said:
        if time.monotonic() >= end:
            return  # the command may still run, and only its number showed that
        live = programs(disk.name(), root)
        if not live:
            break
        root = root if root in live or 0 in live else None  # a number is used again; 0: ps failed
        time.sleep(LOOK)
    if disk.ours() or root or "end" in said[1:]:
        disk.remove()


def tell(watcher, text):
    try:
        watcher.stdin.write(text)
    except OSError:  # it is dead; main says so at the end
        pass


def run(command, env, disk=None, watcher=None, first=0):
    try:
        p = subprocess.Popen(command, env=env)
    except OSError as e:
        say(f"{command[0]}: {e.strerror}")
        return 127
    child.append(p)
    for s in got:
        p.send_signal(s)
    if disk:
        tell(watcher, f"{p.pid}\n".encode())
    looks, critical, ended, warned = [], None, None, False
    while p.returncode is None:
        try:
            p.wait(LOOK if disk else None)
        except subprocess.TimeoutExpired:
            pass
        if not disk:
            continue
        try:
            now = memory()
        except Problem:  # as the worst case
            now = 4, 0, 0
        looks.append((free_mb(disk.place), *now))
        if now[0] == 2 and not warned:
            warned = True
            say(f"memory warning: {now[1]} % free, {now[2]} MB swap")
        critical = (critical or time.monotonic()) if now[0] >= 4 else None
        if critical and time.monotonic() - critical >= CRITICAL_S and not ended:
            ended = time.monotonic()
            say(f"memory pressure is critical for {CRITICAL_S} s: the command is ended")
            p.terminate()
        if ended and time.monotonic() - ended >= KILL_S:
            p.kill()
    code = p.returncode if p.returncode >= 0 else 128 - p.returncode
    if disk:
        room, pressure, free, swap = zip(*looks)
        say(f"highest fill {SIZE_MB - min(room)} of {SIZE_MB} MB, lowest free memory {min(free)} %, highest pressure {max(pressure)}, "
            f"swap {first} MB at the start and {max(first, *swap)} MB at most")
        if min(room) < FULL_MB:
            say(f"THE RAM DISK WAS NEARLY FULL ({min(room)} MB left): a red test can come from that, a green run does not count")
            ended = True
    return code or (128 + got[0] if got else 75 if ended else 0)


def main(argv):
    if argv[:1] == ["--watch"]:
        return watch(int(argv[1]))
    if not argv:
        say("usage: python3 scripts/ram-tmp.py COMMAND [ARGS...]")
        return 2
    for s in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP):
        signal.signal(s, lambda number, _: (got.append(number), [p.send_signal(number) for p in child]))
    env, disk, watcher, swap = dict(os.environ), None, None, 0
    try:
        if os.environ.get("NUNCHIRO_RAM_TMP") == "off":
            raise Problem("NUNCHIRO_RAM_TMP is off")
        if PLATFORM != "darwin":
            raise Problem("not macOS")
        pressure, free, swap = memory()
        if pressure != 1 or free < MIN_FREE_PERCENT:
            raise Problem(f"memory: pressure {pressure}, {free} % free; needed: 1 and {MIN_FREE_PERCENT} %")
        normal = os.environ.get("TMPDIR") or user_folder()
        short = os.path.join(os.path.dirname(user_folder().rstrip("/")), PLACE, "")
        if any(len(form(short)) > len(form(normal)) for form in (os.path.normpath, os.path.realpath)):
            raise Problem(f"{short} is longer than {normal}: a socket could not fit")
        disk = Disk()
        disk.prepare()
        # With that variable the queue runner would end the watcher.
        watcher = subprocess.Popen([*SELF, "--watch", str(disk.lock)], bufsize=0, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, cwd="/", pass_fds=[disk.lock],
                                   start_new_session=True, env={k: v for k, v in env.items() if k != "RUNNER_TRACKING_ID"})
        disk.make()
        env.update({"NUNCHIRO_DISK_TMPDIR": normal, "TMPDIR": short, MARK: disk.name()})
    except (Problem, OSError) as e:
        say(f"normal disk ({e})")
        disk = None
    code = 128 + got[0] if got else run(argv, env, disk, watcher, swap)
    if watcher:
        tell(watcher, b"end")
        watcher.stdin.close()
        if watcher.wait():
            say(f"the watcher failed ({watcher.returncode}): the RAM disk may stay; the next start removes it")
    return code or (128 + got[0] if got else 0)  # a signal can also arrive during the removal


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
