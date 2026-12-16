"""scripts/test-local-signing.sh in the gate (needs 213, ticket 295 review SHOULD 2): `create` and `sign` of
scripts/local-signing.sh against stub security, codesign and openssl. The script builds its sandboxes under .scratch/ and
removes them on success; it never touches a real keychain."""
import os
import shutil
import subprocess
import tempfile
import unittest

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))


class LocalSigning(unittest.TestCase):
    def test_local_signing(self):
        r = subprocess.run(["sh", os.path.join(ROOT, "scripts", "test-local-signing.sh")], capture_output=True, text=True,
                           timeout=300)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertNotIn("FAIL", r.stdout)

    def test_usage_description_allowlist_in_local_signing(self):
        scratch = os.path.join(ROOT, ".scratch")
        os.makedirs(scratch, exist_ok=True)
        d = tempfile.mkdtemp(dir=scratch, prefix="local-signing-usage-")
        self.addCleanup(shutil.rmtree, d, True)
        stub_bin = os.path.join(d, "bin")
        app = os.path.join(d, "Nunchiro.app")
        os.makedirs(stub_bin)
        os.makedirs(os.path.join(app, "Contents", "MacOS"))
        with open(os.path.join(app, "Contents", "MacOS", "nunchiro-app"), "w") as f:
            f.write("")
        for tool in ("security", "codesign"):
            p = os.path.join(stub_bin, tool)
            with open(p, "w") as f:
                f.write("#!/bin/sh\nexit 0\n")
            os.chmod(p, 0o755)
        plist = os.path.join(app, "Contents", "Info.plist")
        allowed = (
            '<?xml version="1.0" encoding="UTF-8"?>\n'
            '<plist version="1.0"><dict>\n'
            '<key>NSCameraUsageDescription</key><string>camera</string>\n'
            '<key>NSMicrophoneUsageDescription</key><string>mic</string>\n'
            '</dict></plist>\n'
        )
        with open(plist, "w") as f:
            f.write(allowed)
        env = {"PATH": f"{stub_bin}:/usr/bin:/bin", "HOME": d}
        r_ok = subprocess.run(["sh", os.path.join(ROOT, "scripts", "local-signing.sh"), "sign", app],
                              capture_output=True, text=True, env=env, timeout=60)
        self.assertEqual(r_ok.returncode, 0, r_ok.stdout + r_ok.stderr)

        with open(plist, "w") as f:
            f.write(allowed.replace(
                '</dict>',
                '<key>NSContactsUsageDescription</key><string>unexpected</string>\n</dict>',
            ))
        r_bad = subprocess.run(["sh", os.path.join(ROOT, "scripts", "local-signing.sh"), "sign", app],
                               capture_output=True, text=True, env=env, timeout=60)
        self.assertNotEqual(r_bad.returncode, 0, "3rd NS*UsageDescription key must fail signing check")
        self.assertIn("NSContactsUsageDescription", r_bad.stderr)

    def test_build_release_uses_exact_two_key_usage_allowlist(self):
        with open(os.path.join(ROOT, "scripts", "build-release.sh")) as f:
            src = f.read()
        self.assertNotIn("NS(Calendars|Reminders|AppleEvents)", src)
        self.assertIn("NS[A-Za-z0-9_]*UsageDescription", src)
        self.assertIn("^(NSCameraUsageDescription|NSMicrophoneUsageDescription)$", src)


if __name__ == "__main__":
    unittest.main()
