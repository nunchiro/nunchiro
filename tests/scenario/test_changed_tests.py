"""scripts/changed-tests.sh --print on throwaway git repos: which Rust, web and scenario tests a change chooses, every
"whole set" trigger, the web-only and docs-only short cuts (the real scripts' exit codes), an empty change, a path with
spaces, and the replay of the merge-queue Rust failures that led to the script (run against this checkout's tests)."""
import importlib.util
import os
import re
import shutil
import subprocess
import tempfile
import unittest

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
SCRIPT = os.path.join(ROOT, "scripts", "changed-tests.sh")
CORE = "crates/nunchiro-core"
# A body far enough below the item line that git's hunk header names the function, as in a real diff.
BOOK = "pub struct Book;\n\npub fn add_line() {\n" + "    let _ = 0;\n" * 4 + "    let a = %d;\n}\n"


def load():
    spec = importlib.util.spec_from_file_location("changed_tests", os.path.join(ROOT, "scripts", "changed-tests.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def run(cwd, *args, env=None):
    base = {k: v for k, v in os.environ.items() if not k.startswith("NUNCHIRO_")}
    return subprocess.run(["sh", SCRIPT, *args], cwd=cwd, capture_output=True, text=True, env={**base, **(env or {})})


# Stand-ins for cargo and pnpm on PATH: `nextest list` prints two tests, FAKE_MATCH of them chosen when given -E;
# `nextest run` and pnpm exit FAKE_RC; each call and the NUNCHIRO_HOME it saw go to $FAKE_LOG.
FAKE_CARGO = """#!/bin/sh
echo "cargo $* home=${NUNCHIRO_HOME:-unset}" >> "$FAKE_LOG"
case "$*" in
  *"nextest list"*-E*) m=${FAKE_MATCH:-1} ;;
  *"nextest list"*) m=2 ;;
  *) exit "${FAKE_RC:-0}" ;;
esac
s1=mismatch; s2=mismatch; [ "$m" -ge 1 ] && s1=matches; [ "$m" -ge 2 ] && s2=matches
printf '{"rust-suites":{"b":{"testcases":{"t1":{"ignored":false,"filter-match":{"status":"%s"}},' "$s1"
printf '"t2":{"ignored":false,"filter-match":{"status":"%s"}}}}}}\\n' "$s2"
"""
FAKE_PNPM = """#!/bin/sh
echo "pnpm $* home=${NUNCHIRO_HOME:-unset}" >> "$FAKE_LOG"
exit "${FAKE_RC:-0}"
"""


def expression(out):
    lines = [l for l in out.splitlines() if l.startswith("nextest: ")]
    assert len(lines) == 1, out
    return lines[0][len("nextest: "):]


class ModulePath(unittest.TestCase):
    def test_file_to_module(self):
        m = load().module_of
        cases = {
            f"{CORE}/src/ledger.rs": ["ledger"],
            f"{CORE}/src/ledger/staff.rs": ["ledger", "staff"],
            f"{CORE}/src/waiting/mod.rs": ["waiting"],
            f"{CORE}/src/sessions/tests.rs": ["sessions", "tests"],
            f"{CORE}/src/queue/owner_tests.rs": ["queue", "owner_tests"],  # `mod owner_tests;`: queue::owner_tests::*
            f"{CORE}/src/sessions/tests/idle_tests.rs": ["sessions", "tests", "idle_tests"],
            f"{CORE}/src/team/turnover.rs": ["team", "turnover"],
            "crates/nunchiro/src/main_tests.rs": ["tests"],  # main.rs declares it as `mod tests`
            "crates/nunchiro/src/main.rs": [],
        }
        for path, want in cases.items():
            self.assertEqual(m(path), ("nunchiro" if path.startswith("crates/nunchiro/") else "nunchiro-core", want), path)

    def test_a_file_joined_by_path_takes_the_name_of_its_declaration(self):
        hands, inner = f"{CORE}/src/server/hands_autonomy_tests.rs", f"{CORE}/src/server/hands_stop_tests.rs"
        declared = {hands: (f"{CORE}/src/server/hands.rs", "autonomy_tests"), inner: (hands, "stop")}
        self.assertEqual(load().module_of(inner, declared),
                         ("nunchiro-core", ["server", "hands", "autonomy_tests", "stop"]))

    def test_unit_tests_are_chosen_by_the_top_module(self):
        # team/turnover.rs's tests are team::tests::turnover::*, queue/owner_tests.rs's are queue::owner_tests::*.
        tmp = tempfile.mkdtemp(prefix="changed-tests-units-")
        self.addCleanup(shutil.rmtree, tmp)
        listing = os.path.join(tmp, "files.txt")
        for path, top in ((f"{CORE}/src/team/turnover.rs", "team"), (f"{CORE}/src/queue/owner_tests.rs", "queue"),
                          (f"{CORE}/src/api/schema_tests.rs", "api"), ("crates/nunchiro/src/main_tests.rs", "tests"),
                          # Joined by another file's `#[path]`: codex_reset::refresh_tests::*, task::tests::*.
                          (f"{CORE}/src/codex_refresh_tests.rs", "codex_reset"), ("crates/nunchiro/src/task_tests.rs", "task")):
            with self.subTest(path=path):
                with open(listing, "w") as f:
                    f.write(path + "\n")
                r = run(ROOT, "--print", "--files-from", listing, "--diff-from", os.devnull)
                e = expression(r.stdout)
                crate = "nunchiro" if path.startswith("crates/nunchiro/") else "nunchiro-core"
                self.assertTrue(e == "all()" or f"package({crate}) & test(/^{top}::/)" in e, r.stdout)
                self.assertNotIn("turnover::/", e)


RUST_ITEM = re.compile(r"( *)(?:pub(?:\([a-z]+\))? )?(?:(?:async|const|unsafe) )*(fn|mod) (\w+)(?!\w*;)")
TEST_ATTR = re.compile(r"^ *#\[(?:\w+::)*test\s*[\](]", re.M)  # #[test], #[tokio::test], #[tokio::test(...)]
FOLDER = re.compile(r'"(?:[\w./-]*/)?(?:src|Sources)(?:/[\w/-]*)?"')  # a path literal of a folder, not of a file


def rust_tests(path, text):
    """[(name, inline modules around it, whether it reads a folder of the checkout's own source)] of the #[test] functions.
    It reads one when the body, or a function of the same file it calls, holds CARGO_MANIFEST_DIR, a source folder and a
    folder read. rustfmt's layout gives where an item ends. Known limits: a path in a constant or a helper in another
    file is not seen, and a method with the name of a helper counts as a call of it."""
    lines, fns, mods = text.splitlines(), [], []
    for i, line in enumerate(lines):
        m = RUST_ITEM.match(line)
        if m:
            end = i if line.endswith("}") else next((j for j in range(i, len(lines)) if lines[j] == m[1] + "}"), i)
            head = i
            while head and lines[head - 1].strip() and not lines[head - 1].endswith(("{", "}", ";")):
                head -= 1
            code = "\n".join(l for l in lines[i:end + 1] if not l.lstrip().startswith("//"))
            (fns if m[2] == "fn" else mods).append((i, end, m[1], m[3], TEST_ATTR.search("\n".join(lines[head:i])), code))
    out = []
    for i, _, indent, name, is_test, code in fns:
        seen, more = {name}, is_test and "read_dir(" in text
        while more:
            called = set(re.findall(r"\b(\w+)\(", code)) - seen
            more = [f[5] for f in fns if f[3] in called]
            seen |= called
            code = "\n".join([code, *more])
        if is_test:
            around = [m[3] for m in mods if m[0] < i < m[1]]
            reads = "CARGO_MANIFEST_DIR" in code and "read_dir(" in code and bool(FOLDER.search(code))
            if reads and len(indent) != 4 * len(around):
                raise AssertionError(f"{path}: cannot tell the module of the test {name}, which reads a source folder; put it "
                                     "in a plain `mod` block")
            out.append((name, around, reads))
    return out


class SourceScans(unittest.TestCase):
    """The tests that read whole source folders: no changed file names them, so a table holds them."""

    def test_the_table_holds_every_rust_test_that_reads_a_source_folder(self):
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(ROOT)
        mod = load()
        tree, tests = mod.Tree(), {}
        for f in tree.tests + tree.srcs:
            if f in tree.tests:
                crate, segs = f.split("/")[1], [mod.stem(f)] if f in tree.joined else []
            else:
                crate, segs = mod.module_of(f, tree.declared)
            for name, mods, reads in rust_tests(f, tree.text[f]):
                key = crate, "::".join([*segs, *mods, name])
                tests[key] = tests.get(key, False) or reads  # a second test of the same name hides no scan
        table = {(crate, name) for _, crate, name in mod.SCANS}
        self.assertEqual({t for t, reads in tests.items() if reads} - table, set(),
                         "SCANS in scripts/changed-tests.py must list each Rust test that reads a source folder")
        self.assertEqual(table - set(tests), set(), "SCANS in scripts/changed-tests.py names a test that is gone")
        for paths, _, name in mod.SCANS:
            for p in paths:
                self.assertTrue(os.path.exists(p), f"{name}: {p} moved")
        for s in mod.SCENARIO_SCANS:
            self.assertTrue(os.path.isfile(s), s)

    def test_a_file_in_a_scanned_folder_chooses_the_scan(self):
        tmp = tempfile.mkdtemp(prefix="changed-tests-scans-")
        self.addCleanup(shutil.rmtree, tmp)
        listing = os.path.join(tmp, "files.txt")
        for path, name in ((f"{CORE}/src/machines/transport.rs", "process::tests::core_commands_are_made_by_command"),
                           ("crates/nunchiro/src/hook.rs", "gate_memory_tests::no_gate_reads_bot_memory"),
                           ("helper/Sources/New.swift", "hands::gate::tests::every_write_call_of_the_helper_asks_its_gate"),
                           ("web/src/widgets/api.ts", "widgets_run::widgets_api_enumeration")):
            with self.subTest(path=path):
                with open(listing, "w") as f:
                    f.write(path + "\n")
                out = run(ROOT, "--print", "--files-from", listing, "--diff-from", os.devnull).stdout
                self.assertIn(f"(package(nunchiro-core) & test(={name}))", expression(out))
                self.assertIn("tests/scenario/test_outbound_hosts.py", out)


GUARD_HEAD = 'fn root() -> PathBuf {\n    PathBuf::from(env!("CARGO_MANIFEST_DIR"))\n}\n'
SCAN_BODY = 'fn scans() {\n    std::fs::read_dir(root().join("src")).unwrap();\n}\n'


def indented(text):
    return "".join("    " + l + "\n" for l in text.splitlines())


class Guard(unittest.TestCase):
    """The guard's own reading, on made-up Rust files."""

    def found(self, text):
        return [("::".join([*mods, name])) for name, mods, folder in rust_tests("a.rs", GUARD_HEAD + text) if folder]

    def test_every_test_attribute_and_a_trailing_slash(self):
        for attr in ("#[test]", "#[tokio::test]", '#[tokio::test(flavor = "multi_thread", worker_threads = 2)]',
                     '#[tokio::test(\n    flavor = "multi_thread"\n)]\n#[allow(clippy::disallowed_methods)]'):
            with self.subTest(attr=attr):
                self.assertEqual(self.found(attr + "\n" + SCAN_BODY.replace("fn", "async fn")), ["scans"])
        self.assertEqual(self.found("#[test]\n" + SCAN_BODY.replace('"src"', '"src/"')), ["scans"])
        for no_test in ("#[cfg(test)]\n", "/// Helper for #[test] scans.\n"):
            self.assertEqual(self.found(no_test + SCAN_BODY), [])

    def test_a_test_in_a_module_gets_its_nextest_name(self):
        test = "#[test]\n" + SCAN_BODY
        inner = "mod early {\n}\npub(crate) mod sub {\n" + indented(test) + "}\n"
        for text, name in (("pub mod tests {\n" + indented(test) + "}\n", "tests::scans"),
                           ("mod tests {\n" + indented(inner) + "}\n", "tests::sub::scans")):
            with self.subTest(name=name):
                self.assertEqual(self.found(text), [name])
        with self.assertRaisesRegex(AssertionError, r"a\.rs: .*\bscans\b"):
            self.found("wrap! {\n" + indented(test) + "}\n")

    def test_one_named_file_is_no_scan(self):
        for path in ('"src/lib.rs"', '"../../web/src/approval").join("Sheet.tsx"'):
            with self.subTest(path=path):
                body = f"#[test]\nfn one() {{\n    read_to_string(root().join({path})).unwrap();\n}}\n"
                self.assertEqual(self.found(body), [])


class Fixture(unittest.TestCase):
    """A small workspace: a core crate with two named integration tests (one names `ledger`, one does not), eleven
    more that declare the shared helper, a CLI crate, window code and a scenario test."""

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="changed tests ")  # a space in the repository path too
        self.addCleanup(shutil.rmtree, self.dir)
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.name", "t")
        self.git("config", "user.email", "t@localhost")
        files = {
            "Cargo.toml": "[workspace]\n", "Cargo.lock": "", "rust-toolchain.toml": "", ".cargo/config.toml": "",
            "scripts/nextest.toml": "", "scripts/test.sh": "", "scripts/thing.sh": "echo\n",
            "README.md": "x\n", "docs/notes.md": "x\n",
            f"{CORE}/Cargo.toml": "", f"{CORE}/build.rs": "", f"{CORE}/src/lib.rs": "pub mod ledger;\npub mod wide;\n",
            f"{CORE}/src/api.rs": "pub enum Ask {}\n", "crates/nunchiro/tests/socket.rs": "#[test]\nfn t() {}\n",
            f"{CORE}/src/ledger.rs": BOOK % 1,
            f"{CORE}/src/wide.rs": "pub fn w() {}\n",
            f"{CORE}/tests/fixtures/home.rs": "pub fn short() {}\n",
            f"{CORE}/tests/fixtures/sample.json": "{}\n",
            f"{CORE}/tests/ledger.rs": "use nunchiro_core::{ledger::Book, wide};\n#[test]\nfn t() {}\n",
            f"{CORE}/tests/other.rs": "#[test]\nfn t() { let _ = \"sample.json\"; }\n",
            f"{CORE}/tests/items.rs": "use nunchiro_core::*;\n#[test]\nfn t() { add_line(); }\n",
            "crates/nunchiro/src/main.rs": "mod agent;\n", "crates/nunchiro/src/agent.rs": "pub fn a() {}\n",
            "crates/nunchiro/tests/grants.rs": "#[test]\nfn t() { run(&[\"agent\", \"x\"]); }\n",
            "web/src/chat/Card.tsx": "x\n", "web/tests/chat-card.spec.ts": "import '../src/chat/Card';\n",
            "web/tests/other.spec.ts": "x\n", "web/tests/core-set.txt": "chat-card.spec.ts\n",
            "tests/scenario/test_thing.py": "THING = 'scripts/thing.sh'\n", "tests/scenario/test_none.py": "\n",
        }
        for i in range(11):  # the helper is shared (more than 10 files declare it); `wide` named by more than a third
            files[f"{CORE}/tests/t{i:02}.rs"] = '#[path = "fixtures/home.rs"]\nmod home;\nuse nunchiro_core::wide::w;\n'
        for path, text in files.items():
            self.put(path, text)
        self.git("commit", "-qm", "base")
        self.git("checkout", "-qb", "pr")

    def git(self, *args):
        return subprocess.run(["git", *args], cwd=self.dir, check=True, capture_output=True, text=True).stdout

    def put(self, path, text):
        full = os.path.join(self.dir, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w") as f:
            f.write(text)
        self.git("add", path)

    def change(self, path, text="// changed\n", commit=True):
        full = os.path.join(self.dir, path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "a") as f:
            f.write(text)
        if commit:
            self.git("add", path)
            self.git("commit", "-qm", "change")

    def choose(self, *args):
        r = run(self.dir, "main", "--print", *args)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        return r.stdout

    def test_changed_module_chooses_its_units_and_the_files_that_name_it(self):
        self.change(f"{CORE}/src/ledger.rs", "pub fn other() {}\n")
        e = expression(self.choose())
        self.assertIn("package(nunchiro-core) & test(/^ledger::/)", e)
        self.assertIn("binary(ledger)", e)
        self.assertNotIn("binary(other)", e)

    def test_a_file_in_a_joined_binary_chooses_its_module_there(self):
        self.git("checkout", "-q", "main")
        self.put(f"{CORE}/tests/joined.rs", '#[path = "ledger.rs"]\nmod ledger;\n#[path = "items.rs"]\nmod items;\n')
        self.git("commit", "-qm", "joined")
        self.git("checkout", "-qB", "pr")
        module = "(package(nunchiro-core) & binary(joined) & test(/^%s::/))"
        self.change(f"{CORE}/src/ledger.rs", "pub fn other() {}\n")
        e = expression(self.choose())
        self.assertIn(module % "ledger", e)
        self.assertNotIn("binary(ledger)", e)
        self.change(f"{CORE}/tests/items.rs")
        e = expression(self.choose())
        self.assertIn(module % "items", e)
        self.assertNotIn("binary(items)", e)
        self.change(f"{CORE}/tests/joined.rs")
        self.assertIn("(package(nunchiro-core) & binary(joined))", expression(self.choose()))

    def test_a_touched_pub_item_chooses_the_files_that_name_it(self):
        with open(os.path.join(self.dir, CORE, "src/ledger.rs"), "w") as f:
            f.write(BOOK % 2)
        self.git("commit", "-qam", "body")
        e = expression(self.choose())
        self.assertIn("binary(items)", e)  # names add_line, whose body changed (the hunk header names it)
        self.assertNotIn("binary(other)", e)

    def test_uncommitted_and_untracked_changes_count(self):
        self.change(f"{CORE}/tests/other.rs", commit=False)
        self.change(f"{CORE}/tests/new_one.rs", commit=False)
        e = expression(self.choose())
        self.assertIn("binary(other)", e)
        self.assertIn("binary(new_one)", e)

    def test_a_changed_fixture_chooses_the_binaries_that_name_it(self):
        self.change(f"{CORE}/tests/fixtures/sample.json", "\n")
        e = expression(self.choose())
        self.assertIn("binary(other)", e)
        self.assertNotIn("binary(ledger)", e)

    def test_a_cli_module_chooses_the_cli_tests_that_run_its_command(self):
        self.change("crates/nunchiro/src/agent.rs")
        e = expression(self.choose())
        self.assertIn("package(nunchiro) & test(/^agent::/)", e)
        self.assertIn("binary(grants)", e)

    def test_every_whole_set_trigger(self):
        for path in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml", "scripts/nextest.toml",
                     "scripts/test.sh", f"{CORE}/Cargo.toml", f"{CORE}/build.rs", f"{CORE}/src/lib.rs",
                     "crates/nunchiro/src/main.rs", f"{CORE}/tests/fixtures/home.rs", f"{CORE}/src/wide.rs"):
            with self.subTest(path=path):
                self.git("reset", "-q", "--hard", "main")
                self.change(path)
                out = self.choose()
                self.assertEqual(expression(out), "all()", out)
                self.assertIn("whole set:", out)
        self.assertIn("cannot tell", out)  # the widely named module says why

    def test_web_only_change_runs_no_rust_and_chooses_its_specs(self):
        self.change("web/src/chat/Card.tsx")
        out = self.choose()
        self.assertEqual(expression(out), "none", out)
        self.assertIn("web-only.sh", out)
        web = [l for l in out.splitlines() if l.startswith("web: ")][0]
        self.assertIn("chat-card.spec.ts", web)
        self.assertNotIn("other.spec.ts", web)
        self.assertIn("core set: chat-card.spec.ts", out)

    def test_docs_only_change_runs_nothing(self):
        self.change("README.md")
        out = self.choose()
        self.assertEqual(expression(out), "none", out)
        self.assertIn("docs-only.sh", out)

    def test_scenario_tests_that_name_a_changed_script(self):
        self.change("scripts/thing.sh")
        out = self.choose()
        self.assertIn("scenario: tests/scenario/test_thing.py", out)
        self.assertNotIn("test_none.py", out)

    def test_empty_change_runs_nothing_and_says_so(self):
        r = run(self.dir, "main")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("nothing changed", r.stdout)
        self.assertNotIn("nextest run", r.stdout)

    def test_a_path_with_spaces(self):
        self.change("docs/a note.md")
        out = self.choose()
        self.assertIn("  docs/a note.md", out)
        self.assertEqual(expression(out), "none", out)

    def test_replay_input_files(self):
        listing = os.path.join(self.dir, "files.txt")
        with open(listing, "w") as f:
            f.write(f"{CORE}/src/ledger.rs\n")
        out = self.choose("--files-from", listing, "--diff-from", os.devnull)
        self.assertIn("binary(ledger)", expression(out))

    def test_a_child_module_is_named_through_its_top_module(self):
        self.change(f"{CORE}/src/ledger/staff.rs")
        self.assertIn("binary(ledger)", expression(self.choose()))  # names ledger::Book, not ledger::staff
        self.git("reset", "-q", "--hard", "main")
        self.change(f"{CORE}/src/wide/child.rs")
        out = self.choose()
        self.assertEqual(expression(out), "all()", out)  # `wide` is named by more than a third

    def test_a_request_or_reply_change_chooses_every_cli_test(self):
        self.change(f"{CORE}/src/api.rs")
        e = expression(self.choose())
        self.assertIn("binary(socket)", e)  # names nothing; the core change crosses the socket
        self.assertIn("binary(grants)", e)

    def test_a_widely_named_item_gives_the_whole_set(self):
        self.change(f"{CORE}/src/ledger.rs", "pub fn w() {}\n")
        out = self.choose()
        self.assertEqual(expression(out), "all()", out)
        self.assertIn("item w is named by", out)

    def test_the_blind_spots_are_always_printed(self):
        self.change(f"{CORE}/tests/other.rs")
        self.assertIn("blind spots:", self.choose())
        self.git("reset", "-q", "--hard", "main")
        self.change("web/src/other/api.ts")  # no Rust file names it
        out = self.choose()
        self.assertEqual(expression(out), "none", out)
        self.assertIn("blind spots:", out)
        self.assertIn("no Rust test chosen; the merge queue runs all", out)

    def whole_set_pre_pr(self, edit=lambda text: text):
        """(the result, the `nextest run` calls) of pre-pr.sh for a change that chooses the whole set."""
        scripts = ("pre-pr.sh", "changed-tests.py", "test.sh", "check-messages.sh", "check-app.sh")
        stubs = {".github/scripts/ratchets.py": "", ".github/scripts/web-core.sh": "", "scripts/gen-notices.sh": ""}
        for name in scripts:
            with open(os.path.join(ROOT, "scripts", name)) as f:
                stubs["scripts/" + name] = edit(f.read())
        self.on_main(stubs)
        self.change("Cargo.toml")
        env, log = self.fakes()
        base = {k: v for k, v in os.environ.items() if not k.startswith("NUNCHIRO_")}
        r = subprocess.run(["sh", "scripts/pre-pr.sh", "main"], cwd=self.dir, capture_output=True, text=True,
                           env={**base, **env})
        with open(log) as f:
            return r, [l for l in f if "nextest run" in l]

    def test_pre_pr_runs_the_source_scans_when_the_whole_set_is_chosen(self):
        r, runs = self.whole_set_pre_pr()
        self.assertEqual((r.returncode, len(runs)), (0, 1), r.stdout + r.stderr)
        self.assertIn("test(=process::tests::core_commands_are_made_by_command)", runs[0])
        self.assertIn("the merge queue runs it", r.stdout)

    def test_pre_pr_fails_without_a_scans_line(self):
        r, runs = self.whole_set_pre_pr(lambda text: text.replace('print("scans: "', 'print("gone: "'))
        self.assertEqual((r.returncode, runs), (1, []), r.stdout + r.stderr)
        self.assertIn("FAIL source-scan Rust tests", r.stdout)

    def test_uncommitted_changes_skip_the_short_cuts(self):
        self.change("web/src/chat/Card.tsx")  # web-only when committed alone
        self.change(f"{CORE}/tests/other.rs", commit=False)
        out = self.choose()
        self.assertNotIn("web-only.sh", out)
        self.assertIn("binary(other)", expression(out))

    def fakes(self, **env):
        bin_dir = os.path.join(self.dir, ".fake-bin")
        os.makedirs(bin_dir, exist_ok=True)
        for name, text in (("cargo", FAKE_CARGO), ("pnpm", FAKE_PNPM)):
            with open(os.path.join(bin_dir, name), "w") as f:
                f.write(text)
            os.chmod(os.path.join(bin_dir, name), 0o755)
        with open(os.path.join(self.dir, ".git", "info", "exclude"), "a") as f:
            f.write(".fake-bin/\nfake.log\n")
        log = os.path.join(self.dir, "fake.log")
        env = {"PATH": bin_dir + os.pathsep + os.environ["PATH"], "FAKE_LOG": log, "NUNCHIRO_HOME": "/owner", **env}
        return env, log

    def test_the_run_prints_the_share_and_exits_with_the_tests_result(self):
        self.change(f"{CORE}/tests/other.rs")
        for rc in ("0", "3"):
            with self.subTest(rc=rc):
                env, log = self.fakes(FAKE_RC=rc)
                r = run(self.dir, "main", env=env)
                self.assertEqual(r.returncode, int(rc), r.stdout + r.stderr)
                self.assertIn("rust: 1 tests chosen of 2 in the whole set (50.0%)", r.stdout)
                self.assertIn(f"rust: exit {rc} in", r.stdout)
                self.assertIn("not run: the other 1 tests; the merge queue runs them", r.stdout)
                with open(log) as f:
                    self.assertNotIn("home=/owner", f.read())  # every command ran through scripts/test.sh

    def test_zero_chosen_tests_run_nothing_and_say_so(self):
        self.change(f"{CORE}/tests/other.rs")
        env, log = self.fakes(FAKE_MATCH="0", FAKE_RC="4")  # nextest fails a run with no tests
        r = run(self.dir, "main", env=env)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("rust: 0 tests chosen of 2", r.stdout)
        with open(log) as f:
            self.assertNotIn("nextest run", f.read())

    def test_web_specs_run_through_test_sh(self):
        self.change("web/tests/chat-card.spec.ts")
        env, log = self.fakes()
        r = run(self.dir, "main", "--web", env=env)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        with open(log) as f:
            calls = f.read()
        self.assertIn("pnpm exec playwright test", calls)
        self.assertNotIn("home=/owner", calls)

    def on_main(self, files):
        self.git("checkout", "-q", "main")
        for path, text in files.items():
            self.put(path, text)
        self.git("commit", "-qm", "more base")
        self.git("checkout", "-q", "pr")
        self.git("merge", "-q", "--ff-only", "main")

    def test_a_window_change_chooses_the_specs_that_assert_a_label_next_to_it(self):
        self.on_main({
            "web/src/i18n/areas/page.ts": (
                "export const en = {\n  'page.card.rows': 'Worktrees',\n  'page.save': 'Save',\n};\n"
                "export const pt = {\n  'page.card.rows': 'Arvores',\n  'page.save': 'Salvar',\n};\n"
            ),
            "web/src/features/page.tsx": "<Sec title={t('page.card.rows')}>\n  <A />\n</Sec>\n",
            "web/tests/rows.spec.ts": "getByRole('region', { name: 'Worktrees' });\n",
            "web/tests/save.spec.ts": "getByRole('button', { name: 'Save' });\n",
        })
        self.change("web/src/features/page.tsx", "<B />\n")
        web = [l for l in self.choose().splitlines() if l.startswith("web: ")][0]
        self.assertIn("rows.spec.ts", web)
        self.assertNotIn("save.spec.ts", web)
        self.assertNotIn("other.spec.ts", web)

    def test_a_cli_module_chooses_the_core_tests_that_run_its_command_through_the_cli(self):
        self.on_main({f"{CORE}/tests/cli_run.rs": '#[test]\nfn t() { let _ = home::cli::path(); run(&["agent"]); }\n'})
        self.change("crates/nunchiro/src/agent.rs")
        out = self.choose()
        self.assertIn("binary(cli_run)", expression(out))
        self.assertNotIn("binary(other)", expression(out))


# The merge-queue runs that failed on Rust tests (the proof set, 13 runs): the files of the pull request whose change
# the failure follows ("C/" is crates/nunchiro-core/; the two longest lists keep every src file and drop some window and
# test files, which choose nothing more), one failing test as "<package>::<binary> <name>" (integration)
# or "<package> <module path>::<name>" (unit), and whether the rules can choose it. Five runs fail on a test no change
# explains (the same commit later merged, or nothing a Rust test reads changed): False, listed so the miss is on record.
REPLAY = {
    "folder-trust question on the chat card (2 runs)": (
        "C/src/http/browser.rs C/src/http/browser_tests.rs C/src/queue/mod.rs C/src/server.rs C/src/server/tests.rs "
        "C/src/sessions/answer.rs C/src/sessions/observe.rs C/src/sessions/tests.rs C/src/waiting/mod.rs "
        "C/src/waiting/screen.rs C/tests/waiting_core.rs C/tests/waiting_sources.rs web/src/chat/ChatView.tsx "
        "web/src/chat/DecisionCard.tsx web/src/chat/decision-card.css web/src/i18n/areas/chat-base.ts "
        "web/src/i18n/areas/decision-dialog.ts web/src/pane/store.ts web/src/queue/answer.ts "
        "web/tests/agent-pane.spec.ts web/tests/decision-card-options.spec.ts web/tests/decision-dialog.spec.ts "
        "web/tests/i18n-chat-catalogue.spec.ts web/tests/i18n-pending.json",
        "nunchiro::prompt_enter cli_text_fails_on_a_start_question_at_the_bound", True),
    "internal launches name their mode (3 runs)": (
        "C/src/agent_canary.rs C/src/agent_canary/turn.rs C/src/agent_permission.rs C/src/api.rs C/src/ledger.rs "
        "C/src/ledger/staff.rs C/src/ledger/writers.rs C/src/sessions/claude_modes.rs C/src/sessions/handoff_acp.rs "
        "C/src/sessions/launch.rs C/src/sessions/read.rs C/src/sessions/spawn.rs C/src/sessions/start.rs "
        "C/src/sessions/tests.rs C/src/sessions/tests/internal_launch_tests.rs C/src/text_gen.rs "
        "C/src/widgets/act.rs C/tests/chat_api.rs C/tests/chat_http.rs C/tests/chat_path.rs "
        "C/tests/chat_performance.rs docs/api/nunchiro-api.schema.json docs/cli.md",
        "nunchiro-core::ledger one_job_with_a_correction_a_second_writer_a_review_an_edit_and_a_restart", True),
    "daily Digest on Home (2 runs)": (
        "C/src/api/reply.rs C/src/digest.rs C/src/ledger/ops.rs C/src/lib.rs C/src/schedule/mod.rs "
        "C/src/sessions.rs C/src/sessions/digest.rs C/src/sessions/observe.rs C/src/waiting/mod.rs "
        "C/tests/ledger.rs C/tests/schedule.rs docs/api/nunchiro-api.schema.json web/src/digest/DigestView.tsx "
        "web/tests/home-digest.spec.ts",
        "nunchiro-core::schedule a_scheduled_run_never_replaces_a_leads_seat", True),
    "shared test wait, then idle cuts (1 run, both in the queue entry)": (
        ".github/scripts/ratchets.py CONTRIBUTING.md C/src/pty.rs C/src/sessions/tests.rs "
        "C/src/sessions/tests/idle_tests.rs C/tests/account_remove.rs C/tests/accounts.rs C/tests/fixtures/home.rs "
        "C/tests/ledger.rs C/tests/schedule.rs scripts/test-deadlines.baseline scripts/test-deadlines.py",
        "nunchiro-core team::tests::turnover::a_full_context_hands_the_coordinator_over_with_its_work", True),
    "keep-awake test speed-up": (
        "C/src/keep_awake.rs C/tests/user_env.rs",
        "nunchiro-core::acp_setup acp_check_hang_is_killed_at_the_cap_and_claude_is_refused", False),
    "weekly supply-chain schedule": (
        ".github/workflows/supply-chain.yml scripts/supply-chain.sh",
        "nunchiro-core holder::local::tests::a_long_typed_send_to_a_slow_reader_arrives_whole", False),
    "fewer macOS jobs (CI files only)": (
        ".github/workflows/ci.yml docs/measure/rubric.md scripts/measure/ci-log.py scripts/web-only.sh "
        "tests/scenario/test_measure_flow.py tests/scenario/test_web_only.py",
        "nunchiro::triggers a_webhook_takes_only_its_secret_or_a_github_signature", False),
}
# Two more runs tested a commit that later merged unchanged (nothing to replay): nunchiro::holder
# a_failed_owner_stop_leaves_the_queue_untouched and nunchiro-core judge::tests::a_setsid_child_does_not_outlive_the_run.


def chosen(expr, failing):
    """Whether the printed expression's terms pick the failing test (all() picks every test)."""
    if expr == "all()":
        return True
    package, name = failing.split(" ", 1)
    if "::" in package:  # <package>::<file>
        crate, stem = package.split("::", 1)
        joined = f"package({crate}) & binary(joined)"
        return any(t in expr for t in (f"binary({stem})", f"({joined})", f"{joined} & test(/^{stem}::/)"))
    return any(f"package({package}) & test(/^{name[:i]}::/)" in expr
               for i in range(len(name)) if name[i:i + 2] == "::")


class Replay(unittest.TestCase):
    def test_each_failure_is_chosen(self):
        tmp = tempfile.mkdtemp(prefix="changed-tests-replay-")
        self.addCleanup(shutil.rmtree, tmp)
        listing = os.path.join(tmp, "files.txt")
        for case, (files, failing, want) in REPLAY.items():
            with self.subTest(case=case):
                with open(listing, "w") as f:
                    f.write("\n".join(p.replace("C/", CORE + "/", 1) for p in files.split()) + "\n")
                r = run(ROOT, "--print", "--files-from", listing, "--diff-from", os.devnull)
                self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
                self.assertEqual(chosen(expression(r.stdout), failing), want, r.stdout)


if __name__ == "__main__":
    unittest.main()
