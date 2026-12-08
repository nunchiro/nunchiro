"""scripts/check-personal-data.sh: a personal path or email address in file contents is refused (exit 1, `file:line: rule`,
never the value); placeholders and reserved addresses pass; --diff, --staged and --range read only the lines a change
adds. .githooks/pre-push blocks a push whose commits add personal data (a temp bare repository as the remote).
The offending values are written in two halves so this file passes the check it tests."""
import json
import os
import shutil
import stat
import subprocess
import tempfile
import unittest

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", ".."))
SCRIPT = os.path.join(ROOT, "scripts", "check-personal-data.sh")
HOOK = os.path.join(ROOT, ".githooks", "pre-push")

BAD_PATHS = [
    "cd /Users/" + "realperson/work",
    "built in /Volumes/" + "my_ssd/target",
    "see /home/" + "realuser/notes.md",
    'path = "/Users/' + 'jane.doe/Library/x"',
    "file:///Users/" + "realperson/x.txt",
    '{"cwd":"/Users/' + 'realperson\\n"}',
]
BAD_EMAILS = [
    "contact: real.person" + "@gmail.com",
    "Co-Authored-By: Real <real" + "@corp-mail.io>",
    "author = \"someone" + "@proton.me\"",
]
GOOD = [
    "cd /Users/alice/work and /Users/bob/x and /Users/you and /Users/me/a",
    "a path like /Users/<name>/proj or /Users/$USER or /home/<x> or /Volumes/<disk>/x",
    "/Users/... and /Users/.. and /Users/x/one-letter and /Volumes/w/p and /home/x",
    "/System/Volumes/Data/private and <temp>/home/plugins and team/home/notes",
    "https://example.com/home/page and https://github.com/home/foo",
    "the /Users folder and /home alone, /Volumes/ too",
    "mail sam@example.com, a@example.org, 12345+octocat@users.noreply.github.com",
    "Co-Authored-By: Claude <noreply@anthropic.com> and git@github.com:org/repo.git",
    "me@macbook.local, a@b.co, icon@2x.png, t@example.invalid, x@evil.test",
    "a package name@1.2.3 and user@host and @scope/pkg",
    "/Users/" + "realperson/ok  # personal-data-ok",
]


def run(args, cwd=None, env=None):
    return subprocess.run(args, capture_output=True, text=True, cwd=cwd, env=env)


class Fixture(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="check-personal-data-")
        self.addCleanup(shutil.rmtree, self.dir, True)

    def write(self, name, text):
        path = os.path.join(self.dir, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as f:
            f.write(text)
        return path

    def git_env(self):
        env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
        for who in ("AUTHOR", "COMMITTER"):
            env["GIT_%s_NAME" % who] = "t"
            env["GIT_%s_EMAIL" % who] = "t@example.invalid"
        return env

    def git(self, repo, *args, check=True):
        r = run(["git", "-c", "core.hooksPath=/dev/null", "-c", "commit.gpgsign=false", "-C", repo, *args],
                env=self.git_env())
        if check:
            self.assertEqual(r.returncode, 0, r.stderr)
        return r

    def repo(self, name="repo"):
        path = os.path.join(self.dir, name)
        os.makedirs(path)
        self.git(path, "init", "-q", "-b", "main")
        return path

    def commit(self, repo, name, text, msg="c"):
        full = os.path.join(repo, name)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w") as f:
            f.write(text)
        self.git(repo, "add", "-A")
        self.git(repo, "commit", "-q", "-m", msg)


class FileMode(Fixture):
    def check(self, text, name="note.md"):
        self.write(name, text + "\n")
        return run(["sh", SCRIPT, name], cwd=self.dir)  # a path as in the repository: relative to its root

    def test_personal_paths_are_refused(self):
        for line in BAD_PATHS:
            with self.subTest(line=line):
                r = self.check("fine first line\n" + line)
                self.assertEqual(r.returncode, 1, r.stderr)
                self.assertIn("note.md:2: personal-path", r.stderr)

    def test_personal_emails_are_refused(self):
        for line in BAD_EMAILS:
            with self.subTest(line=line):
                r = self.check("fine first line\n" + line)
                self.assertEqual(r.returncode, 1, r.stderr)
                self.assertIn("note.md:2: personal-email", r.stderr)

    def test_placeholders_and_reserved_addresses_pass(self):
        for line in GOOD:
            with self.subTest(line=line):
                r = self.check(line)
                self.assertEqual((r.returncode, r.stderr), (0, ""))

    def test_value_is_never_printed(self):
        r = self.check("/Users/" + "realperson/secret-thing and real.person" + "@gmail.com")
        self.assertEqual(r.returncode, 1)
        for value in ("realperson", "secret-thing", "real.person", "gmail"):
            self.assertNotIn(value, r.stderr)
        self.assertEqual(r.stderr.count("note.md:1:"), 2)

    def test_third_party_notice_files_may_name_authors_but_not_paths(self):
        author = "tim" + "@gmail.com"
        for name in ("licenses/NPM.md", "NOTICES", "THIRD_PARTY_NOTICES.md", "LICENSE", "crates/x/LICENSE-MIT"):
            with self.subTest(name=name):
                self.assertEqual(self.check("by " + author, name).returncode, 0)
        self.assertEqual(self.check("by " + author, "docs/a.md").returncode, 1)
        self.assertEqual(self.check("at /home/" + "realuser/x", "licenses/NPM.md").returncode, 1)

    def test_binary_files_are_skipped(self):
        path = os.path.join(self.dir, "blob.bin")
        with open(path, "wb") as f:
            f.write(b"\0\1\2 /Users/" + b"realperson/x\n")
        self.assertEqual(run(["sh", SCRIPT, path]).returncode, 0)

    def test_non_utf8_text_does_not_stop_the_scan(self):
        path = os.path.join(self.dir, "latin1.txt")
        with open(path, "wb") as f:
            f.write(b"cr\xe8me br\xfbl\xe9e\n/home/" + b"realuser/x\n")
        r = run(["sh", SCRIPT, path])
        self.assertEqual(r.returncode, 1, r.stderr)
        self.assertIn("latin1.txt:2: personal-path", r.stderr)

    def test_usage_errors_exit_2(self):
        for args in ([], ["--nope"], ["--diff"], ["--range"], [os.path.join(self.dir, "missing.txt")]):
            with self.subTest(args=args):
                self.assertEqual(run(["sh", SCRIPT, *args], cwd=self.dir).returncode, 2)
        repo = self.repo()
        self.commit(repo, "a.txt", "a\n")
        self.assertEqual(run(["sh", SCRIPT, "--diff", "nonexistent..HEAD"], cwd=repo).returncode, 2)


class GitModes(Fixture):
    def script(self, repo, *args):
        return run(["sh", SCRIPT, *args], cwd=repo)

    def test_all_reads_tracked_files_only(self):
        repo = self.repo()
        self.commit(repo, "docs/a.md", "clean\n")
        self.assertEqual(self.script(repo, "--all").returncode, 0)
        self.write("repo/untracked.txt", "/home/" + "realuser/x\n")
        self.assertEqual(self.script(repo, "--all").returncode, 0)
        self.git(repo, "add", "docs")
        self.write("repo/docs/b.md", "one\n/Volumes/" + "my_ssd/x\n")
        self.git(repo, "add", "docs/b.md")
        r = self.script(repo, "--all")
        self.assertEqual(r.returncode, 1)
        self.assertIn("docs/b.md:2: personal-path", r.stderr)
        self.assertNotIn("untracked", r.stderr)

    def test_diff_flags_added_lines_not_untouched_context(self):
        repo = self.repo()
        old = "/Users/" + "realperson/old\n"  # already in the base: not this change's doing
        self.commit(repo, "a.md", "top\n" + old + "bottom\n")
        self.commit(repo, "a.md", "top\n" + old + "bottom\nnew clean line\n")
        self.assertEqual(self.script(repo, "--diff", "HEAD~1..HEAD").returncode, 0)
        self.commit(repo, "a.md", "top\n" + old + "bottom\nnew clean line\nreal.person" + "@gmail.com\n")
        r = self.script(repo, "--diff", "HEAD~1..HEAD")
        self.assertEqual(r.returncode, 1)
        self.assertIn("a.md:5: personal-email", r.stderr)
        self.assertNotIn("a.md:2", r.stderr)

    def test_diff_line_numbers_follow_hunks_and_new_files(self):
        repo = self.repo()
        self.commit(repo, "a.md", "".join("line %d\n" % i for i in range(1, 30)))
        lines = ["line %d\n" % i for i in range(1, 30)]
        lines[19] = "at /home/" + "realuser/x\n"
        lines.insert(3, "inserted\n")
        self.commit(repo, "a.md", "".join(lines))
        self.commit(repo, "b dir/new file.md", "x\n/Users/" + "realperson/y\n")
        r = self.script(repo, "--diff", "HEAD~2..HEAD~1")
        self.assertIn("a.md:21: personal-path", r.stderr)
        r = self.script(repo, "--diff", "HEAD~1..HEAD")
        self.assertIn("b dir/new file.md:2: personal-path", r.stderr)

    def test_diff_line_starting_with_plus_signs_is_content(self):
        repo = self.repo()
        self.commit(repo, "a.md", "x\n")
        self.commit(repo, "a.md", "x\n++ /home/" + "realuser/x\n")
        r = self.script(repo, "--diff", "HEAD~1..HEAD")
        self.assertEqual(r.returncode, 1)
        self.assertIn("a.md:2: personal-path", r.stderr)

    def test_staged_reads_the_index(self):
        repo = self.repo()
        self.commit(repo, "a.md", "x\n")
        self.write("repo/a.md", "x\n/Users/" + "realperson/y\n")
        self.assertEqual(self.script(repo, "--staged").returncode, 0)
        self.git(repo, "add", "a.md")
        r = self.script(repo, "--staged")
        self.assertEqual(r.returncode, 1)
        self.assertIn("a.md:2: personal-path", r.stderr)

    def test_range_finds_a_value_added_and_removed_again(self):
        repo = self.repo()
        self.commit(repo, "a.md", "x\n")
        self.commit(repo, "a.md", "x\n/Users/" + "realperson/y\n", "adds it")
        self.commit(repo, "a.md", "x\n", "removes it")
        self.assertEqual(self.script(repo, "--diff", "HEAD~2..HEAD").returncode, 0)  # the net change is clean
        r = self.script(repo, "--range", "HEAD~2..HEAD")
        self.assertEqual(r.returncode, 1)
        self.assertIn("a.md:2 (commit ", r.stderr)
        self.assertEqual(self.script(repo, "--range", "HEAD~1..HEAD").returncode, 0)

    def test_range_covers_a_root_commit_and_skips_merges(self):
        repo = self.repo()
        self.commit(repo, "a.md", "/home/" + "realuser/x\n")
        self.assertEqual(self.script(repo, "--range", "HEAD").returncode, 1)
        self.git(repo, "checkout", "-q", "-b", "side")
        self.commit(repo, "b.md", "clean\n")
        self.git(repo, "checkout", "-q", "main")
        self.commit(repo, "c.md", "clean\n")
        self.git(repo, "merge", "-q", "--no-ff", "-m", "merge", "side")
        self.assertEqual(self.script(repo, "--range", "HEAD~1..HEAD").returncode, 0)


class PrePushHook(Fixture):
    def setUp(self):
        super().setUp()
        self.remote = os.path.join(self.dir, "remote.git")
        run(["git", "init", "-q", "--bare", "-b", "main", self.remote], env=self.git_env())
        self.work = self.repo("work")
        self.git(self.work, "remote", "add", "origin", self.remote)
        os.makedirs(os.path.join(self.work, ".githooks"))
        os.makedirs(os.path.join(self.work, "scripts"))
        shutil.copy(HOOK, os.path.join(self.work, ".githooks", "pre-push"))
        shutil.copy(SCRIPT, os.path.join(self.work, "scripts", "check-personal-data.sh"))
        self.commit(self.work, "README.md", "clean\n", "base")
        # the first push is made without the hook, as the hook is what is tested
        self.git(self.work, "push", "-q", "origin", "main")
        self.git(self.work, "config", "core.hooksPath", ".githooks")
        # a PATH without gitleaks (a developer machine may have it): the tools the hook uses, linked into one directory
        self.bin = os.path.join(self.dir, "bin")
        os.makedirs(self.bin)
        for tool in ("sh", "git", "awk", "grep", "xargs", "tr", "mktemp", "rm", "cat", "sed", "python3", "env"):
            found = shutil.which(tool)
            if found:
                os.symlink(found, os.path.join(self.bin, tool))

    def push(self, *args, gitleaks=None):
        """gitleaks: None for a PATH without it, else the exit status of a fake one that records its arguments."""
        bin_dir = self.bin
        if gitleaks is not None:
            bin_dir = tempfile.mkdtemp(prefix="bin-", dir=self.dir)
            shutil.copytree(self.bin, bin_dir, symlinks=True, dirs_exist_ok=True)
            fake = os.path.join(bin_dir, "gitleaks")
            with open(fake, "w") as f:
                f.write('#!/bin/sh\necho "$@" >> "%s/gitleaks.args"\nexit %d\n' % (self.dir, gitleaks))
            os.chmod(fake, os.stat(fake).st_mode | stat.S_IXUSR)
        env = dict(self.git_env(), PATH=bin_dir)
        return run(["git", "-C", self.work, "push", *args, "origin", "HEAD:main"], env=env)

    def remote_tip(self):
        return self.git(self.remote, "rev-parse", "main").stdout.strip()

    def test_clean_commit_is_pushed(self):
        self.commit(self.work, "docs/a.md", "all fine, see /Users/alice/x and user@example.com\n")
        r = self.push()
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(self.remote_tip(), self.git(self.work, "rev-parse", "HEAD").stdout.strip())
        self.assertIn("pre-push: gitleaks not installed, skipping local secret scan (CI still scans)", r.stderr)

    def test_commit_with_personal_path_blocks_the_push(self):
        before = self.remote_tip()
        self.commit(self.work, "docs/a.md", "ok\nrun /Users/" + "realperson/proj\n")
        r = self.push()
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("docs/a.md:2 (commit ", r.stderr)
        self.assertIn("personal-path", r.stderr)
        self.assertIn("pre-push: push blocked", r.stderr)
        self.assertNotIn("realperson", r.stderr)
        self.assertEqual(self.remote_tip(), before)

    def test_value_removed_in_a_later_commit_still_blocks_the_push(self):
        before = self.remote_tip()
        self.commit(self.work, "a.md", "/Volumes/" + "my_ssd/x\n")
        self.commit(self.work, "a.md", "clean\n")
        self.assertNotEqual(self.push().returncode, 0)
        self.assertEqual(self.remote_tip(), before)

    def test_only_the_new_commits_are_read(self):
        # a value already on the remote (pushed past the hook) does not block a later clean push
        self.commit(self.work, "old.md", "/home/" + "realuser/x\n")
        self.git(self.work, "-c", "core.hooksPath=/dev/null", "push", "-q", "origin", "HEAD:main")
        self.commit(self.work, "new.md", "clean\n")
        r = self.push()
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_new_branch_reads_the_commits_the_remote_lacks(self):
        self.git(self.work, "checkout", "-q", "-b", "topic")
        self.commit(self.work, "a.md", "mail real.person" + "@gmail.com\n")
        env = dict(self.git_env(), PATH=self.bin)
        r = run(["git", "-C", self.work, "push", "origin", "topic"], env=env)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("a.md:1 (commit ", r.stderr)
        self.assertIn("personal-email", r.stderr)

    def test_deleting_a_branch_is_not_scanned(self):
        self.git(self.work, "push", "-q", "origin", "HEAD:refs/heads/gone")
        self.commit(self.work, "a.md", "/home/" + "realuser/x\n")
        env = dict(self.git_env(), PATH=self.bin)
        r = run(["git", "-C", self.work, "push", "origin", ":gone"], env=env)
        self.assertEqual(r.returncode, 0, r.stderr)

    def gitleaks_args(self):
        with open(os.path.join(self.dir, "gitleaks.args")) as f:
            return f.read()

    def test_gitleaks_runs_over_the_pushed_commits_and_blocks_on_a_hit(self):
        self.commit(self.work, ".gitleaks.toml", "[extend]\nuseDefault = true\n")
        r = self.push(gitleaks=0)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertNotIn("gitleaks not installed", r.stderr)
        args = self.gitleaks_args()
        for part in ("git", "--redact", "--exit-code 2", "--config .gitleaks.toml", "--log-opts="):
            self.assertIn(part, args)
        self.commit(self.work, "b.md", "clean too\n")
        before = self.remote_tip()
        r = self.push(gitleaks=2)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("pre-push: push blocked", r.stderr)
        self.assertEqual(self.remote_tip(), before)

    def test_gitleaks_without_a_config_file_scans_with_its_default_rules(self):
        self.commit(self.work, "a.md", "clean\n")
        r = self.push(gitleaks=0)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("--log-opts=", self.gitleaks_args())
        self.assertNotIn("--config", self.gitleaks_args())

    def test_gitleaks_failing_to_run_blocks_the_push(self):
        before = self.remote_tip()
        for status in (1, 126):  # 1: a config error; 126: an unknown flag
            with self.subTest(status=status):
                self.commit(self.work, "a.md", "clean %d\n" % status)
                r = self.push(gitleaks=status)
                self.assertNotEqual(r.returncode, 0)
                self.assertIn("pre-push: gitleaks failed (exit %d), local secret scan did not complete" % status, r.stderr)
                self.assertNotIn("holds personal data or a secret", r.stderr)
                self.assertEqual(self.remote_tip(), before)

    def test_ratchets_run_against_the_github_remote_when_there_is_one(self):
        # the public repository is `github` where a clone names it; origin may be a private mirror
        self.git(self.work, "remote", "add", "github", self.remote)
        self.git(self.work, "config", "nunchiro.prePushRatchets", "true")
        os.makedirs(os.path.join(self.work, ".github", "scripts"))
        with open(os.path.join(self.work, ".github", "scripts", "ratchets.py"), "w") as f:
            f.write("import sys\nopen('ratchets.arg', 'w').write(sys.argv[1])\nsys.exit(1)\n")
        self.commit(self.work, "a.md", "clean\n")
        r = self.push()
        self.assertEqual(r.returncode, 0, r.stderr)  # advisory: a failing ratchet never blocks
        self.assertIn("ratchets would fail", r.stderr)
        with open(os.path.join(self.work, "ratchets.arg")) as f:
            self.assertEqual(f.read(), "github/main")

    def test_ratchets_are_off_by_default_and_fetch_nothing(self):
        self.git(self.work, "remote", "add", "github", os.path.join(self.dir, "missing.git"))
        os.makedirs(os.path.join(self.work, ".github", "scripts"))
        with open(os.path.join(self.work, ".github", "scripts", "ratchets.py"), "w") as f:
            f.write("open('ratchets.arg', 'w').write('ran')\n")
        self.commit(self.work, "a.md", "clean\n")
        r = self.push()
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertNotIn("ratchets", r.stderr)
        self.assertFalse(os.path.exists(os.path.join(self.work, "ratchets.arg")))


class HookSetupTest(unittest.TestCase):
    """package.json prepare and scripts/setup-worktree.sh wire core.hooksPath .githooks by default."""

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="hook-setup-")
        self.addCleanup(shutil.rmtree, self.dir, True)
        with open(os.path.join(ROOT, "package.json"), encoding="utf-8") as f:
            self.prepare_cmd = json.load(f)["scripts"]["prepare"]

    def clean_env(self, **extra):
        env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
        env.update(extra)
        return env

    def git(self, repo, *args, env=None):
        return run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                    "-c", "commit.gpgsign=false", "-C", repo, *args],
                   env=env if env is not None else self.clean_env())

    def make_pnpm_stub(self, log_path=None):
        fake_bin = tempfile.mkdtemp(prefix="pnpm-stub-", dir=self.dir)
        stub = os.path.join(fake_bin, "pnpm")
        with open(stub, "w") as f:
            if log_path is not None:
                f.write("#!/bin/sh\nprintf '%%s\\n' \"$*\" >> \"%s\"\nexit 0\n" % log_path)
            else:
                f.write("#!/bin/sh\nexit 0\n")
        os.chmod(stub, 0o755)
        return fake_bin

    def test_prepare_wires_hooks_path_in_clone_and_worktree_idempotently(self):
        repo = os.path.join(self.dir, "clone")
        os.makedirs(repo)
        self.assertEqual(self.git(repo, "init", "-q").returncode, 0)
        # Unset before setup
        before = self.git(repo, "config", "--get", "core.hooksPath")
        self.assertNotEqual(before.returncode, 0)

        # Running prepare sets .githooks
        r = run(["sh", "-c", self.prepare_cmd], cwd=repo, env=self.clean_env())
        self.assertEqual(r.returncode, 0, r.stderr)
        after = self.git(repo, "config", "--local", "--get", "core.hooksPath")
        self.assertEqual(after.stdout.strip(), ".githooks")

        # Idempotent second run and preserves explicit custom override
        self.assertEqual(self.git(repo, "config", "core.hooksPath", ".custom-hooks").returncode, 0)
        r2 = run(["sh", "-c", self.prepare_cmd], cwd=repo, env=self.clean_env())
        self.assertEqual(r2.returncode, 0, r2.stderr)
        kept = self.git(repo, "config", "--local", "--get", "core.hooksPath")
        self.assertEqual(kept.stdout.strip(), ".custom-hooks")

        # Works in a git worktree where .git is a file, not a directory. Plain `git config`
        # writes the shared .git/config, and because `.githooks` is a relative path, each
        # worktree resolves and runs its own checkout's hooks.
        with open(os.path.join(repo, "a.txt"), "w") as f:
            f.write("ok\n")
        self.assertEqual(self.git(repo, "add", "a.txt").returncode, 0)
        self.assertEqual(self.git(repo, "commit", "-q", "-m", "init").returncode, 0)
        self.assertEqual(self.git(repo, "config", "--unset", "core.hooksPath").returncode, 0)
        wt = os.path.join(self.dir, "wt")
        self.assertEqual(self.git(repo, "worktree", "add", "-q", "-b", "wt-branch", wt).returncode, 0)
        self.assertTrue(os.path.isfile(os.path.join(wt, ".git")))
        r3 = run(["sh", "-c", self.prepare_cmd], cwd=wt, env=self.clean_env())
        self.assertEqual(r3.returncode, 0, r3.stderr)
        wt_cfg = self.git(wt, "config", "--local", "--get", "core.hooksPath")
        self.assertEqual(wt_cfg.stdout.strip(), ".githooks")
        shared_cfg = self.git(repo, "config", "--local", "--get", "core.hooksPath")
        self.assertEqual(shared_cfg.stdout.strip(), ".githooks")

    def test_prepare_and_setup_worktree_preserve_global_and_worktree_hooks_path(self):
        global_cfg = os.path.join(self.dir, "gitconfig")
        with open(global_cfg, "w") as f:
            f.write("[core]\n\thooksPath = .global-hooks\n")
        global_env = self.clean_env(GIT_CONFIG_GLOBAL=global_cfg)

        # Global core.hooksPath is preserved by prepare
        repo = os.path.join(self.dir, "global-prepare")
        os.makedirs(repo)
        self.assertEqual(self.git(repo, "init", "-q", env=global_env).returncode, 0)
        r = run(["sh", "-c", self.prepare_cmd], cwd=repo, env=global_env)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertNotEqual(self.git(repo, "config", "--local", "--get", "core.hooksPath", env=global_env).returncode, 0)
        self.assertEqual(self.git(repo, "config", "--get", "core.hooksPath", env=global_env).stdout.strip(), ".global-hooks")

        # Global core.hooksPath is preserved by setup-worktree.sh
        wt_repo = os.path.join(self.dir, "global-wt-script")
        os.makedirs(os.path.join(wt_repo, "scripts"))
        self.assertEqual(self.git(wt_repo, "init", "-q", env=global_env).returncode, 0)
        shutil.copy(os.path.join(ROOT, "scripts", "setup-worktree.sh"),
                    os.path.join(wt_repo, "scripts", "setup-worktree.sh"))
        fake_bin = self.make_pnpm_stub()
        wt_env = dict(global_env, PATH=fake_bin + os.pathsep + os.environ.get("PATH", ""))
        r2 = run(["sh", "scripts/setup-worktree.sh"], cwd=wt_repo, env=wt_env)
        self.assertEqual(r2.returncode, 0, r2.stderr)
        self.assertNotEqual(self.git(wt_repo, "config", "--local", "--get", "core.hooksPath", env=global_env).returncode, 0)
        self.assertEqual(self.git(wt_repo, "config", "--get", "core.hooksPath", env=global_env).stdout.strip(), ".global-hooks")

        # Per-worktree core.hooksPath (extensions.worktreeConfig) is preserved too
        base = os.path.join(self.dir, "wt-config-base")
        os.makedirs(base)
        self.assertEqual(self.git(base, "init", "-q").returncode, 0)
        with open(os.path.join(base, "a.txt"), "w") as f:
            f.write("ok\n")
        self.assertEqual(self.git(base, "add", "a.txt").returncode, 0)
        self.assertEqual(self.git(base, "commit", "-q", "-m", "init").returncode, 0)
        self.assertEqual(self.git(base, "config", "extensions.worktreeConfig", "true").returncode, 0)
        wt = os.path.join(self.dir, "wt-config-linked")
        self.assertEqual(self.git(base, "worktree", "add", "-q", "-b", "wt-cfg", wt).returncode, 0)
        self.assertEqual(self.git(wt, "config", "--worktree", "core.hooksPath", ".worktree-hooks").returncode, 0)
        r3 = run(["sh", "-c", self.prepare_cmd], cwd=wt, env=self.clean_env())
        self.assertEqual(r3.returncode, 0, r3.stderr)
        self.assertNotEqual(self.git(wt, "config", "--local", "--get", "core.hooksPath").returncode, 0)
        self.assertEqual(self.git(wt, "config", "--get", "core.hooksPath").stdout.strip(), ".worktree-hooks")

    def test_prepare_is_safe_outside_git_repo(self):
        plain = os.path.join(self.dir, "no-git")
        os.makedirs(plain)
        r = run(["sh", "-c", self.prepare_cmd], cwd=plain, env=self.clean_env())
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertFalse(os.path.exists(os.path.join(plain, ".git")))
        self.assertEqual(os.listdir(plain), [])

    def test_setup_worktree_wires_hooks_path_before_pnpm(self):
        repo = os.path.join(self.dir, "wt-script")
        os.makedirs(os.path.join(repo, "scripts"))
        self.assertEqual(self.git(repo, "init", "-q").returncode, 0)
        shutil.copy(os.path.join(ROOT, "scripts", "setup-worktree.sh"),
                    os.path.join(repo, "scripts", "setup-worktree.sh"))
        # Stub pnpm so the test exercises setup-worktree.sh without touching node_modules
        fake_bin = self.make_pnpm_stub()
        env = self.clean_env(PATH=fake_bin + os.pathsep + os.environ.get("PATH", ""))
        r = run(["sh", "scripts/setup-worktree.sh"], cwd=repo, env=env)
        self.assertEqual(r.returncode, 0, r.stderr)
        cfg = self.git(repo, "config", "--local", "--get", "core.hooksPath")
        self.assertEqual(cfg.stdout.strip(), ".githooks")

    def test_setup_worktree_continues_when_git_config_is_read_only(self):
        repo = os.path.join(self.dir, "wt-readonly")
        os.makedirs(os.path.join(repo, "scripts"))
        self.assertEqual(self.git(repo, "init", "-q").returncode, 0)
        shutil.copy(os.path.join(ROOT, "scripts", "setup-worktree.sh"),
                    os.path.join(repo, "scripts", "setup-worktree.sh"))
        pnpm_log = os.path.join(self.dir, "pnpm.log")
        fake_bin = self.make_pnpm_stub(log_path=pnpm_log)
        env = self.clean_env(PATH=fake_bin + os.pathsep + os.environ.get("PATH", ""))
        git_dir = os.path.join(repo, ".git")
        git_cfg = os.path.join(git_dir, "config")
        os.chmod(git_cfg, 0o444)
        os.chmod(git_dir, 0o555)
        try:
            r = run(["sh", "scripts/setup-worktree.sh"], cwd=repo, env=env)
        finally:
            os.chmod(git_dir, 0o755)
            os.chmod(git_cfg, 0o644)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertIn("setup-worktree: could not set core.hooksPath", r.stderr)
        with open(pnpm_log, encoding="utf-8") as f:
            logged = f.read().splitlines()
        self.assertEqual(logged, [
            "install --frozen-lockfile --prefer-offline",
            "--filter nunchiro-web build",
        ])

if __name__ == "__main__":
    unittest.main()
