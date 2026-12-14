"""V2.5-34 (owner 2026-11-05, safety-cost ledger P3): the release-candidate build runs next to the owner's own Nunchiro.app and
never shares its data. WebKit keeps storage under ~/Library/WebKit/<CFBundleIdentifier>, so a bundle id of its own
isolates localStorage and IndexedDB; the core home comes from the compiled identifier in app/src-tauri/src/main.rs
(`home_for`, unit tests `rc_home_is_not_owner_home` and `normal_build_identity_unchanged`, run by scripts/check-app.sh).
build-rc.sh checks every RC it builds (its verify step); VerifyStep runs that step alone on fake bundles."""
import json
import plistlib
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TAURI = ROOT / "app/src-tauri"
SCRIPT = ROOT / "scripts/build-rc.sh"
RC_APP = ROOT / ".scratch/rc/Nunchiro RC.app"
OWNER_ID = "dev.nunchiro.app"
RC_ID = "dev.nunchiro.app.rc"


def conf(name):
    return json.loads((TAURI / name).read_text())


class RcIsolation(unittest.TestCase):
    def test_rc_bundle_identifier_differs(self):
        rc = conf("tauri.rc.conf.json")
        self.assertEqual(rc["identifier"], RC_ID)
        self.assertEqual(rc["productName"], "Nunchiro RC")
        # The script builds with this overlay, nothing else changes the identity.
        self.assertIn("--config src-tauri/tauri.rc.conf.json", SCRIPT.read_text())

    def test_normal_build_identity_unchanged(self):
        base = conf("tauri.conf.json")
        self.assertEqual(base["identifier"], OWNER_ID)
        self.assertEqual(base["productName"], "Nunchiro")
        self.assertFalse(base["bundle"]["active"])
        # The overlay is identity and bundling only, so the RC is the same app otherwise.
        self.assertEqual(set(conf("tauri.rc.conf.json")), {"identifier", "productName", "bundle", "plugins"})

    def test_build_rc_refuses_owner_app_path(self):
        """A .scratch or .scratch/rc that leads to where the owner's app lives is refused before anything is built or made.
        The script runs from a copy in a fake checkout, with a PATH that has no pnpm or cargo, so it cannot build."""
        (ROOT / ".scratch").mkdir(exist_ok=True)
        owner_dirs = [Path("/Applications"), Path.home() / "Applications"]
        for link in (".scratch", ".scratch/rc"):
            for target in owner_dirs:
                with self.subTest(link=link, target=str(target)):
                    fake = Path(tempfile.mkdtemp(prefix="rc-refuse-", dir=ROOT / ".scratch"))
                    try:
                        (fake / "scripts").mkdir()
                        shutil.copy2(SCRIPT, fake / "scripts/build-rc.sh")
                        (fake / link).parent.mkdir(parents=True, exist_ok=True)
                        (fake / link).symlink_to(target)
                        before = target.exists()
                        p = subprocess.run(["/bin/sh", str(fake / "scripts/build-rc.sh")], capture_output=True,
                                           text=True, env={"PATH": "/usr/bin:/bin", "HOME": str(Path.home())},
                                           timeout=30)
                        self.assertNotEqual(p.returncode, 0, p.stdout)
                        self.assertIn("refused", p.stderr)
                        self.assertEqual(p.stdout, "")
                        self.assertEqual(target.exists(), before)  # a missing ~/Applications was not made
                    finally:
                        shutil.rmtree(fake)


class VerifyStep(unittest.TestCase):
    """build-rc.sh --verify APP: the checks every RC build runs on its app, here on a fake bundle in a temp dir."""

    def bundle(self, name="Nunchiro RC", ident=RC_ID, window=RC_ID.encode(), cli=True, helper=f"{RC_ID}.hands", extra_plist=None):
        d = tempfile.TemporaryDirectory()
        self.addCleanup(d.cleanup)
        app = Path(d.name) / "Nunchiro RC.app"
        (app / "Contents/MacOS").mkdir(parents=True)
        plist = {"CFBundleIdentifier": ident, "CFBundleName": name}
        if extra_plist:
            plist.update(extra_plist)
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps(plist))
        (app / "Contents/MacOS/nunchiro-app").write_bytes(b"\0bin\0" + window + b"\0")
        if cli:
            (app / "Contents/MacOS/nunchiro").write_text("#!/bin/sh\n")
            (app / "Contents/MacOS/nunchiro").chmod(0o755)
        if helper is not None:
            helper_dir = app / "Contents/Helpers/Nunchiro Hands.app/Contents"
            helper_dir.mkdir(parents=True)
            (helper_dir / "Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier": helper}))
        return app

    def verify(self, app):
        return subprocess.run(["/bin/sh", str(SCRIPT), "--verify", str(app)], capture_output=True, text=True,
                              env={"PATH": "/usr/bin:/bin", "HOME": tempfile.gettempdir()}, timeout=30)

    def test_good_bundle_passes(self):
        p = self.verify(self.bundle())
        self.assertEqual((p.returncode, p.stdout, p.stderr), (0, "", ""))

    def test_wrong_bundles_fail_with_the_cause(self):
        for case, kw, msg in [
            ("name", {"name": "Nunchiro"}, "the bundle name is Nunchiro, not Nunchiro RC"),
            ("identifier", {"ident": OWNER_ID}, f"the bundle id is {OWNER_ID}, not {RC_ID}"),
            ("compiled identifier", {"window": OWNER_ID.encode()}, f"the window binary does not carry {RC_ID}"),
            ("cli", {"cli": False}, "no CLI next to the window"),
            ("missing helper", {"helper": None}, "missing nested RC helper"),
            ("wrong helper id", {"helper": f"{OWNER_ID}.hands"}, f"nested helper bundle id is {OWNER_ID}.hands, not {RC_ID}.hands"),
            ("outer tcc key", {"extra_plist": {"NSCalendarsFullAccessUsageDescription": "bad"}}, "outer Info.plist must not contain Calendar, Reminders, or AppleEvents usage keys"),
        ]:
            with self.subTest(case):
                p = self.verify(self.bundle(**kw))
                self.assertEqual(p.returncode, 1, p.stderr)
                self.assertIn("build-rc: verify: " + msg, p.stderr)

    def test_every_build_runs_the_verify_step_on_its_app(self):
        text = SCRIPT.read_text()
        self.assertLess(text.index('scripts/local-signing.sh sign "$app"'), text.index('verify "$app"\nif [ -z "$publish" ]'))
        self.assertIn('[ "$id" = "$RC_ID" ] || die "refused: the bundle id is $id, not $RC_ID"', text)


if __name__ == "__main__":
    unittest.main()
